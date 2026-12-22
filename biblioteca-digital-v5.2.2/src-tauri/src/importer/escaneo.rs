use crate::importer::renamer::calcular_hash_archivo;
use regex::Regex;
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use walkdir::WalkDir;

pub const EXTENSIONES_SOPORTADAS: &[&str] = &[
    "pdf", "epub", "cbz", "cbr", "mobi", "azw3", "docx", "txt", "xlsx", "xls",
];

/// Resultado devuelto al frontend tras un escaneo, para mostrar un
/// resumen ("N archivos nuevos, M ya existían...") en la UI.
#[derive(Debug, Default, serde::Serialize)]
pub struct ResultadoEscaneo {
    pub archivos_nuevos: i64,
    pub archivos_omitidos: i64,
    pub obras_creadas: i64,
    pub autores_creados: i64,
}

fn formato_desde_extension(ext: &str) -> &'static str {
    match ext.to_lowercase().as_str() {
        "pdf" => "PDF",
        "epub" => "EPUB",
        "cbz" => "CBZ",
        "cbr" => "CBR",
        "mobi" => "MOBI",
        "azw3" => "AZW3",
        "docx" => "DOCX",
        "txt" => "TXT",
        "xlsx" | "xls" => "XLSX",
        _ => "OTHER",
    }
}

/// Heurística conservadora: sólo mapea a un tipo cuando la extensión lo
/// deja claro (cómics -> MANGA, ebooks -> BOOK). El resto queda en
/// "OTHER" para que el usuario lo reclasifique desde el inspector.
fn tipo_obra_desde_extension(ext: &str) -> &'static str {
    match ext.to_lowercase().as_str() {
        "cbz" | "cbr" => "MANGA",
        "epub" | "mobi" | "azw3" | "docx" | "txt" => "BOOK",
        _ => "OTHER",
    }
}

fn extraer_numero(nombre: &str, patrones: &[Regex]) -> Option<f64> {
    for re in patrones {
        if let Some(cap) = re.captures(nombre) {
            if let Some(m) = cap.get(1) {
                if let Ok(n) = m.as_str().replace(',', ".").parse::<f64>() {
                    return Some(n);
                }
            }
        }
    }
    None
}

fn re_espacios() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s+").expect("regex espacios válida"))
}

/// Reconoce "Vol 01", "Volumen 3", "Tomo 2", etc. en el nombre de archivo.
fn extraer_volumen(nombre: &str) -> Option<f64> {
    static PATRONES: OnceLock<Vec<Regex>> = OnceLock::new();
    let res = PATRONES.get_or_init(|| {
        [
            r"(?i)vol(?:umen|\.)?\s*[_\-]?\s*(\d+(?:[.,]\d+)?)",
            r"(?i)\btomo\s*(\d+(?:[.,]\d+)?)",
        ]
        .into_iter()
        .filter_map(|p| Regex::new(p).ok())
        .collect()
    });
    extraer_numero(nombre, res)
}

/// Reconoce "Cap 12", "Capítulo 3", "Ch.5", "#7", etc.
fn extraer_capitulo(nombre: &str) -> Option<f64> {
    static PATRONES: OnceLock<Vec<Regex>> = OnceLock::new();
    let res = PATRONES.get_or_init(|| {
        [
            r"(?i)cap(?:[ií]tulo|\.)?\s*[_\-]?\s*(\d+(?:[.,]\d+)?)",
            r"(?i)\bch(?:apter)?\.?\s*(\d+(?:[.,]\d+)?)",
            r"#\s*(\d+(?:[.,]\d+)?)",
        ]
        .into_iter()
        .filter_map(|p| Regex::new(p).ok())
        .collect()
    });
    extraer_numero(nombre, res)
}

/// Limpia un nombre de archivo (sin extensión) para usarlo como título:
/// convierte separadores típicos de nombres de archivo en espacios y
/// colapsa espacios repetidos.
fn limpiar_titulo_desde_archivo(stem: &str) -> String {
    let con_espacios: String = stem
        .chars()
        .map(|c| if c == '_' || c == '.' { ' ' } else { c })
        .collect();
    let colapsado = re_espacios().replace_all(&con_espacios, " ").to_string();
    let limpio = colapsado.trim();
    if limpio.is_empty() {
        stem.to_string()
    } else {
        limpio.to_string()
    }
}

/// Deriva Autor/Obra a partir de la estructura de carpetas del archivo,
/// asumiendo el layout recomendado `Autor/Obra/archivo.ext`. Si la
/// profundidad no alcanza, recurre a valores por defecto razonables en
/// vez de fallar: el usuario siempre puede reclasificar después.
///
/// `obra_por_archivo`: cuando es `true` (archivos sueltos añadidos con
/// "+ Añadir archivos/carpetas" -> archivos, en vez de una carpeta
/// completa), y la estructura de carpetas no alcanza a distinguir
/// Autor/Obra, se usa el propio nombre del archivo como título en vez
/// de agrupar TODOS los archivos sueltos de la misma carpeta (p. ej.
/// "Descargas") bajo una única obra ficticia — que es lo que hacía que
/// dos PDFs distintos terminaran mostrándose como "1 obra" con 2
/// capítulos, e impedía encontrarlos por su título real al buscar.
fn derivar_autor_obra(ruta: &Path, raiz: &Path, obra_por_archivo: bool) -> (String, String) {
    let relativa = ruta.strip_prefix(raiz).unwrap_or(ruta);
    let componentes: Vec<String> = relativa
        .parent()
        .map(|p| {
            p.components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();

    let nombre_archivo = ruta
        .file_stem()
        .map(|s| limpiar_titulo_desde_archivo(&s.to_string_lossy()))
        .unwrap_or_else(|| "Sin título".to_string());

    match componentes.len() {
        0 => (
            "Autor Desconocido".to_string(),
            if obra_por_archivo {
                nombre_archivo
            } else {
                "Sin Clasificar".to_string()
            },
        ),
        1 => (
            "Autor Desconocido".to_string(),
            if obra_por_archivo {
                nombre_archivo
            } else {
                componentes[0].clone()
            },
        ),
        _ => (
            componentes[componentes.len() - 2].clone(),
            componentes[componentes.len() - 1].clone(),
        ),
    }
}

/// Limpia un título "sucio" (tal como suele venir en nombres de archivo
/// de scans/traducciones) antes de mandarlo a buscar en MangaDex/AniList:
/// quita tags entre corchetes/paréntesis (grupo de traducción, "[HT]"),
/// indicadores de volumen/capítulo ("V03", "Volumen11", "Vol. 2"),
/// la palabra suelta "Completo" y guiones/espacios sobrantes al final.
pub fn limpiar_titulo_busqueda(titulo: &str) -> String {
    static RE_TAGS: OnceLock<Regex> = OnceLock::new();
    static RE_VOL_CAP: OnceLock<Regex> = OnceLock::new();
    static RE_COLA: OnceLock<Regex> = OnceLock::new();

    let re_tags = RE_TAGS.get_or_init(|| Regex::new(r"[\[(][^\])]*[\])]").expect("regex tags"));
    let re_vol_cap = RE_VOL_CAP.get_or_init(|| {
        Regex::new(
            r"(?i)\b(vol(?:umen|\.)?\s*\.?\s*\d+|v\d{1,3}|cap(?:[ií]tulo|\.)?\s*\d+|ch(?:apter)?\.?\s*\d+|completo)\b",
        )
        .expect("regex vol/cap")
    });
    let re_cola = RE_COLA.get_or_init(|| Regex::new(r"[\s\-–—]+$").expect("regex cola"));

    let mut t = re_tags.replace_all(titulo, "").to_string();
    t = re_vol_cap.replace_all(&t, "").to_string();
    t = t.replace('_', " ");
    t = re_cola.replace_all(&t, "").to_string();
    t = re_espacios().replace_all(&t, " ").to_string();

    let limpio = t.trim();
    if limpio.is_empty() {
        titulo.to_string()
    } else {
        limpio.to_string()
    }
}

fn obtener_o_crear_autor(
    tx: &rusqlite::Transaction,
    nombre: &str,
) -> rusqlite::Result<(i64, bool)> {
    if let Ok(id) = tx.query_row(
        "SELECT id FROM autores WHERE nombre = ?1",
        params![nombre],
        |r| r.get(0),
    ) {
        return Ok((id, false));
    }
    tx.execute("INSERT INTO autores (nombre) VALUES (?1)", params![nombre])?;
    Ok((tx.last_insert_rowid(), true))
}

fn obtener_o_crear_obra(
    tx: &rusqlite::Transaction,
    titulo: &str,
    tipo: &str,
    autor_id: i64,
) -> rusqlite::Result<(i64, bool)> {
    let existente: Option<i64> = tx
        .query_row(
            "SELECT o.id FROM obras o
             JOIN obras_autores oa ON oa.obra_id = o.id
             WHERE o.titulo = ?1 AND oa.autor_id = ?2",
            params![titulo, autor_id],
            |r| r.get(0),
        )
        .ok();

    if let Some(id) = existente {
        return Ok((id, false));
    }

    tx.execute(
        "INSERT INTO obras (titulo, tipo, estado) VALUES (?1, ?2, 'UNKNOWN')",
        params![titulo, tipo],
    )?;
    let obra_id = tx.last_insert_rowid();
    tx.execute(
        "INSERT OR IGNORE INTO obras_autores (obra_id, autor_id, rol) VALUES (?1, ?2, 'AUTOR')",
        params![obra_id, autor_id],
    )?;
    Ok((obra_id, true))
}

/// Inserta un único archivo ya localizado en disco, creando Autor/Obra
/// según haga falta. Omite silenciosamente extensiones no soportadas y
/// archivos cuya `ruta_local` ya está indexada.
fn procesar_archivo(
    tx: &rusqlite::Transaction,
    ruta: &Path,
    raiz: &Path,
    obra_por_archivo: bool,
    resultado: &mut ResultadoEscaneo,
) -> anyhow::Result<()> {
    let ext = match ruta.extension().and_then(|e| e.to_str()) {
        Some(e) if EXTENSIONES_SOPORTADAS.contains(&e.to_lowercase().as_str()) => e.to_lowercase(),
        _ => return Ok(()),
    };

    let ruta_str = ruta.to_string_lossy().to_string();
    let ya_existe: bool = tx
        .query_row(
            "SELECT 1 FROM archivos WHERE ruta_local = ?1",
            params![ruta_str],
            |_| Ok(true),
        )
        .unwrap_or(false);
    if ya_existe {
        resultado.archivos_omitidos += 1;
        return Ok(());
    }

    let (autor_nombre, obra_titulo) = derivar_autor_obra(ruta, raiz, obra_por_archivo);
    let (autor_id, autor_nuevo) = obtener_o_crear_autor(tx, &autor_nombre)?;
    if autor_nuevo {
        resultado.autores_creados += 1;
    }

    let (obra_id, obra_nueva) =
        obtener_o_crear_obra(tx, &obra_titulo, tipo_obra_desde_extension(&ext), autor_id)?;
    if obra_nueva {
        resultado.obras_creadas += 1;
    }

    let nombre_archivo = ruta
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let tamano = std::fs::metadata(ruta).map(|m| m.len() as i64).ok();
    let hash = calcular_hash_archivo(ruta).ok();

    tx.execute(
        "INSERT INTO archivos (
            obra_id, titulo_capitulo, numero_volumen, numero_capitulo,
            ruta_local, formato, tamano_bytes, hash_sha256, estado_lectura
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'NO_LEIDO')",
        params![
            obra_id,
            nombre_archivo,
            extraer_volumen(&nombre_archivo),
            extraer_capitulo(&nombre_archivo),
            ruta_str,
            formato_desde_extension(&ext),
            tamano,
            hash,
        ],
    )?;
    resultado.archivos_nuevos += 1;
    Ok(())
}

/// Escanea recursivamente una carpeta elegida por el usuario ("+ Añadir
/// archivos/carpetas" -> carpeta) e indexa todo lo soportado, infiriendo
/// Autor/Obra de la jerarquía de carpetas. También registra la carpeta
/// en `carpetas_vigiladas` para que un futuro watcher pueda vigilarla.
pub fn escanear_carpeta(conn: &mut Connection, carpeta: &Path) -> anyhow::Result<ResultadoEscaneo> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let mut resultado = ResultadoEscaneo::default();

    for entry in WalkDir::new(carpeta).into_iter().filter_map(|e| e.ok()) {
        if entry.file_type().is_file() {
            procesar_archivo(&tx, entry.path(), carpeta, false, &mut resultado)?;
        }
    }

    tx.execute(
        "INSERT INTO carpetas_vigiladas (ruta_absoluta) VALUES (?1)
         ON CONFLICT(ruta_absoluta) DO NOTHING",
        params![carpeta.to_string_lossy().to_string()],
    )?;

    tx.commit()?;
    Ok(resultado)
}

/// Indexa una selección puntual de archivos sueltos (sin pasar por una
/// carpeta vigilada). Usa el abuelo de cada archivo como raíz relativa
/// para poder derivar Autor/Obra igual que en `escanear_carpeta`.
pub fn anadir_archivos_sueltos(
    conn: &mut Connection,
    rutas: &[PathBuf],
) -> anyhow::Result<ResultadoEscaneo> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let mut resultado = ResultadoEscaneo::default();

    for ruta in rutas {
        let raiz = ruta
            .parent()
            .and_then(|p| p.parent())
            .unwrap_or_else(|| ruta.parent().unwrap_or(ruta));
        procesar_archivo(&tx, ruta, raiz, true, &mut resultado)?;
    }

    tx.commit()?;
    Ok(resultado)
}

/// Indexa archivos nuevos detectados por el watcher de carpeta DENTRO de
/// una carpeta ya vigilada (`raiz` = la carpeta registrada en
/// `carpetas_vigiladas`, no el padre inmediato del archivo). A
/// diferencia de `anadir_archivos_sueltos`, aquí sí interesa agrupar por
/// la jerarquía `Autor/Obra/archivo` real: un capítulo nuevo copiado
/// dentro de una carpeta de obra ya existente debe caer en esa misma
/// obra, no crear una obra nueva por archivo.
pub fn anadir_archivos_en_carpeta(
    conn: &mut Connection,
    raiz: &Path,
    rutas: &[PathBuf],
) -> anyhow::Result<ResultadoEscaneo> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let mut resultado = ResultadoEscaneo::default();

    for ruta in rutas {
        procesar_archivo(&tx, ruta, raiz, false, &mut resultado)?;
    }

    tx.commit()?;
    Ok(resultado)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extrae_volumen_y_capitulo() {
        assert_eq!(extraer_volumen("Vol 01 - Prologo"), Some(1.0));
        assert_eq!(extraer_capitulo("Capitulo 12.epub"), Some(12.0));
        assert_eq!(extraer_capitulo("Ch.5"), Some(5.0));
    }

    #[test]
    fn deriva_autor_obra_con_dos_niveles() {
        let raiz = Path::new("/biblioteca");
        let ruta = Path::new("/biblioteca/Yumu Mishima/Otome Game/Vol 01.epub");
        assert_eq!(
            derivar_autor_obra(ruta, raiz, false),
            ("Yumu Mishima".to_string(), "Otome Game".to_string())
        );
    }

    #[test]
    fn deriva_autor_obra_con_un_nivel_en_escaneo_de_carpeta() {
        let raiz = Path::new("/biblioteca");
        let ruta = Path::new("/biblioteca/Paper IA/paper.pdf");
        assert_eq!(
            derivar_autor_obra(ruta, raiz, false),
            ("Autor Desconocido".to_string(), "Paper IA".to_string())
        );
    }

    #[test]
    fn archivos_sueltos_en_la_misma_carpeta_no_se_agrupan_en_una_sola_obra() {
        let raiz = Path::new("/home/usuario");
        let a = Path::new("/home/usuario/Descargas/Mi Villano Quiere Vivir - Vol 1.pdf");
        let b = Path::new("/home/usuario/Descargas/Otro Libro Cualquiera.pdf");
        assert_eq!(
            derivar_autor_obra(a, raiz, true),
            (
                "Autor Desconocido".to_string(),
                "Mi Villano Quiere Vivir - Vol 1".to_string()
            )
        );
        assert_eq!(
            derivar_autor_obra(b, raiz, true),
            (
                "Autor Desconocido".to_string(),
                "Otro Libro Cualquiera".to_string()
            )
        );
    }

    #[test]
    fn limpia_titulo_para_busqueda_de_metadatos() {
        assert_eq!(
            limpiar_titulo_busqueda("OreAku-Volumen11-Completo[HT]"),
            "OreAku"
        );
        assert_eq!(
            limpiar_titulo_busqueda(
                "Ore wa Seikan Kokka no Akutoku Ryoushu - V03 [HitoribocchiTL]"
            ),
            "Ore wa Seikan Kokka no Akutoku Ryoushu"
        );
    }
}

#[cfg(test)]
mod tests_concurrencia {
    use super::*;

    #[test]
    fn dos_importaciones_simultaneas_del_mismo_archivo_no_duplican() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = crate::db::init_pool(&tmp.path().join("t.db")).unwrap();
        let dir = tmp.path().join("Autor/Obra");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("cap1.pdf");
        std::fs::write(&f, b"contenido").unwrap();

        let hilos: Vec<_> = (0..4)
            .map(|_| {
                let pool = pool.clone();
                let f = f.clone();
                std::thread::spawn(move || {
                    let mut c = pool.get().unwrap();
                    anadir_archivos_sueltos(&mut c, &[f]).is_ok()
                })
            })
            .collect();
        for h in hilos {
            assert!(
                h.join().unwrap(),
                "ninguna importación debe fallar por bloqueo"
            );
        }
        let c = pool.get().unwrap();
        let n: i64 = c
            .query_row("SELECT count(*) FROM archivos", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
    }
}
