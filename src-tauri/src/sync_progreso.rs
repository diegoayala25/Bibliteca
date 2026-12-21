//! Sync liviano de progreso de lectura entre dispositivos, SIN servidor:
//! cada dispositivo escribe su propio archivo `sync-estado-<id>.json`
//! (unos KB, nada de los archivos en sí) dentro de una carpeta que el
//! usuario comparte por su cuenta con algo como Syncthing, y al
//! sincronizar cada dispositivo lee los archivos de los DEMÁS y aplica
//! los cambios más recientes (por `hash_sha256`, que es igual en
//! cualquier copia del mismo archivo, y por `updated_at`, "gana el
//! cambio más nuevo").
//!
//! Deliberadamente NO sincroniza metadatos de obra (título, sinopsis,
//! etc.): a diferencia del progreso de lectura, ahí no hay una clave
//! estable entre dispositivos (los `id` autoincrementales no coinciden),
//! así que mezclarlos a ciegas por título es mucho más propenso a
//! pisar ediciones por error. Queda para una vuelta futura si hace
//! falta.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Serialize, Deserialize, Clone)]
struct EstadoArchivoSync {
    hash: String,
    estado_lectura: String,
    progreso_pagina: i64,
    total_paginas: Option<i64>,
    // Se guarda tal cual viene de `archivos.updated_at` (formato
    // 'YYYY-MM-DD HH:MM:SS', UTC, que pone el trigger de SQLite) — ese
    // formato ordena correctamente como texto plano, así que comparar
    // con `>` de String alcanza sin tener que parsear fechas.
    actualizado_en: String,
}

/// Versión del formato JSON. Si cambia de forma incompatible se sube este
/// número; los paquetes de una versión mayor que la conocida se ignoran
/// (en vez de interpretarse mal).
const VERSION_FORMATO: u32 = 1;
const MAX_BYTES_PAQUETE: u64 = 64 * 1024 * 1024;

fn default_version() -> u32 {
    1
}

#[derive(Serialize, Deserialize)]
struct PaqueteSync {
    #[serde(default = "default_version")]
    version: u32,
    dispositivo: String,
    generado_en: String,
    archivos: Vec<EstadoArchivoSync>,
}

#[derive(Serialize, Clone, Default)]
pub struct ResultadoSyncProgreso {
    pub dispositivos_leidos: i64,
    pub entradas_vistas: i64,
    pub aplicadas: i64,
    pub sin_archivo_local: i64,
}

/// Devuelve el id de este dispositivo, generándolo (y guardándolo) la
/// primera vez que se usa. No hace falta que sea criptográficamente
/// único — solo que no choque entre TUS dispositivos — así que evita
/// sumar una dependencia nueva (uuid/rand) solo para esto.
pub fn id_dispositivo(conn: &Connection) -> Result<String, String> {
    if let Ok(existente) = conn.query_row(
        "SELECT valor FROM configuracion WHERE clave = 'sync_dispositivo_id'",
        [],
        |r| r.get::<_, String>(0),
    ) {
        return Ok(existente);
    }

    let so = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let sello = nanos ^ (std::process::id() as u64);
    let id = format!("{so}-{sello:x}");

    conn.execute(
        "INSERT INTO configuracion (clave, valor) VALUES ('sync_dispositivo_id', ?1)",
        rusqlite::params![id],
    )
    .map_err(|e| e.to_string())?;

    Ok(id)
}

fn nombre_archivo(id_dispositivo: &str) -> String {
    format!("sync-estado-{id_dispositivo}.json")
}

/// Escribe el estado de lectura de este dispositivo a su propio archivo
/// dentro de `carpeta_sync`. Cada dispositivo escribe SOLO el suyo — así
/// nunca hay dos procesos escribiendo el mismo archivo a la vez, que es
/// justamente el escenario que puede corromper algo si se sincronizara
/// la base SQLite entera en lugar de esto.
fn exportar(conn: &Connection, carpeta_sync: &Path, id_dispositivo: &str) -> Result<(), String> {
    let mut stmt = conn
        .prepare(
            "SELECT hash_sha256, estado_lectura, progreso_pagina, total_paginas, updated_at
             FROM archivos WHERE hash_sha256 IS NOT NULL",
        )
        .map_err(|e| e.to_string())?;

    let archivos = stmt
        .query_map([], |r| {
            Ok(EstadoArchivoSync {
                hash: r.get(0)?,
                estado_lectura: r.get(1)?,
                progreso_pagina: r.get(2)?,
                total_paginas: r.get(3)?,
                actualizado_en: r.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();

    let paquete = PaqueteSync {
        version: VERSION_FORMATO,
        dispositivo: id_dispositivo.to_string(),
        generado_en: chrono::Utc::now().to_rfc3339(),
        archivos,
    };

    let json = serde_json::to_string_pretty(&paquete).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(carpeta_sync).map_err(|e| e.to_string())?;
    // Escritura atómica: se escribe a un temporal y se renombra, así otro
    // dispositivo (o Syncthing) nunca ve un JSON a medio escribir.
    let destino = carpeta_sync.join(nombre_archivo(id_dispositivo));
    let tmp = carpeta_sync.join(format!(".{}.tmp", nombre_archivo(id_dispositivo)));
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &destino).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    Ok(())
}

/// Lee el archivo de estado de CADA OTRO dispositivo en `carpeta_sync` y
/// aplica, por archivo (identificado por `hash_sha256`, no por ruta —
/// las rutas son distintas en cada máquina), el que tenga
/// `actualizado_en` más reciente entre lo que ya había localmente y lo
/// que trae ese dispositivo. Si el hash no existe en esta biblioteca
/// (el archivo no está acá), se cuenta pero no se aplica nada.
fn importar(
    conn: &mut Connection,
    carpeta_sync: &Path,
    id_dispositivo: &str,
) -> Result<ResultadoSyncProgreso, String> {
    let mut resultado = ResultadoSyncProgreso::default();
    let propio = nombre_archivo(id_dispositivo);

    let entradas = std::fs::read_dir(carpeta_sync).map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;

    for entrada in entradas.filter_map(|e| e.ok()) {
        let nombre = entrada.file_name().to_string_lossy().to_string();
        if nombre == propio || !nombre.starts_with("sync-estado-") || !nombre.ends_with(".json") {
            continue;
        }
        // Archivo ajeno e inconfiable: tamaño acotado y formato validado.
        if entrada
            .metadata()
            .map(|m| !m.is_file() || m.len() > MAX_BYTES_PAQUETE)
            .unwrap_or(true)
        {
            continue;
        }
        let Ok(contenido) = std::fs::read_to_string(entrada.path()) else {
            continue;
        };
        let Ok(paquete) = serde_json::from_str::<PaqueteSync>(&contenido) else {
            continue;
        };
        if paquete.version > VERSION_FORMATO {
            continue;
        }

        resultado.dispositivos_leidos += 1;

        for item in paquete.archivos {
            resultado.entradas_vistas += 1;
            if !entrada_valida(&item) {
                continue;
            }

            let local_actualizado_en: Option<String> = tx
                .query_row(
                    "SELECT updated_at FROM archivos WHERE hash_sha256 = ?1",
                    rusqlite::params![item.hash],
                    |r| r.get(0),
                )
                .ok();

            let Some(local_actualizado_en) = local_actualizado_en else {
                resultado.sin_archivo_local += 1;
                continue; // no tenemos ese archivo en esta biblioteca
            };

            if item.actualizado_en > local_actualizado_en {
                tx.execute(
                    "UPDATE archivos
                     SET estado_lectura = ?1, progreso_pagina = ?2,
                         total_paginas = COALESCE(?3, total_paginas)
                     WHERE hash_sha256 = ?4",
                    rusqlite::params![
                        item.estado_lectura,
                        item.progreso_pagina,
                        item.total_paginas,
                        item.hash
                    ],
                )
                .map_err(|e| e.to_string())?;
                resultado.aplicadas += 1;
            }
        }
    }

    tx.commit().map_err(|e| e.to_string())?;
    Ok(resultado)
}

/// Valida una entrada recibida de otro dispositivo antes de aplicarla.
fn entrada_valida(e: &EstadoArchivoSync) -> bool {
    e.hash.len() == 64
        && e.hash.chars().all(|c| c.is_ascii_hexdigit())
        && matches!(
            e.estado_lectura.as_str(),
            "NO_LEIDO" | "LEYENDO" | "TERMINADO"
        )
        && e.progreso_pagina >= 0
        && e.total_paginas.is_none_or(|t| t >= 0)
}

/// Exporta el estado propio y después importa el de los demás
/// dispositivos, en una sola llamada — es lo que dispara tanto el botón
/// manual como el sync automático al abrir/cerrar la app.
pub fn ejecutar(
    conn: &mut Connection,
    carpeta_sync: &str,
) -> Result<ResultadoSyncProgreso, String> {
    let carpeta = Path::new(carpeta_sync);
    if !carpeta.is_dir() {
        std::fs::create_dir_all(carpeta).map_err(|e| {
            format!("La carpeta de sincronización no existe y no se pudo crear: {e}")
        })?;
    }
    let id = id_dispositivo(conn)?;
    exportar(conn, carpeta, &id)?;
    importar(conn, carpeta, &id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entrada(hash: &str, estado: &str, prog: i64) -> EstadoArchivoSync {
        EstadoArchivoSync {
            hash: hash.into(),
            estado_lectura: estado.into(),
            progreso_pagina: prog,
            total_paginas: Some(10),
            actualizado_en: "2026-01-01 00:00:00".into(),
        }
    }

    #[test]
    fn valida_entradas_remotas() {
        let h = "a".repeat(64);
        assert!(entrada_valida(&entrada(&h, "LEYENDO", 3)));
        assert!(!entrada_valida(&entrada("corto", "LEYENDO", 3)));
        assert!(!entrada_valida(&entrada(&h, "HACKEADO", 3)));
        assert!(!entrada_valida(&entrada(&h, "LEYENDO", -1)));
    }

    #[test]
    fn paquete_sin_version_se_lee_como_v1() {
        let json = r#"{"dispositivo":"x","generado_en":"t","archivos":[]}"#;
        let p: PaqueteSync = serde_json::from_str(json).unwrap();
        assert_eq!(p.version, 1);
    }

    fn bd() -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        crate::db::ejecutar_migraciones(&mut c).unwrap();
        c
    }

    const HASH: &str = "abababababababababababababababababababababababababababababababab";

    fn insertar(c: &Connection, estado: &str, prog: i64, actualizado: &str) {
        c.execute(
            "INSERT INTO archivos (ruta_local, formato, hash_sha256, total_paginas, estado_lectura, progreso_pagina)
             VALUES ('/x.pdf','PDF',?1,100,?2,?3)",
            rusqlite::params![HASH, estado, prog],
        )
        .unwrap();
        c.execute("UPDATE archivos SET updated_at = ?1", [actualizado])
            .unwrap();
    }

    #[test]
    fn sync_ignora_archivos_corruptos_o_a_medio_escribir() {
        let tmp = tempfile::tempdir().unwrap();
        let mut c = bd();
        insertar(&c, "LEYENDO", 5, "2026-01-01 00:00:00");
        // Otro dispositivo: JSON truncado (corte durante la escritura) y un temporal huérfano.
        std::fs::write(
            tmp.path().join("sync-estado-otro.json"),
            r#"{"version":1,"dispositivo":"otro","arch"#,
        )
        .unwrap();
        std::fs::write(tmp.path().join(".sync-estado-otro2.json.tmp"), "basura").unwrap();
        let r = ejecutar(&mut c, tmp.path().to_str().unwrap()).unwrap();
        assert_eq!(r.entradas_vistas, 0);
        let prog: i64 = c
            .query_row("SELECT progreso_pagina FROM archivos", [], |r| r.get(0))
            .unwrap();
        assert_eq!(prog, 5, "el progreso local no se altera");
    }

    #[test]
    fn sync_entre_dos_dispositivos_aplica_el_mas_reciente() {
        let tmp = tempfile::tempdir().unwrap();
        let carpeta = tmp.path().to_str().unwrap();
        let mut a = bd();
        insertar(&a, "TERMINADO", 100, "2026-06-01 00:00:00");
        ejecutar(&mut a, carpeta).unwrap(); // A publica su estado

        let mut b = bd();
        insertar(&b, "LEYENDO", 10, "2026-01-01 00:00:00"); // B está más atrasado
        ejecutar(&mut b, carpeta).unwrap();
        let (estado, prog): (String, i64) = b
            .query_row(
                "SELECT estado_lectura, progreso_pagina FROM archivos",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((estado.as_str(), prog), ("TERMINADO", 100));
    }
}
