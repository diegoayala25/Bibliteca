use super::*;
use tauri::State;

/// Valida el token contra Telegram, lo guarda, y arranca el polling en
/// segundo plano que descarga automáticamente los documentos que le
/// lleguen al bot (por chat privado, o en un grupo/canal donde el bot
/// esté agregado) e indexa los formatos soportados en la biblioteca.
#[tauri::command]
pub async fn telegram_conectar(
    state: State<'_, AppState>,
    app_handle: tauri::AppHandle,
    token: String,
) -> Result<crate::telegram::InfoTelegram, String> {
    let token = token.trim().to_string();
    if token.is_empty() {
        return Err("El token no puede estar vacío.".into());
    }

    let username = crate::telegram::validar_token(&token).await?;

    {
        let conn = state.pool.get().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO configuracion (clave, valor) VALUES ('telegram_token', ?1)
             ON CONFLICT(clave) DO UPDATE SET valor = excluded.valor",
            rusqlite::params![state.secretos.cifrar(&token).map_err(|e| e.to_string())?],
        )
        .map_err(|e| e.to_string())?;
    }

    *state.telegram.token.lock().unwrap() = Some(token.clone());
    *state.telegram.bot_username.lock().unwrap() = Some(username.clone());

    let carpeta_descargas = state
        .db_path
        .parent()
        .map(|p| p.join("telegram_descargas"))
        .ok_or("No se pudo determinar la carpeta de descargas")?;

    crate::telegram::iniciar_polling(
        app_handle,
        state.pool.clone(),
        state.telegram.clone(),
        token,
        carpeta_descargas,
    );

    Ok(state.telegram.info())
}

/// Estado actual de la conexión (para pintar el panel de Configuración).
#[tauri::command]
pub fn telegram_estado(state: State<AppState>) -> crate::telegram::InfoTelegram {
    state.telegram.info()
}

/// Corta el polling y olvida el token guardado.
#[tauri::command]
pub fn telegram_desconectar(state: State<AppState>) -> Result<(), String> {
    crate::telegram::detener_polling(&state.telegram);
    *state.telegram.token.lock().unwrap() = None;
    *state.telegram.bot_username.lock().unwrap() = None;

    let conn = state.pool.get().map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM configuracion WHERE clave = 'telegram_token'",
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(serde::Serialize)]
pub struct ChatsTelegram {
    pub autorizados: Vec<i64>,
    pub ultimo_rechazado: Option<i64>,
}

#[tauri::command]
pub fn telegram_chats_info(state: State<AppState>) -> Result<ChatsTelegram, String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    let ultimo_rechazado = conn
        .query_row(
            "SELECT valor FROM configuracion WHERE clave = 'telegram_ultimo_chat_rechazado'",
            [],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|v| v.parse().ok());
    Ok(ChatsTelegram {
        autorizados: crate::telegram::leer_chats_autorizados(&conn),
        ultimo_rechazado,
    })
}

#[tauri::command]
pub fn telegram_autorizar_chat(
    state: State<AppState>,
    chat_id: i64,
) -> Result<ChatsTelegram, String> {
    {
        let conn = state.pool.get().map_err(|e| e.to_string())?;
        let mut ids = crate::telegram::leer_chats_autorizados(&conn);
        if !ids.contains(&chat_id) {
            ids.push(chat_id);
        }
        crate::telegram::guardar_chats_autorizados(&conn, &ids).map_err(|e| e.to_string())?;
    }
    telegram_chats_info(state)
}

#[tauri::command]
pub fn telegram_revocar_chat(
    state: State<AppState>,
    chat_id: i64,
) -> Result<ChatsTelegram, String> {
    {
        let conn = state.pool.get().map_err(|e| e.to_string())?;
        let ids: Vec<i64> = crate::telegram::leer_chats_autorizados(&conn)
            .into_iter()
            .filter(|i| *i != chat_id)
            .collect();
        crate::telegram::guardar_chats_autorizados(&conn, &ids).map_err(|e| e.to_string())?;
    }
    telegram_chats_info(state)
}
