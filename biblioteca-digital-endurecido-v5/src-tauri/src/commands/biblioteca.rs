use super::*;
use crate::db::queries;
use crate::importer::escaneo::{self, ResultadoEscaneo};
use std::path::PathBuf;
use tauri::State;

/// Árbol Autor -> Obras -> Archivos, ya serializado en JSON por SQLite.
#[tauri::command]
pub fn obtener_arbol(state: State<AppState>) -> Result<String, String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    queries::arbol_autor_obra_archivo(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn progreso_biblioteca(state: State<AppState>) -> Result<Vec<queries::ProgresoObra>, String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    queries::progreso_por_obra(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn buscar(
    state: State<AppState>,
    termino: String,
) -> Result<Vec<(String, i64, String)>, String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    queries::buscar_fts(&conn, &termino).map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
pub struct InfoApp {
    pub version: String,
    pub ruta_base_datos: String,
    pub extensiones_soportadas: Vec<String>,
    pub carpetas_vigiladas: Vec<queries::CarpetaVigilada>,
}

/// Datos que muestra el panel de Configuración: dónde vive la base de
/// datos local (útil para respaldos o para borrarla y forzar que se
/// recree con el esquema más reciente), qué formatos se indexan, y qué
/// carpetas quedaron registradas como "vigiladas".
#[tauri::command]
pub fn obtener_info_app(state: State<AppState>) -> Result<InfoApp, String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    Ok(InfoApp {
        version: env!("CARGO_PKG_VERSION").to_string(),
        ruta_base_datos: state.db_path.to_string_lossy().to_string(),
        extensiones_soportadas: escaneo::EXTENSIONES_SOPORTADAS
            .iter()
            .map(|s| s.to_string())
            .collect(),
        carpetas_vigiladas: queries::carpetas_vigiladas(&conn).map_err(|e| e.to_string())?,
    })
}

/// Exporta la biblioteca completa (o una selección) a un .zip portable.
#[tauri::command(async)]
pub fn exportar_biblioteca(
    state: State<AppState>,
    ids_seleccionados: Option<Vec<i64>>,
    destino: String,
) -> Result<(), String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    crate::importer::zip_exporter::exportar_a_zip(
        &conn,
        ids_seleccionados.as_deref(),
        &PathBuf::from(destino),
    )
    .map_err(|e| e.to_string())
}

/// Importa una biblioteca previamente exportada, con deduplicación y
/// protección contra rutas maliciosas dentro del zip.
#[tauri::command(async)]
pub fn importar_biblioteca(
    state: State<AppState>,
    zip_origen: String,
    carpeta_destino: String,
) -> Result<crate::importer::zip_importer::ResultadoImportacion, String> {
    let mut conn = state.pool.get().map_err(|e| e.to_string())?;
    crate::importer::zip_importer::importar_desde_zip(
        &mut conn,
        &PathBuf::from(zip_origen),
        &PathBuf::from(carpeta_destino),
    )
    .map_err(|e| e.to_string())
}

/// Handler del botón "+ Añadir archivos/carpetas" cuando el usuario elige
/// una carpeta: la escanea recursivamente e indexa todo lo soportado.
#[tauri::command(async)]
pub fn anadir_carpeta(
    app_handle: tauri::AppHandle,
    state: State<AppState>,
    carpeta: String,
) -> Result<ResultadoEscaneo, String> {
    let mut conn = state.pool.get().map_err(|e| e.to_string())?;
    // El escaneo en sí es una sola pasada (no reporta progreso por archivo
    // todavía); el trabajo igual queda en el historial con su resultado,
    // para que "Importación" aparezca junto a las reorganizaciones.
    let asa = state.jobs.crear("Importacion")?;
    asa.progreso(0, format!("Escaneando {carpeta}…"));
    let resultado = match escaneo::escanear_carpeta(&mut conn, &PathBuf::from(&carpeta)) {
        Ok(r) => {
            asa.completar(format!(
                "{} archivo(s) nuevos, {} obra(s) creadas.",
                r.archivos_nuevos, r.obras_creadas
            ));
            r
        }
        Err(e) => {
            asa.fallar(e.to_string());
            return Err(e.to_string());
        }
    };
    // La carpeta recién escaneada queda registrada en `carpetas_vigiladas`
    // con sync activo por defecto: hay que arrancarle un watcher ahora
    // mismo, o los archivos nuevos que se agreguen a mano después de este
    // escaneo inicial no se detectarían hasta el próximo "+ Añadir".
    state.watchers.sincronizar(&app_handle, &state.pool);
    Ok(resultado)
}

/// Handler del botón "+ Añadir archivos/carpetas" cuando el usuario elige
/// uno o varios archivos sueltos en vez de una carpeta completa.
#[tauri::command(async)]
pub fn anadir_archivos(
    state: State<AppState>,
    rutas: Vec<String>,
) -> Result<ResultadoEscaneo, String> {
    let mut conn = state.pool.get().map_err(|e| e.to_string())?;
    let rutas: Vec<PathBuf> = rutas.into_iter().map(PathBuf::from).collect();
    escaneo::anadir_archivos_sueltos(&mut conn, &rutas).map_err(|e| e.to_string())
}

/// Elimina un archivo (capítulo/volumen) de la biblioteca. Si
/// `borrar_del_disco` es `true`, además borra el fichero físico — el
/// usuario decide explícitamente esto desde el diálogo de confirmación
/// del Inspector, nunca por defecto.
#[tauri::command]
pub fn eliminar_archivo(
    state: State<AppState>,
    archivo_id: i64,
    borrar_del_disco: bool,
) -> Result<(), String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;

    let datos: Option<(String, Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT ruta_local, hash_sha256, titulo_capitulo FROM archivos WHERE id = ?1",
            rusqlite::params![archivo_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();

    // 1º la base de datos, 2º el disco: si el movimiento a la papelera
    // fallara, el archivo queda en su sitio sin indexar (seguro), nunca un
    // registro apuntando a un archivo perdido.
    conn.execute(
        "DELETE FROM archivos WHERE id = ?1",
        rusqlite::params![archivo_id],
    )
    .map_err(|e| e.to_string())?;

    if borrar_del_disco {
        if let Some((ruta, hash, titulo)) = datos {
            // Recuperable: va a la papelera de la app, no se borra para siempre.
            crate::storage::integridad::enviar_a_papelera(
                &conn,
                &crate::storage::FsStorage,
                &state.dir_papelera(),
                &ruta,
                hash.as_deref(),
                titulo.as_deref(),
            )?;
        }
    }

    Ok(())
}

/// Elimina una obra completa junto con todos sus archivos indexados.
/// El esquema define `archivos.obra_id` con `ON DELETE SET NULL` (para
/// no perder archivos por accidente al reclasificar), así que aquí se
/// borran los archivos explícitamente antes de borrar la obra, en vez
/// de depender de un cascade que dejaría archivos huérfanos con
/// `obra_id = NULL` fuera de la jerarquía. Igual que `eliminar_archivo`,
/// borrar del disco es opt-in explícito.
#[tauri::command]
pub fn eliminar_obra(
    state: State<AppState>,
    obra_id: i64,
    borrar_del_disco: bool,
) -> Result<(), String> {
    let mut conn = state.pool.get().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;

    // Se recogen los archivos antes de borrar sus registros; el movimiento
    // a la papelera ocurre DESPUÉS del commit (ver `eliminar_archivo`).
    let a_papelera: Vec<(String, Option<String>, Option<String>)> = if borrar_del_disco {
        let mut stmt = tx
            .prepare(
                "SELECT ruta_local, hash_sha256, titulo_capitulo FROM archivos WHERE obra_id = ?1",
            )
            .map_err(|e| e.to_string())?;
        let v = stmt
            .query_map(rusqlite::params![obra_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect();
        v
    } else {
        Vec::new()
    };

    tx.execute(
        "DELETE FROM archivos WHERE obra_id = ?1",
        rusqlite::params![obra_id],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "DELETE FROM obras WHERE id = ?1",
        rusqlite::params![obra_id],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "DELETE FROM autores WHERE id NOT IN (SELECT DISTINCT autor_id FROM obras_autores)",
        [],
    )
    .map_err(|e| e.to_string())?;

    tx.commit().map_err(|e| e.to_string())?;

    let mut errores = Vec::new();
    for (ruta, hash, titulo) in a_papelera {
        if let Err(e) = crate::storage::integridad::enviar_a_papelera(
            &conn,
            &crate::storage::FsStorage,
            &state.dir_papelera(),
            &ruta,
            hash.as_deref(),
            titulo.as_deref(),
        ) {
            errores.push(format!("{ruta}: {e}"));
        }
    }
    if errores.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "La obra se eliminó, pero {} archivo(s) no pudieron moverse a la papelera y siguen en el disco: {}",
            errores.len(),
            errores.join("; ")
        ))
    }
}
