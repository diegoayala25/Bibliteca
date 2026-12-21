use super::*;
use tauri::State;

/// Activa/desactiva la sincronización de una carpeta ya registrada:
/// controla si esa carpeta participa de futuras reorganizaciones/
/// reindexados automáticos, Y si tiene un watcher en vivo vigilándola
/// ahora mismo (se activa/apaga en el acto, sin reiniciar la app).
#[tauri::command]
pub fn actualizar_sync_carpeta(
    app_handle: tauri::AppHandle,
    state: State<AppState>,
    ruta: String,
    activo: bool,
) -> Result<(), String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE carpetas_vigiladas SET sync_activo = ?1 WHERE ruta_absoluta = ?2",
        rusqlite::params![activo as i64, ruta],
    )
    .map_err(|e| e.to_string())?;
    drop(conn);
    state.watchers.sincronizar(&app_handle, &state.pool);
    Ok(())
}

/// Activa/desactiva que una carpeta vigilada se reorganice sola (con su
/// `plantilla_carpetas`, por defecto `"{tipo}/{autor}/{obra}"`) cada vez
/// que el watcher detecta un archivo nuevo ahí. Antes esta columna
/// existía en la base de datos desde el diseño original pero ningún
/// comando ni la UI la tocaban nunca — no había forma de activarla.
#[tauri::command]
pub fn actualizar_reorganizar_automatico(
    app_handle: tauri::AppHandle,
    state: State<AppState>,
    ruta: String,
    activo: bool,
) -> Result<(), String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE carpetas_vigiladas SET reorganizar_automatico = ?1 WHERE ruta_absoluta = ?2",
        rusqlite::params![activo as i64, ruta],
    )
    .map_err(|e| e.to_string())?;
    drop(conn);
    // Aunque esto no cambia qué carpetas se vigilan (solo si se
    // reorganizan solas), re-sincronizar es la forma más simple de que el
    // watcher en memoria recargue esta preferencia sin reiniciar la app.
    state.watchers.sincronizar(&app_handle, &state.pool);
    Ok(())
}

/// Config de sincronización tal como la muestra el panel de
/// Configuración: la carpeta elegida (si ya se configuró una) y el id
/// de este dispositivo (para que el usuario entienda qué archivo es
/// "el suyo" si mira la carpeta a mano).
#[derive(serde::Serialize)]
pub struct ConfigSyncProgreso {
    pub carpeta: Option<String>,
    pub dispositivo_id: String,
}

#[tauri::command]
pub fn obtener_config_sync(state: State<AppState>) -> Result<ConfigSyncProgreso, String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    Ok(ConfigSyncProgreso {
        carpeta: obtener_config(&state, "sync_carpeta"),
        dispositivo_id: crate::sync_progreso::id_dispositivo(&conn)?,
    })
}

#[tauri::command]
pub fn configurar_carpeta_sync(state: State<AppState>, carpeta: String) -> Result<(), String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO configuracion (clave, valor) VALUES ('sync_carpeta', ?1)
         ON CONFLICT(clave) DO UPDATE SET valor = excluded.valor",
        rusqlite::params![carpeta],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Dispara el sync liviano de progreso de lectura (exporta el estado de
/// este dispositivo, importa el de los demás que encuentre en la misma
/// carpeta). Se usa tanto para el botón manual "Sincronizar ahora" como
/// para el sync automático al abrir/cerrar la app.
#[tauri::command(async)]
pub fn sincronizar_progreso(
    state: State<AppState>,
) -> Result<crate::sync_progreso::ResultadoSyncProgreso, String> {
    let carpeta = obtener_config(&state, "sync_carpeta")
        .ok_or_else(|| "Todavía no configuraste una carpeta de sincronización.".to_string())?;
    let mut conn = state.pool.get().map_err(|e| e.to_string())?;
    crate::sync_progreso::ejecutar(&mut conn, &carpeta)
}
