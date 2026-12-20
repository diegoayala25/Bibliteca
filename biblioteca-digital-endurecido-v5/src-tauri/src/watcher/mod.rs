use crate::db::Pool;
use notify::RecommendedWatcher;
use notify_debouncer_mini::{new_debouncer, DebounceEventResult, Debouncer};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::Mutex;
use std::time::Duration;
use tauri::AppHandle;

const EXTENSIONES_SOPORTADAS: &[&str] = &[
    "pdf", "epub", "cbz", "cbr", "mobi", "azw3", "docx", "txt", "xlsx", "xls",
];

fn es_extension_soportada(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| EXTENSIONES_SOPORTADAS.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false)
}

/// Preferencias de una carpeta vigilada que le importan al watcher (además
/// de la ruta en sí): si se reorganiza sola al detectar archivos nuevos, y
/// con qué plantilla. Se compara entera para decidir si hay que reiniciar
/// el watcher de una carpeta cuando cambia alguna de estas preferencias
/// desde la UI, aunque la ruta en sí no haya cambiado.
#[derive(Clone, PartialEq, Eq)]
struct ConfigCarpeta {
    reorganizar_automatico: bool,
    plantilla: String,
}

/// Un watcher vivo sobre una carpeta. Antes esto ni siquiera existía
/// como valor: la función original hacía `std::mem::forget(debouncer)`
/// para mantenerlo corriendo, lo que significaba que un watcher jamás
/// podía apagarse ni liberarse — cada carpeta que alguna vez se vigiló
/// en la vida de la app quedaba consumiendo un watcher del sistema
/// operativo (y su hilo lector) para siempre, incluso después de
/// desactivar la sincronización o borrar la carpeta de la biblioteca.
/// Ahora el debouncer vive DENTRO de este struct: al dropearlo (ver
/// `GestorWatchers::sincronizar`) se destruye el watcher del SO al
/// instante, y el hilo lector sale solo porque su canal se cierra.
struct WatcherActivo {
    config: ConfigCarpeta,
    _debouncer: Debouncer<RecommendedWatcher>,
}

/// Mantiene el conjunto de watchers en vivo sincronizado con la tabla
/// `carpetas_vigiladas` (solo las que tienen `sync_activo = 1`). Vive en
/// `AppState` durante toda la vida de la app.
///
/// Esto es lo que faltaba para que la función de detectar archivos
/// nuevos agregados a mano a una carpeta vigilada funcionara: el código
/// de `iniciar_watcher` ya existía y estaba bien escrito, pero ninguna
/// parte de la app lo llamaba — el watcher nunca arrancaba.
#[derive(Default)]
pub struct GestorWatchers {
    activos: Mutex<HashMap<PathBuf, WatcherActivo>>,
}

impl GestorWatchers {
    /// Arranca/detiene/reinicia watchers para que coincidan con lo que
    /// dice la base de datos en este momento. Se llama una vez al iniciar
    /// la app y de nuevo después de cualquier cambio a `carpetas_vigiladas`
    /// (añadir carpeta, activar/desactivar sync o reorganización
    /// automática) — así un cambio hecho desde la UI tiene efecto
    /// inmediato, sin reiniciar la app.
    pub fn sincronizar(&self, app_handle: &AppHandle, pool: &Pool) {
        let deseadas = carpetas_con_sync_activo(pool);
        let mut activos = self.activos.lock().unwrap();

        // Las que ya no deberían vigilarse (sync desactivado, carpeta
        // eliminada, o ya no existe en disco): `retain` las dropea, lo
        // que apaga su watcher de inmediato.
        activos.retain(|ruta, _| deseadas.contains_key(ruta));

        for (carpeta, config) in &deseadas {
            // Si ya hay un watcher para esta ruta Y su configuración
            // (reorganizar_automatico/plantilla) no cambió, no hay nada
            // que hacer. Si cambió, se reinicia (es más simple y barato
            // que mutar el watcher en vivo, y esto solo pasa cuando el
            // usuario toca un toggle en Configuración, no en cada
            // archivo nuevo).
            if activos.get(carpeta).map(|w| &w.config) == Some(config) {
                continue;
            }
            match iniciar_watcher_carpeta(
                carpeta.clone(),
                config.clone(),
                app_handle.clone(),
                pool.clone(),
            ) {
                Ok(watcher) => {
                    activos.insert(carpeta.clone(), watcher);
                }
                Err(e) => eprintln!("[watcher] no se pudo vigilar {carpeta:?}: {e}"),
            }
        }
    }
}

fn carpetas_con_sync_activo(pool: &Pool) -> HashMap<PathBuf, ConfigCarpeta> {
    let Ok(conn) = pool.get() else {
        return HashMap::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT ruta_absoluta, reorganizar_automatico, plantilla_carpetas
         FROM carpetas_vigiladas WHERE sync_activo = 1",
    ) else {
        return HashMap::new();
    };
    let Ok(filas) = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)? != 0,
            r.get::<_, Option<String>>(2)?
                .unwrap_or_else(|| "{tipo}/{autor}/{obra}".to_string()),
        ))
    }) else {
        return HashMap::new();
    };
    filas
        .filter_map(|r| r.ok())
        .map(|(ruta, reorganizar_automatico, plantilla)| {
            (
                PathBuf::from(ruta),
                ConfigCarpeta {
                    reorganizar_automatico,
                    plantilla,
                },
            )
        })
        // Si la carpeta ya no existe en disco (unidad desconectada,
        // borrada a mano fuera de la app), ni lo intenta: `watch()`
        // fallaría igual y solo ensuciaría el log en cada sincronización.
        .filter(|(p, _)| p.is_dir())
        .collect()
}

/// Arranca un watcher con debounce de 2s (para evitar disparar eventos
/// mientras un archivo aún se está descargando/escribiendo) sobre
/// `carpeta`, e indexa automáticamente lo que vaya apareciendo. Si
/// `config.reorganizar_automatico` está activo, además reorganiza esa
/// misma carpeta con su plantilla justo después de indexar.
fn iniciar_watcher_carpeta(
    carpeta: PathBuf,
    config: ConfigCarpeta,
    app_handle: AppHandle,
    pool: Pool,
) -> anyhow::Result<WatcherActivo> {
    let (tx_raw, rx_raw) = channel();
    let mut debouncer = new_debouncer(Duration::from_secs(2), move |res: DebounceEventResult| {
        if let Ok(eventos) = res {
            let _ = tx_raw.send(eventos);
        }
    })?;

    debouncer
        .watcher()
        .watch(&carpeta, notify::RecursiveMode::Recursive)?;

    // El closure del hilo necesita ser dueño de una copia de `config`
    // (tiene que vivir 'static, así que no puede tomarla prestada) — pero
    // el `config` original todavía hace falta abajo para guardarlo en el
    // `WatcherActivo` que se devuelve, así que se clona antes de mover.
    // Sin este clone, `config.plantilla` (un String, no-Copy) se movía
    // dentro del closure y `config` quedaba parcialmente movido.
    let config_hilo = config.clone();

    // El hilo lector vive mientras viva el `Sender` (dueño: el closure
    // de arriba, dentro del propio `debouncer`). Cuando `WatcherActivo`
    // se dropea, el debouncer se destruye, el canal se cierra, y este
    // `for` termina solo — no hace falta un flag de "detenerse" aparte.
    std::thread::spawn(move || {
        let config = config_hilo;
        for eventos in rx_raw {
            let mut nuevos = Vec::new();
            let mut eliminados: Vec<PathBuf> = Vec::new();

            for ev in eventos {
                if !es_extension_soportada(&ev.path) {
                    continue;
                }
                if ev.path.exists() {
                    // Solo archivos regulares y ya estables (copia terminada):
                    // un hash calculado a mitad de escritura quedaría mal.
                    if !nuevos.contains(&ev.path)
                        && crate::importer::renombrados::esperar_archivo_estable(
                            &ev.path,
                            Duration::from_millis(500),
                            20,
                        )
                    {
                        nuevos.push(ev.path);
                    }
                } else {
                    eliminados.push(ev.path);
                }
            }

            // Renombrados/movimientos: misma huella SHA-256 que un archivo
            // que acaba de "desaparecer" -> se actualiza la ruta del registro
            // existente en vez de duplicarlo.
            if let Ok(conn) = pool.get() {
                let reasignados = crate::importer::renombrados::reasignar_renombrados(
                    &conn,
                    &eliminados,
                    &mut nuevos,
                );
                for (viejo, nuevo) in &reasignados {
                    eliminados.retain(|p| p.to_string_lossy() != viejo.as_str());
                    crate::eventos::EventoDominio::ArchivoRenombrado(
                        crate::eventos::PayloadArchivoRenombrado {
                            ruta_anterior: viejo.clone(),
                            ruta_nueva: nuevo.clone(),
                        },
                    )
                    .emitir(&app_handle);
                }
            }

            // No se borra nada de la base de datos automáticamente (podría
            // ser un archivo movido momentáneamente, o un disco externo
            // desmontado): solo se avisa al frontend para que el usuario decida.
            for ruta in &eliminados {
                crate::eventos::EventoDominio::ArchivoEliminado(
                    crate::eventos::PayloadArchivoEliminado {
                        ruta: ruta.to_string_lossy().to_string(),
                    },
                )
                .emitir(&app_handle);
            }

            if nuevos.is_empty() {
                // Los renombrados cambian rutas en BD: refrescar el árbol.
                continue;
            }

            let Ok(mut conn) = pool.get() else { continue };
            match crate::importer::escaneo::anadir_archivos_en_carpeta(&mut conn, &carpeta, &nuevos)
            {
                Ok(r) if r.archivos_nuevos > 0 => {
                    crate::eventos::EventoDominio::ArchivosNuevosIndexados(
                        crate::eventos::PayloadArchivosNuevosIndexados {
                            carpeta: carpeta.to_string_lossy().to_string(),
                            archivos_nuevos: r.archivos_nuevos,
                            obras_creadas: r.obras_creadas,
                        },
                    )
                    .emitir(&app_handle);

                    // Reorganización automática: acotada a ESTA carpeta
                    // nada más (`ejecutar_reorganizacion` filtra por
                    // `carpeta_base` desde adentro), así que nunca toca
                    // archivos de otras carpetas vigiladas.
                    if config.reorganizar_automatico {
                        match crate::commands::ejecutar_reorganizacion(
                            &mut conn,
                            &carpeta.to_string_lossy(),
                            &config.plantilla,
                            None::<&crate::jobs::AsaJob>, // reorganización automática: sin trabajo ni cancelación
                        ) {
                            Ok(res) if res.movidos > 0 => {
                                crate::eventos::EventoDominio::ReorganizacionAutomatica(
                                    crate::eventos::PayloadReorganizacionAutomatica {
                                        carpeta: carpeta.to_string_lossy().to_string(),
                                        movidos: res.movidos,
                                        errores: res.errores.clone(),
                                    },
                                )
                                .emitir(&app_handle);
                            }
                            Ok(_) => {}
                            Err(e) => eprintln!(
                                "[watcher] no se pudo reorganizar automáticamente {carpeta:?}: {e}"
                            ),
                        }
                    }
                }
                Ok(_) => {} // todos ya estaban indexados (p. ej. renombrados de vuelta)
                Err(e) => eprintln!("[watcher] no se pudo indexar cambios en {carpeta:?}: {e}"),
            }
        }
    });

    Ok(WatcherActivo {
        config,
        _debouncer: debouncer,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconoce_extensiones_soportadas() {
        assert!(es_extension_soportada(Path::new("libro.pdf")));
        assert!(es_extension_soportada(Path::new("capitulo.EPUB")));
        assert!(!es_extension_soportada(Path::new("imagen.png")));
    }
}
