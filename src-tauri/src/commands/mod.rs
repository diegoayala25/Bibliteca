use crate::db::Pool;
use std::path::PathBuf;
use tauri::State;

pub mod almacenamiento;
pub mod biblioteca;
pub mod lectura;
pub mod metadatos;
pub mod reorganizacion;
pub mod sincronizacion;
pub mod telegram;
pub mod tts;
pub use almacenamiento::*;
pub use biblioteca::*;
pub use lectura::*;
pub use metadatos::*;
pub use reorganizacion::*;
pub use sincronizacion::*;
pub use telegram::*;
pub use tts::*;

impl AppState {
    /// Carpeta de la papelera de la app (junto a la base de datos).
    pub fn dir_papelera(&self) -> PathBuf {
        self.db_path
            .parent()
            .map(|p| p.join("papelera"))
            .unwrap_or_else(|| PathBuf::from("papelera"))
    }
}

pub struct AppState {
    pub pool: Pool,
    pub db_path: PathBuf,
    pub tts: crate::tts::motor_nativo::EstadoTts,
    pub telegram: std::sync::Arc<crate::telegram::EstadoTelegram>,
    pub watchers: crate::watcher::GestorWatchers,
    pub secretos: std::sync::Arc<crate::secretos::Secretos>,
    pub jobs: crate::jobs::JobManager,
}

/// Seguridad: el frontend solo puede pedir leer rutas que estén
/// registradas en la biblioteca (`archivos.ruta_local`). Antes cualquier
/// ruta del disco era legible desde la WebView (p. ej. `~/.ssh/id_rsa`).
pub(crate) fn verificar_archivo_registrado(
    state: &State<AppState>,
    ruta: &str,
) -> Result<(), String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    let existe: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM archivos WHERE ruta_local = ?1)",
            rusqlite::params![ruta],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if existe {
        Ok(())
    } else {
        Err("Ese archivo no pertenece a la biblioteca.".into())
    }
}

pub(crate) fn obtener_config(state: &State<AppState>, clave: &str) -> Option<String> {
    let conn = state.pool.get().ok()?;
    conn.query_row(
        "SELECT valor FROM configuracion WHERE clave = ?1",
        rusqlite::params![clave],
        |r| r.get(0),
    )
    .ok()
}
