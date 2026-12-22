use super::*;
use crate::importer::escaneo::{self};
use crate::scrapers::{
    anilist::AniListProvider, mangadex::MangaDexProvider, MetadatosObra, ProveedorMetadatos,
};
use tauri::State;

/// Resultado de la búsqueda: resultados y errores por proveedor, para que la
/// UI distinga "sin resultados" de "el servicio no respondió".
#[derive(serde::Serialize)]
pub struct BusquedaMetadatos {
    pub resultados: Vec<MetadatosObra>,
    pub errores: Vec<String>,
    pub total_proveedores: usize,
}

/// Búsqueda automática/manual de metadatos en proveedores externos.
/// Falla de forma controlada (offline-first) si no hay conexión.
/// Limpia el título antes de buscar: los nombres de archivo suelen traer
/// tags de grupo de traducción "[HT]"/"[HitoribocchiTL]", indicadores de
/// volumen "V03"/"Volumen11" o la palabra "Completo", que ensucian la
/// búsqueda en MangaDex/AniList y hacían que casi nunca encontrara nada.
#[tauri::command]
pub async fn buscar_metadatos_externos(titulo: String) -> Result<BusquedaMetadatos, String> {
    let proveedores: Vec<Box<dyn ProveedorMetadatos + Send + Sync>> = vec![
        Box::new(MangaDexProvider::new()),
        Box::new(AniListProvider::new()),
        Box::new(crate::scrapers::google_books::GoogleBooksProvider::new()),
        Box::new(crate::scrapers::open_library::OpenLibraryProvider::new()),
        Box::new(crate::scrapers::jikan::JikanProvider::new()),
        Box::new(crate::scrapers::crossref::CrossRefProvider::new()),
    ];
    let titulo_limpio = escaneo::limpiar_titulo_busqueda(&titulo);
    let (resultados, errores) =
        crate::scrapers::buscar_en_todos(&proveedores, &titulo_limpio).await;
    Ok(BusquedaMetadatos {
        resultados,
        errores,
        total_proveedores: proveedores.len(),
    })
}

/// Aplica a una obra los metadatos que el usuario eligió entre los
/// resultados de `buscar_metadatos_externos` (botón "Actualizar de
/// Internet" del Inspector), y deja constancia en `metadatos_externos`.
#[tauri::command]
pub fn aplicar_metadatos_obra(
    state: State<AppState>,
    obra_id: i64,
    metadatos: MetadatosObra,
) -> Result<(), String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE obras SET titulo_original = ?1, estado = ?2, sinopsis = ?3, fecha_inicio = ?4,
             portada_path = COALESCE(?5, portada_path), updated_at = CURRENT_TIMESTAMP
         WHERE id = ?6",
        rusqlite::params![
            metadatos.titulo_original,
            metadatos.estado,
            metadatos.sinopsis,
            metadatos.fecha_inicio,
            metadatos.portada_url,
            obra_id,
        ],
    )
    .map_err(|e| e.to_string())?;

    // Autores devueltos por el proveedor: antes se descartaban. Se vinculan
    // (reutilizando autores existentes sin distinguir mayúsculas) SIN borrar
    // los autores que la obra ya tenía.
    for nombre in metadatos
        .autores
        .iter()
        .map(|a| a.trim())
        .filter(|a| !a.is_empty())
    {
        let autor_id: i64 = match conn.query_row(
            "SELECT id FROM autores WHERE nombre = ?1 COLLATE NOCASE",
            rusqlite::params![nombre],
            |r| r.get(0),
        ) {
            Ok(id) => id,
            Err(_) => {
                conn.execute(
                    "INSERT INTO autores (nombre) VALUES (?1)",
                    rusqlite::params![nombre],
                )
                .map_err(|e| e.to_string())?;
                conn.last_insert_rowid()
            }
        };
        conn.execute(
            "INSERT OR IGNORE INTO obras_autores (obra_id, autor_id, rol) VALUES (?1, ?2, 'AUTOR')",
            rusqlite::params![obra_id, autor_id],
        )
        .map_err(|e| e.to_string())?;
    }

    conn.execute(
        "INSERT INTO metadatos_externos (obra_id, proveedor, id_externo, datos_json)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(obra_id, proveedor) DO UPDATE SET
             id_externo = excluded.id_externo,
             datos_json = excluded.datos_json,
             updated_at = CURRENT_TIMESTAMP",
        rusqlite::params![
            obra_id,
            metadatos.proveedor,
            metadatos.id_externo,
            serde_json::to_string(&metadatos).map_err(|e| e.to_string())?,
        ],
    )
    .map_err(|e| e.to_string())?;

    Ok(())
}

/// Decodifica el prefijo `data:image/xxx;base64,` de una data URL y
/// devuelve (bytes, extensión). No usa una librería de parseo de data
/// URLs completa a propósito: solo necesitamos este caso específico
/// (generado por nuestro propio frontend, nunca por el usuario a mano).
fn decodificar_data_url(data_url: &str) -> Result<(Vec<u8>, &'static str), String> {
    let (prefijo, datos_b64) = data_url
        .split_once(",")
        .ok_or("La portada generada no tiene el formato esperado (data URL)")?;
    let extension = if prefijo.contains("png") {
        "png"
    } else {
        "jpg"
    };
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, datos_b64)
        .map_err(|e| format!("No se pudo decodificar la portada: {e}"))?;
    Ok((bytes, extension))
}

/// Guarda la portada generada automáticamente (primera página de un PDF,
/// portada embebida de un EPUB, primera página de un cómic) como archivo
/// físico en `app_data_dir/portadas/{obra_id}.{ext}`, y solo la RUTA en
/// `obras.portada_path` — antes se guardaba la imagen completa como data
/// URL directamente en la base de datos, y esa cadena viajaba entera
/// dentro del JSON del árbol en cada refresco de la biblioteca (para 500
/// libros, cientos de MB de String en cada `obtener_arbol`).
#[tauri::command(async)]
pub fn guardar_portada_generada(
    state: State<'_, AppState>,
    obra_id: i64,
    data_url: String,
) -> Result<(), String> {
    let (bytes, extension) = decodificar_data_url(&data_url)?;

    let carpeta_portadas = state
        .db_path
        .parent()
        .ok_or("No se pudo determinar la carpeta de datos de la app")?
        .join("portadas");
    std::fs::create_dir_all(&carpeta_portadas).map_err(|e| e.to_string())?;

    let ruta = carpeta_portadas.join(format!("{obra_id}.{extension}"));
    std::fs::write(&ruta, &bytes).map_err(|e| e.to_string())?;

    let conn = state.pool.get().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE obras SET portada_path = ?1 WHERE id = ?2 AND (portada_path IS NULL OR portada_path = '')",
        rusqlite::params![ruta.to_string_lossy().to_string(), obra_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(serde::Deserialize)]
pub struct MetadatosManual {
    pub titulo: String,
    pub titulo_original: Option<String>,
    pub autor_nombre: Option<String>,
    pub sinopsis: Option<String>,
    pub estado: String,
    pub fecha_inicio: Option<String>,
}

/// Edición manual de metadatos, para cuando "Actualizar de Internet" no
/// encuentra coincidencias (obras muy nuevas, muy nicho, o que no están
/// en MangaDex/AniList). Si se indica `autor_nombre`, reemplaza el autor
/// "AUTOR" de la obra (crea el autor si no existía todavía).
#[tauri::command]
pub fn actualizar_metadatos_manual(
    state: State<AppState>,
    obra_id: i64,
    datos: MetadatosManual,
) -> Result<(), String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;

    conn.execute(
        "UPDATE obras SET titulo = ?1, titulo_original = ?2, sinopsis = ?3, estado = ?4,
             fecha_inicio = ?5, updated_at = CURRENT_TIMESTAMP
         WHERE id = ?6",
        rusqlite::params![
            datos.titulo,
            datos.titulo_original,
            datos.sinopsis,
            datos.estado,
            datos.fecha_inicio,
            obra_id
        ],
    )
    .map_err(|e| e.to_string())?;

    if let Some(nombre) = datos
        .autor_nombre
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        // Comparación insensible a mayúsculas/minúsculas: sin esto, escribir
        // "yomu" y luego "Yomu Mishima" para la misma obra crea dos autores
        // distintos en vez de reutilizar el que ya existía. Si ya existe una
        // variante (con cualquier capitalización), se reutiliza tal cual
        // está guardada — no se sobrescribe su nombre canónico solo porque
        // esta vez se tipeó distinto, para no afectar a sus otras obras.
        let autor_id: i64 = match conn.query_row(
            "SELECT id FROM autores WHERE nombre = ?1 COLLATE NOCASE",
            rusqlite::params![nombre],
            |r| r.get(0),
        ) {
            Ok(id) => id,
            Err(_) => {
                conn.execute(
                    "INSERT INTO autores (nombre) VALUES (?1)",
                    rusqlite::params![nombre],
                )
                .map_err(|e| e.to_string())?;
                conn.last_insert_rowid()
            }
        };
        conn.execute(
            "DELETE FROM obras_autores WHERE obra_id = ?1 AND rol = 'AUTOR'",
            rusqlite::params![obra_id],
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR IGNORE INTO obras_autores (obra_id, autor_id, rol) VALUES (?1, ?2, 'AUTOR')",
            rusqlite::params![obra_id, autor_id],
        )
        .map_err(|e| e.to_string())?;

        // Limpieza: si al reasignar la obra algún autor se quedó sin obras
        // (p. ej. el "Autor Desconocido" original de este archivo, o una
        // variante de nombre creada por error en un intento anterior), se
        // borra en vez de dejarlo colgado para siempre en la jerarquía con
        // un contador en 0.
        conn.execute(
            "DELETE FROM autores WHERE id NOT IN (SELECT DISTINCT autor_id FROM obras_autores)",
            [],
        )
        .map_err(|e| e.to_string())?;
    }

    Ok(())
}

#[derive(serde::Serialize)]
pub struct Etiqueta {
    pub id: i64,
    pub nombre: String,
    pub total_obras: i64,
}

/// Lista todas las etiquetas existentes con cuántas obras tiene cada una
/// (para la sección "Etiquetas" de la barra lateral).
#[tauri::command]
pub fn listar_etiquetas(state: State<AppState>) -> Result<Vec<Etiqueta>, String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT et.id, et.nombre, COUNT(oet.obra_id)
             FROM etiquetas et
             LEFT JOIN obras_etiquetas oet ON oet.etiqueta_id = et.id
             GROUP BY et.id
             ORDER BY et.nombre COLLATE NOCASE",
        )
        .map_err(|e| e.to_string())?;
    let filas = stmt
        .query_map([], |r| {
            Ok(Etiqueta {
                id: r.get(0)?,
                nombre: r.get(1)?,
                total_obras: r.get(2)?,
            })
        })
        .map_err(|e| e.to_string())?;
    filas
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())
}

/// Asigna una etiqueta a una obra por nombre: la reutiliza si ya existe
/// (comparación insensible a mayúsculas, igual que con los autores, para
/// no terminar con "Isekai" y "isekai" como etiquetas distintas) o la crea
/// si es la primera vez que se usa.
#[tauri::command]
pub fn asignar_etiqueta(
    state: State<AppState>,
    obra_id: i64,
    nombre: String,
) -> Result<Etiqueta, String> {
    let nombre = nombre.trim().to_string();
    if nombre.is_empty() {
        return Err("El nombre de la etiqueta no puede estar vacío.".into());
    }
    let conn = state.pool.get().map_err(|e| e.to_string())?;

    let etiqueta_id: i64 = match conn.query_row(
        "SELECT id FROM etiquetas WHERE nombre = ?1 COLLATE NOCASE",
        rusqlite::params![nombre],
        |r| r.get(0),
    ) {
        Ok(id) => id,
        Err(_) => {
            conn.execute(
                "INSERT INTO etiquetas (nombre) VALUES (?1)",
                rusqlite::params![nombre],
            )
            .map_err(|e| e.to_string())?;
            conn.last_insert_rowid()
        }
    };

    conn.execute(
        "INSERT OR IGNORE INTO obras_etiquetas (obra_id, etiqueta_id) VALUES (?1, ?2)",
        rusqlite::params![obra_id, etiqueta_id],
    )
    .map_err(|e| e.to_string())?;

    let nombre_final: String = conn
        .query_row(
            "SELECT nombre FROM etiquetas WHERE id = ?1",
            rusqlite::params![etiqueta_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;

    Ok(Etiqueta {
        id: etiqueta_id,
        nombre: nombre_final,
        total_obras: 0,
    })
}

/// Quita una etiqueta de una obra. Si esa etiqueta se queda sin ninguna
/// obra asociada en toda la biblioteca, se borra (mismo criterio de
/// limpieza que ya aplicamos a autores huérfanos).
#[tauri::command]
pub fn quitar_etiqueta(
    state: State<AppState>,
    obra_id: i64,
    etiqueta_id: i64,
) -> Result<(), String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM obras_etiquetas WHERE obra_id = ?1 AND etiqueta_id = ?2",
        rusqlite::params![obra_id, etiqueta_id],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM etiquetas WHERE id NOT IN (SELECT DISTINCT etiqueta_id FROM obras_etiquetas)",
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}
