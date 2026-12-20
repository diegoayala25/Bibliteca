use super::*;
use crate::tts::sanitizer::sanear_para_tts;
use tauri::State;

/// Sanea un texto crudo (extraído de PDF/EPUB) para el reproductor TTS,
/// devolviendo las oraciones ya listas para resaltado tipo karaoke.
#[tauri::command]
pub fn preparar_texto_tts(texto_crudo: String) -> Vec<String> {
    sanear_para_tts(&texto_crudo).oraciones
}

/// Indica si hay algún motor de voz del sistema operativo utilizable,
/// para que el frontend decida si mostrar el fallback nativo cuando la
/// Web Speech API del WebView no está disponible (típico en WebKitGTK/
/// Linux, donde `window.speechSynthesis` directamente no existe).
#[tauri::command(async)]
pub fn tts_nativo_disponible() -> bool {
    crate::tts::motor_nativo::nativo_disponible()
}

/// Pronuncia `texto` con el motor de voz del sistema operativo. Bloquea
/// hasta que termine de hablar (o hasta que `detener_tts_nativo` lo
/// corte desde otra invocación, o hasta el timeout de seguridad),
/// imitando el comportamiento de `SpeechSynthesisUtterance.onend` de la
/// Web Speech API para que el frontend pueda tratar ambos motores de la
/// misma forma. `idioma` es `"es"` o `"en"` — evita forzar pronunciación
/// en español sobre texto en otro idioma (y viceversa).
#[tauri::command(async)]
pub fn hablar_tts_nativo(
    state: State<AppState>,
    texto: String,
    velocidad: f32,
    idioma: String,
) -> Result<(), String> {
    let modelo_piper = obtener_config(&state, "piper_modelo_ruta");
    crate::tts::motor_nativo::hablar(
        &state.tts,
        &texto,
        velocidad,
        &idioma,
        modelo_piper.as_deref(),
    )
}

/// Corta la locución nativa en curso, si hay alguna.
#[tauri::command(async)]
pub fn detener_tts_nativo(state: State<AppState>) -> Result<(), String> {
    crate::tts::motor_nativo::detener(&state.tts);
    Ok(())
}

const PIPER_VOZ_ES_ONNX: &str =
    "https://huggingface.co/rhasspy/piper-voices/resolve/main/es/es_ES/davefx/medium/es_ES-davefx-medium.onnx";

const PIPER_VOZ_ES_JSON: &str =
    "https://huggingface.co/rhasspy/piper-voices/resolve/main/es/es_ES/davefx/medium/es_ES-davefx-medium.onnx.json";

/// Descarga una voz neuronal en español (MIT, ~60 MB) desde el
/// repositorio oficial de modelos de Piper y la deja configurada al
/// toque, sin que el usuario tenga que ir a buscar un archivo .onnx a
/// mano. Requiere que el binario `piper` ya esté instalado por separado
/// (esto solo resuelve el modelo, no el ejecutable).
#[tauri::command(async)]
pub async fn descargar_voz_piper(state: State<'_, AppState>) -> Result<String, String> {
    let carpeta_voces = state
        .db_path
        .parent()
        .ok_or("No se pudo determinar la carpeta de datos de la app")?
        .join("voces");
    std::fs::create_dir_all(&carpeta_voces).map_err(|e| e.to_string())?;

    let ruta_onnx = carpeta_voces.join("es_ES-davefx-medium.onnx");
    let ruta_json = carpeta_voces.join("es_ES-davefx-medium.onnx.json");

    // Modelo de ~60 MB: timeout generoso pero finito, y verificación de que
    // la descarga no sea una página de error antes de escribirla.
    let cliente = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(900))
        .build()
        .map_err(|e| e.to_string())?;
    for (url, destino) in [
        (PIPER_VOZ_ES_ONNX, &ruta_onnx),
        (PIPER_VOZ_ES_JSON, &ruta_json),
    ] {
        let respuesta = cliente
            .get(url)
            .send()
            .await
            .map_err(|e| format!("No se pudo conectar a Hugging Face: {e}"))?;
        if !respuesta.status().is_success() {
            return Err(format!(
                "Hugging Face respondió con error ({})",
                respuesta.status()
            ));
        }
        let bytes = respuesta
            .bytes()
            .await
            .map_err(|e| format!("Se cortó la descarga: {e}"))?;
        std::fs::write(destino, &bytes).map_err(|e| e.to_string())?;
    }

    let ruta_final = ruta_onnx.to_string_lossy().to_string();
    establecer_modelo_piper(state, Some(ruta_final.clone()))?;
    Ok(ruta_final)
}

/// Ruta al modelo de voz Piper (.onnx) configurado, si hay alguno. Piper
/// da una voz sensiblemente más natural que espeak (síntesis neuronal en
/// vez de por formantes), pero requiere que el usuario instale el
/// binario y descargue un modelo — es opcional, no un requisito.
#[tauri::command]
pub fn obtener_modelo_piper(state: State<AppState>) -> Option<String> {
    obtener_config(&state, "piper_modelo_ruta")
}

/// Guarda (o, si `ruta` es `None`, quita) la ruta al modelo Piper.
#[tauri::command]
pub fn establecer_modelo_piper(state: State<AppState>, ruta: Option<String>) -> Result<(), String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    match ruta {
        Some(r) => conn.execute(
            "INSERT INTO configuracion (clave, valor) VALUES ('piper_modelo_ruta', ?1)
             ON CONFLICT(clave) DO UPDATE SET valor = excluded.valor",
            rusqlite::params![r],
        ),
        None => conn.execute(
            "DELETE FROM configuracion WHERE clave = 'piper_modelo_ruta'",
            [],
        ),
    }
    .map_err(|e| e.to_string())?;
    Ok(())
}
