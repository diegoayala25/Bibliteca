use super::*;
use crate::importer::comic;
use std::path::Path;
use std::path::PathBuf;
use tauri::State;

/// Fija `total_paginas` la primera vez que se abre un PDF/EPUB en el
/// lector integrado (antes quedaba en 0 para siempre, por lo que el
/// trigger `trg_archivos_auto_terminado` nunca podía dispararse).
#[tauri::command]
pub fn establecer_total_paginas(
    state: State<AppState>,
    archivo_id: i64,
    total_paginas: i64,
) -> Result<(), String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE archivos SET total_paginas = ?1 WHERE id = ?2 AND (total_paginas IS NULL OR total_paginas = 0)",
        rusqlite::params![total_paginas, archivo_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Actualiza el progreso de lectura; los triggers SQL se encargan de
/// pasar automáticamente a LEYENDO/TERMINADO según corresponda.
#[tauri::command]
pub fn actualizar_progreso(
    state: State<AppState>,
    archivo_id: i64,
    pagina_actual: i64,
) -> Result<(), String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE archivos SET progreso_pagina = ?1, ultimo_acceso = CURRENT_TIMESTAMP WHERE id = ?2",
        rusqlite::params![pagina_actual, archivo_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Actualiza TOTAL y PROGRESO en una sola transacción y en ese orden.
/// Con dos invocaciones separadas (`establecer_total_paginas` +
/// `actualizar_progreso`) podían llegar invertidas y los triggers de
/// "terminado" (que solo reaccionan a cambios en `progreso_pagina`) veían
/// `total_paginas = 0`, dejando el documento en LEYENDO aunque estuviera
/// completo. Se usa para EPUB, TXT y DOCX (progreso porcentual, total 100).
#[tauri::command]
pub fn registrar_progreso_con_total(
    state: State<AppState>,
    archivo_id: i64,
    pagina_actual: i64,
    total_paginas: i64,
) -> Result<(), String> {
    if pagina_actual < 0 || total_paginas < 0 {
        return Err("Progreso y total no pueden ser negativos.".into());
    }
    let mut conn = state.pool.get().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE archivos SET total_paginas = ?1 WHERE id = ?2 AND total_paginas IS NOT ?1",
        rusqlite::params![total_paginas, archivo_id],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE archivos SET progreso_pagina = ?1, ultimo_acceso = CURRENT_TIMESTAMP WHERE id = ?2",
        rusqlite::params![pagina_actual, archivo_id],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

/// Extrae las páginas (imágenes) de un cómic CBZ/CBR para el lector
/// integrado. CBZ siempre funciona (es solo un ZIP); CBR depende de que
/// el sistema tenga `unrar` o `7z` instalado — si no los encuentra,
/// devuelve un error explicando por qué, para que el frontend ofrezca
/// abrir el archivo con la aplicación externa en su lugar.
#[tauri::command(async)]
pub fn leer_paginas_comic(
    state: State<AppState>,
    ruta: String,
) -> Result<Vec<comic::PaginaComic>, String> {
    verificar_archivo_registrado(&state, &ruta)?;
    let path = PathBuf::from(&ruta);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    match ext.as_str() {
        "cbz" => comic::extraer_paginas_cbz(&path).map_err(|e| e.to_string()),
        "cbr" => comic::extraer_paginas_cbr(&path).map_err(|e| e.to_string()),
        otro => Err(format!("Formato de cómic no soportado: {otro}")),
    }
}

/// Lee un archivo local y lo devuelve codificado en base64, para que el
/// lector integrado (PDF/EPUB/DOCX, ver Lector.tsx) lo pueda renderizar
/// sin depender del protocolo de assets de Tauri ni de permisos de scope
/// adicionales: basta con `core:default` + esta invocación.
/// NOTA: para archivos muy grandes esto duplica temporalmente el archivo
/// en memoria (bytes crudos + texto base64); es aceptable para libros/
/// PDFs típicos, pero convendría revisarlo si se esperan archivos de
/// varios cientos de MB.
#[tauri::command(async)]
pub fn leer_archivo_bytes(state: State<AppState>, ruta: String) -> Result<String, String> {
    use base64::Engine;
    verificar_archivo_registrado(&state, &ruta)?;
    let meta = std::fs::metadata(&ruta).map_err(|e| format!("No se pudo leer '{ruta}': {e}"))?;
    if !meta.is_file() {
        return Err("La ruta no corresponde a un archivo regular.".into());
    }
    if meta.len() > MAX_BYTES_LECTURA {
        return Err(format!(
            "El archivo pesa {} MB y supera el límite del lector integrado ({} MB). Ábrelo con una aplicación externa.",
            meta.len() / 1_048_576,
            MAX_BYTES_LECTURA / 1_048_576
        ));
    }
    let bytes = std::fs::read(&ruta).map_err(|e| format!("No se pudo leer '{ruta}': {e}"))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// Caché de la última extracción completa de un RAR real (solo CBR que no
/// es ZIP): extraer es costoso con `unrar`/`7z`, así que se hace una vez por
/// archivo abierto y las páginas se sirven de aquí una a una.
static CACHE_RAR: std::sync::Mutex<Option<(String, Vec<comic::PaginaComic>)>> =
    std::sync::Mutex::new(None);

/// Lista los nombres de página de un cómic SIN leer las imágenes.
#[tauri::command(async)]
pub fn listar_paginas_comic(state: State<AppState>, ruta: String) -> Result<Vec<String>, String> {
    verificar_archivo_registrado(&state, &ruta)?;
    let path = PathBuf::from(&ruta);
    if let Ok(n) = comic::listar_paginas_cbz(&path) {
        if !n.is_empty() {
            // Libera cualquier RAR previo para no retener decenas de MB en RAM.
            *CACHE_RAR.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Ok(n);
        }
    }
    // RAR real: se extrae una vez y se guarda en caché.
    let paginas = comic::extraer_paginas_cbr(&path).map_err(|e| e.to_string())?;
    let nombres = paginas.iter().map(|p| p.nombre.clone()).collect();
    *CACHE_RAR.lock().unwrap_or_else(|e| e.into_inner()) = Some((ruta, paginas));
    Ok(nombres)
}

/// Devuelve UNA página de un cómic (base64), por nombre.
#[tauri::command(async)]
pub fn leer_pagina_comic(
    state: State<AppState>,
    ruta: String,
    nombre: String,
) -> Result<comic::PaginaComic, String> {
    verificar_archivo_registrado(&state, &ruta)?;
    if let Ok(p) = comic::leer_pagina_cbz(&PathBuf::from(&ruta), &nombre) {
        return Ok(p);
    }
    let guardia = CACHE_RAR.lock().unwrap_or_else(|e| e.into_inner());
    match guardia.as_ref() {
        Some((r, paginas)) if *r == ruta => paginas
            .iter()
            .find(|p| p.nombre == nombre)
            .map(|p| comic::PaginaComic {
                nombre: p.nombre.clone(),
                datos_b64: p.datos_b64.clone(),
            })
            .ok_or_else(|| format!("No existe la página \"{nombre}\".")),
        _ => Err("Abre el cómic de nuevo: la caché de páginas expiró.".into()),
    }
}

/// Abre un archivo de la biblioteca con la aplicación predeterminada del
/// sistema. Vive en el backend (y no como permiso `opener:allow-open-path`
/// del frontend) para que solo pueda abrir rutas registradas: con un XSS,
/// el permiso abierto permitiría lanzar cualquier ejecutable del disco.
#[tauri::command]
pub fn abrir_archivo(
    app: tauri::AppHandle,
    state: State<AppState>,
    ruta: String,
) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    verificar_archivo_registrado(&state, &ruta)?;
    app.opener()
        .open_path(ruta, None::<&str>)
        .map_err(|e| e.to_string())
}

/// Muestra un archivo de la biblioteca en el explorador del sistema.
#[tauri::command]
pub fn revelar_archivo(
    app: tauri::AppHandle,
    state: State<AppState>,
    ruta: String,
) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    verificar_archivo_registrado(&state, &ruta)?;
    app.opener()
        .reveal_item_in_dir(ruta)
        .map_err(|e| e.to_string())
}

/// Tamaño de un archivo registrado, sin leer su contenido. Usado por el
/// lector de PDF para decidir si abrir "por bloques" (ver
/// `leer_rango_archivo`) o pedir el archivo entero como antes.
#[tauri::command]
pub fn tamano_archivo(state: State<AppState>, ruta: String) -> Result<i64, String> {
    verificar_archivo_registrado(&state, &ruta)?;
    crate::storage::rango::tamano(Path::new(&ruta))
}

/// Lee un rango de bytes de un archivo registrado, sin cargarlo entero en
/// memoria. Lo usa `PDFDataRangeTransport` (pdf.js) para documentos grandes.
#[tauri::command(async)]
pub fn leer_rango_archivo(
    state: State<AppState>,
    ruta: String,
    inicio: i64,
    longitud: i64,
) -> Result<String, String> {
    use base64::Engine;
    verificar_archivo_registrado(&state, &ruta)?;
    let datos = crate::storage::rango::leer_rango(Path::new(&ruta), inicio, longitud)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(datos))
}

/// Límite de tamaño para el lector integrado (base64 duplica la memoria).
const MAX_BYTES_LECTURA: u64 = 300 * 1024 * 1024;
