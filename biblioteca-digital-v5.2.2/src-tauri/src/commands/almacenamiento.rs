//! Comandos del Storage Engine: integridad de la biblioteca y papelera.

use super::*;
use crate::importer::escaneo;
use crate::storage::integridad::{self, EntradaPapelera, InformeIntegridad};
use crate::storage::FsStorage;

/// Comprueba que los archivos registrados existan y no hayan cambiado.
/// `profundo` recalcula SHA-256 (lento en bibliotecas grandes).
#[tauri::command(async)]
pub fn verificar_integridad(
    state: State<AppState>,
    profundo: bool,
) -> Result<InformeIntegridad, String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    integridad::verificar_biblioteca(&conn, &FsStorage, profundo).map_err(|e| e.to_string())
}

/// Reencuentra por contenido los archivos movidos o renombrados fuera de la
/// app, buscándolos en las carpetas vigiladas. Devuelve cuántos reparó.
#[tauri::command(async)]
pub fn relocalizar_faltantes(state: State<AppState>) -> Result<usize, String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    let carpetas: Vec<PathBuf> = {
        let mut stmt = conn
            .prepare("SELECT ruta_absoluta FROM carpetas_vigiladas")
            .map_err(|e| e.to_string())?;
        let v = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .map(PathBuf::from)
            .collect();
        v
    };
    integridad::relocalizar_faltantes(&conn, &FsStorage, &carpetas)
        .map(|v| v.len())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn listar_papelera(state: State<AppState>) -> Result<Vec<EntradaPapelera>, String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    integridad::listar_papelera(&conn).map_err(|e| e.to_string())
}

/// Devuelve un archivo de la papelera a su ruta original y lo vuelve a indexar.
#[tauri::command(async)]
pub fn restaurar_de_papelera(state: State<AppState>, id: i64) -> Result<(), String> {
    let mut conn = state.pool.get().map_err(|e| e.to_string())?;
    let ruta = integridad::restaurar(&conn, &FsStorage, id)?;
    escaneo::anadir_archivos_sueltos(&mut conn, &[PathBuf::from(ruta)])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Borra para siempre una entrada de la papelera (o toda si `id` es None).
#[tauri::command]
pub fn vaciar_papelera(state: State<AppState>, id: Option<i64>) -> Result<usize, String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    integridad::vaciar(&conn, id)
}
