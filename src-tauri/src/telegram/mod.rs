//! Integración con Telegram vía la **Bot API oficial** (no una sesión de
//! usuario tipo Telethon/Pyrogram). Esto es una limitación consciente:
//!
//! - Un bot puede recibir archivos que le mandes por chat privado, o
//!   mensajes en un grupo/canal donde a) el bot fue agregado como
//!   miembro/admin, o b) el grupo tiene los mensajes de bots habilitados.
//! - Un bot NO puede "espiar" canales arbitrarios de los que tu cuenta
//!   personal sea miembro sin que ese canal lo agregue explícitamente.
//!
//! Para el caso de uso real ("me comparten un libro por Telegram y quiero
//! que caiga en mi biblioteca"), el flujo pensado es: reenviás (forward)
//! el archivo desde donde te lo compartieron hacia el chat privado con tu
//! propio bot, o agregás el bot a un canal/grupo tuyo donde centralizás lo
//! que querés importar. Es más simple y respeta los términos de uso de
//! Telegram, a costa de no ser 100% "automático" para canales de terceros.

use crate::db::Pool;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::AppHandle;

// Reutiliza la fuente única de verdad en escaneo (incluye docx, txt, xlsx, xls).

/// Estado compartido en `AppState`. `generacion` es la forma de decirle al
/// loop de polling en curso "pará, ya no sos la instancia vigente" cuando
/// el usuario reconecta con un token distinto o desconecta, sin tener que
/// lidiar con cancelación de tareas async de Tokio directamente.
/// `cancelar` complementa a `generacion`: como el long-poll a Telegram
/// puede tardar hasta 40s, sin esto "Desconectar" solo cortaba en la
/// PRÓXIMA vuelta del loop — es decir, podía quedar hasta 40s sin efecto
/// visible si justo había una petición en curso.
#[derive(Default)]
pub struct EstadoTelegram {
    pub token: Mutex<Option<String>>,
    pub bot_username: Mutex<Option<String>>,
    pub conectando: Mutex<bool>,
    generacion: Mutex<u64>,
    cancelar: tokio::sync::Notify,
}

#[derive(Serialize, Clone)]
pub struct InfoTelegram {
    pub conectado: bool,
    pub bot_username: Option<String>,
}

impl EstadoTelegram {
    pub fn info(&self) -> InfoTelegram {
        InfoTelegram {
            conectado: self.token.lock().unwrap().is_some(),
            bot_username: self.bot_username.lock().unwrap().clone(),
        }
    }
}

/// Valida el token contra `getMe` y devuelve el username del bot si es
/// válido, sin arrancar todavía el polling.
pub async fn validar_token(token: &str) -> Result<String, String> {
    let client = reqwest::Client::new();
    let resp: serde_json::Value = client
        .get(format!("https://api.telegram.org/bot{token}/getMe"))
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("No se pudo contactar a Telegram: {e}"))?
        .json()
        .await
        .map_err(|e| format!("Respuesta inesperada de Telegram: {e}"))?;

    if resp["ok"].as_bool() != Some(true) {
        let descripcion = resp["description"].as_str().unwrap_or("token inválido");
        return Err(format!("Telegram rechazó el token: {descripcion}"));
    }
    resp["result"]["username"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| "Telegram no devolvió el nombre del bot.".to_string())
}

/// Arranca (o reinicia) el loop de long-polling en segundo plano. Si ya
/// había un loop corriendo con un token distinto, incrementar la
/// generación hace que ese loop viejo se apague solo en su próxima vuelta.
pub fn iniciar_polling(
    app_handle: AppHandle,
    pool: Pool,
    estado: Arc<EstadoTelegram>,
    token: String,
    carpeta_descargas: PathBuf,
) {
    let mi_generacion = {
        let mut g = estado.generacion.lock().unwrap();
        *g += 1;
        *g
    };
    // Corta en el acto cualquier petición en curso de un loop anterior
    // (reconexión con otro token), en vez de esperar a que esa petición
    // vieja termine sola.
    estado.cancelar.notify_waiters();

    tauri::async_runtime::spawn(async move {
        let client = reqwest::Client::new();
        // Retoma desde donde se quedó la última vez en vez de pedir desde
        // 0: si el bot recibió archivos en sesiones previas y Telegram
        // todavía los tiene en cola (hasta 24h de retención), arrancar
        // siempre en 0 los vuelve a descargar y procesar en cada inicio
        // de la app.
        let mut offset: i64 = pool
            .get()
            .ok()
            .and_then(|conn| {
                conn.query_row(
                    "SELECT valor FROM configuracion WHERE clave = 'telegram_offset'",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .ok()
            })
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);

        loop {
            // Si otra llamada a iniciar_polling incrementó la generación
            // (reconexión con otro token, o desconexión), este loop corta.
            if *estado.generacion.lock().unwrap() != mi_generacion {
                break;
            }

            let peticion = client
                .get(format!("https://api.telegram.org/bot{token}/getUpdates"))
                .query(&[("timeout", "30"), ("offset", &offset.to_string())])
                .timeout(Duration::from_secs(40))
                .send();

            // `select!` corre la petición HTTP y la señal de cancelación en
            // paralelo: la que termine primero "gana". Sin esto, pedir
            // "Desconectar" mientras hay una petición en curso no tenía
            // efecto hasta que esa petición terminara sola (hasta 40s).
            let resp = tokio::select! {
                r = peticion => r,
                _ = estado.cancelar.notified() => break,
            };

            let json: serde_json::Value = match resp {
                Ok(r) => match r.json().await {
                    Ok(j) => j,
                    Err(_) => {
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        continue;
                    }
                },
                Err(_) => {
                    // Sin conexión momentánea: reintenta en vez de morir.
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                }
            };

            if json["ok"].as_bool() != Some(true) {
                // Token revocado/inválido a mitad de camino: corta el loop.
                break;
            }

            for update in json["result"].as_array().unwrap_or(&vec![]) {
                if let Some(id) = update["update_id"].as_i64() {
                    offset = offset.max(id + 1);
                }

                let mensaje = update.get("message").or_else(|| update.get("channel_post"));
                let Some(mensaje) = mensaje else { continue };

                let autorizados = pool
                    .get()
                    .map(|c| leer_chats_autorizados(&c))
                    .unwrap_or_default();
                if mensaje_autorizado(mensaje, &autorizados).is_none() {
                    // Se recuerda el último chat rechazado para que el usuario
                    // pueda autorizarlo desde Configuración si es suyo.
                    if let (Some(chat), Ok(conn)) = (mensaje["chat"]["id"].as_i64(), pool.get()) {
                        let _ = conn.execute(
                            "INSERT INTO configuracion (clave, valor) VALUES ('telegram_ultimo_chat_rechazado', ?1)
                             ON CONFLICT(clave) DO UPDATE SET valor = excluded.valor",
                            rusqlite::params![chat.to_string()],
                        );
                    }
                    continue;
                }

                if let Some(doc) = mensaje.get("document") {
                    if doc["file_size"].as_i64().unwrap_or(0) > MAX_BYTES_DOCUMENTO {
                        continue;
                    }
                    procesar_documento(
                        &app_handle,
                        &pool,
                        &client,
                        &token,
                        doc,
                        mensaje.get("caption").and_then(|c| c.as_str()),
                        &carpeta_descargas,
                    )
                    .await;
                }
            }

            // Persiste el offset avanzado para no reprocesar estos mismos
            // updates si la app se reinicia. Se guarda una vez por tanda
            // (no por update individual) — es una sola escritura chica.
            if let Ok(conn) = pool.get() {
                let _ = conn.execute(
                    "INSERT INTO configuracion (clave, valor) VALUES ('telegram_offset', ?1)
                     ON CONFLICT(clave) DO UPDATE SET valor = excluded.valor",
                    rusqlite::params![offset.to_string()],
                );
            }
        }
    });
}

/// Detiene el polling actual (si hay alguno) invalidando su generación y
/// despertando de inmediato cualquier petición HTTP en curso.
/// Tamaño máximo de un documento recibido por Telegram (la Bot API ya limita
/// la descarga a 20 MB, pero no se confía solo en eso).
const MAX_BYTES_DOCUMENTO: i64 = 200 * 1024 * 1024;

/// Chats autorizados a enviar archivos (ids separados por coma en
/// `configuracion.telegram_chats_autorizados`). Lista vacía = nadie: antes,
/// cualquiera que encontrara el bot podía inyectar archivos en la biblioteca.
pub fn leer_chats_autorizados(conn: &rusqlite::Connection) -> Vec<i64> {
    conn.query_row(
        "SELECT valor FROM configuracion WHERE clave = 'telegram_chats_autorizados'",
        [],
        |r| r.get::<_, String>(0),
    )
    .map(|v| v.split(',').filter_map(|x| x.trim().parse().ok()).collect())
    .unwrap_or_default()
}

pub fn guardar_chats_autorizados(conn: &rusqlite::Connection, ids: &[i64]) -> rusqlite::Result<()> {
    let valor = ids
        .iter()
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    conn.execute(
        "INSERT INTO configuracion (clave, valor) VALUES ('telegram_chats_autorizados', ?1)
         ON CONFLICT(clave) DO UPDATE SET valor = excluded.valor",
        rusqlite::params![valor],
    )?;
    Ok(())
}

/// ¿El mensaje viene de un chat autorizado? (`chat.id` del mensaje).
pub fn mensaje_autorizado(mensaje: &serde_json::Value, autorizados: &[i64]) -> Option<i64> {
    let chat = mensaje["chat"]["id"].as_i64()?;
    autorizados.contains(&chat).then_some(chat)
}

pub fn detener_polling(estado: &EstadoTelegram) {
    *estado.generacion.lock().unwrap() += 1;
    estado.cancelar.notify_waiters();
}

async fn procesar_documento(
    app_handle: &AppHandle,
    pool: &Pool,
    client: &reqwest::Client,
    token: &str,
    doc: &serde_json::Value,
    caption: Option<&str>,
    carpeta_descargas: &std::path::Path,
) {
    let nombre_original = doc["file_name"]
        .as_str()
        .unwrap_or("archivo_telegram")
        .to_string();
    let extension = std::path::Path::new(&nombre_original)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    if !crate::importer::escaneo::EXTENSIONES_SOPORTADAS.contains(&extension.as_str()) {
        return; // no es un formato que la biblioteca sepa indexar
    }

    let Some(file_id) = doc["file_id"].as_str() else {
        return;
    };

    match descargar_archivo(client, token, file_id, carpeta_descargas, &nombre_original).await {
        Ok(ruta) => {
            let pool_hilo = pool.clone();
            let nombre_para_evento = nombre_original.clone();
            let caption_owned = caption.map(String::from);
            let resultado = tauri::async_runtime::spawn_blocking(move || {
                let mut conn = pool_hilo.get().map_err(|e| e.to_string())?;
                crate::importer::escaneo::anadir_archivos_sueltos(
                    &mut conn,
                    std::slice::from_ref(&ruta),
                )
                .map_err(|e| e.to_string())
                .map(|r| (r, ruta))
            })
            .await;

            match resultado {
                Ok(Ok((r, ruta))) => {
                    // Si el mensaje traía descripción/caption (frecuente en
                    // canales donde comparten libros con datos del autor,
                    // sinopsis, etc.), se deja como sinopsis inicial de la
                    // obra para que el usuario la revise — no se intenta
                    // adivinar campos estructurados de un texto libre,
                    // porque el formato varía muchísimo entre canales.
                    if let Some(texto) = &caption_owned {
                        if !texto.trim().is_empty() {
                            if let Ok(conn) = pool.get() {
                                let _ = conn.execute(
                                    "UPDATE obras SET sinopsis = ?1
                                     WHERE id = (SELECT obra_id FROM archivos WHERE ruta_local = ?2)
                                       AND (sinopsis IS NULL OR sinopsis = '')",
                                    rusqlite::params![
                                        format!("(Desde Telegram) {}", texto.trim()),
                                        ruta.to_string_lossy()
                                    ],
                                );
                            }
                        }
                    }

                    crate::eventos::EventoDominio::TelegramArchivoRecibido(
                        crate::eventos::PayloadTelegramArchivoRecibido {
                            nombre: nombre_para_evento.clone(),
                            archivos_nuevos: r.archivos_nuevos,
                        },
                    )
                    .emitir(app_handle);
                }
                Ok(Err(e)) => eprintln!("[telegram] no se pudo indexar {nombre_para_evento}: {e}"),
                Err(e) => eprintln!("[telegram] tarea de indexado falló: {e}"),
            }
        }
        Err(e) => eprintln!("[telegram] no se pudo descargar {nombre_original}: {e}"),
    }
}

async fn descargar_archivo(
    client: &reqwest::Client,
    token: &str,
    file_id: &str,
    carpeta_destino: &std::path::Path,
    nombre_sugerido: &str,
) -> Result<PathBuf, String> {
    let info: serde_json::Value = client
        .get(format!("https://api.telegram.org/bot{token}/getFile"))
        .query(&[("file_id", file_id)])
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let file_path = info["result"]["file_path"].as_str().ok_or_else(|| {
        "Telegram no devolvió la ruta del archivo (puede pesar más de 20 MB, límite de la Bot API)"
            .to_string()
    })?;

    let bytes = client
        .get(format!(
            "https://api.telegram.org/file/bot{token}/{file_path}"
        ))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .bytes()
        .await
        .map_err(|e| e.to_string())?;

    std::fs::create_dir_all(carpeta_destino).map_err(|e| e.to_string())?;

    // El nombre viene del metadata que reporta Telegram (`file_name`), no
    // es de fiar: se toma solo el componente final de ruta (nunca "../" ni
    // similares) y se sanitiza igual que cualquier otro nombre de archivo
    // en la biblioteca, para no poder escribir fuera de `carpeta_destino`.
    let nombre_base = std::path::Path::new(nombre_sugerido)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("archivo_telegram");
    let stem_crudo = std::path::Path::new(nombre_base)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("archivo");
    let ext = std::path::Path::new(nombre_base)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_string();
    let stem = crate::importer::renamer::sanitizar_nombre(stem_crudo);

    // Evita pisar un archivo con el mismo nombre descargado antes.
    let mut destino = carpeta_destino.join(format!("{stem}.{ext}"));
    let mut contador = 1;
    while destino.exists() {
        destino = carpeta_destino.join(format!("{stem} ({contador}).{ext}"));
        contador += 1;
    }

    std::fs::write(&destino, &bytes).map_err(|e| e.to_string())?;
    Ok(destino)
}

#[cfg(test)]
mod tests_autorizacion {
    use super::*;

    #[test]
    fn solo_chats_autorizados() {
        let msg = serde_json::json!({"chat": {"id": 42}});
        assert_eq!(mensaje_autorizado(&msg, &[42]), Some(42));
        assert_eq!(mensaje_autorizado(&msg, &[7]), None);
        assert_eq!(mensaje_autorizado(&msg, &[]), None);
        assert_eq!(mensaje_autorizado(&serde_json::json!({}), &[42]), None);
    }

    #[test]
    fn lista_se_guarda_y_lee() {
        let mut c = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::ejecutar_migraciones(&mut c).unwrap();
        assert!(leer_chats_autorizados(&c).is_empty());
        guardar_chats_autorizados(&c, &[1, -100123]).unwrap();
        assert_eq!(leer_chats_autorizados(&c), vec![1, -100123]);
    }
}
