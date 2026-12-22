use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

// Límites contra "zip bombs" y manifiestos hostiles.
const MAX_MANIFIESTO_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ENTRADAS: usize = 200_000;
const MAX_BYTES_POR_ARCHIVO: u64 = 8 * 1024 * 1024 * 1024;
const MAX_BYTES_TOTAL: u64 = 64 * 1024 * 1024 * 1024;
/// Relación máxima descomprimido/comprimido aceptada por entrada.
const MAX_RATIO_COMPRESION: u64 = 1000;

/// Borra los archivos extraídos si la importación termina sin confirmar
/// (error en cualquier punto, incluido un `?` temprano).
#[derive(Default)]
struct GuardaExtraidos {
    rutas: Vec<PathBuf>,
    confirmado: bool,
}
impl Drop for GuardaExtraidos {
    fn drop(&mut self) {
        if !self.confirmado {
            for f in &self.rutas {
                let _ = fs::remove_file(f);
            }
        }
    }
}

/// Extrae una entrada del zip a `destino` de forma acotada: escribe a un
/// temporal, calcula SHA-256 mientras copia, y solo renombra al destino
/// final si el hash coincide con el esperado (cuando el manifiesto lo trae).
fn extraer_verificada(
    zipf: &mut zip::ZipArchive<fs::File>,
    nombre: &str,
    destino: &Path,
    hash_esperado: Option<&str>,
    presupuesto: &mut u64,
) -> Result<String, String> {
    let entry = zipf
        .by_name(nombre)
        .map_err(|_| format!("La entrada \"{nombre}\" no existe en el zip"))?;
    let declarado = entry.size();
    let comprimido = entry.compressed_size().max(1);
    if declarado > MAX_BYTES_POR_ARCHIVO {
        return Err(format!("\"{nombre}\" supera el tamaño máximo permitido"));
    }
    if declarado / comprimido > MAX_RATIO_COMPRESION && declarado > 10 * 1024 * 1024 {
        return Err(format!(
            "\"{nombre}\" tiene una relación de compresión sospechosa"
        ));
    }
    if declarado > *presupuesto {
        return Err("Se superó el tamaño total máximo de la importación".into());
    }

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let nombre_base = destino
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "archivo".into());
    // Nombre temporal único por operación: evita colisiones en importaciones
    // concurrentes y conserva la extensión original en el prefijo.
    let tmp = destino.with_file_name(format!(
        ".{nombre_base}.{}.{nanos}.importando.tmp",
        std::process::id()
    ));
    let resultado = (|| -> Result<String, String> {
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        // `take` limita lo realmente leído aunque el tamaño declarado mienta.
        let mut limitado = entry.take(MAX_BYTES_POR_ARCHIVO + 1);
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        let mut total: u64 = 0;
        loop {
            let n = limitado.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > MAX_BYTES_POR_ARCHIVO || total > *presupuesto {
                return Err(format!(
                    "\"{nombre}\" excede los límites de tamaño al descomprimir"
                ));
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
        out.flush().map_err(|e| e.to_string())?;
        out.sync_all().map_err(|e| e.to_string())?;
        *presupuesto -= total;
        Ok(format!("{:x}", hasher.finalize()))
    })();

    match resultado {
        Ok(hash) => {
            if let Some(esp) = hash_esperado {
                if !esp.eq_ignore_ascii_case(&hash) {
                    let _ = fs::remove_file(&tmp);
                    return Err(format!(
                        "\"{nombre}\": el hash no coincide con el manifiesto"
                    ));
                }
            }
            fs::rename(&tmp, destino).map_err(|e| {
                let _ = fs::remove_file(&tmp);
                e.to_string()
            })?;
            Ok(hash)
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Devuelve una ruta libre: usa `symlink_metadata` (lstat) en vez de
/// `exists()` para no tratar un enlace simbólico colgante como libre.
fn ruta_libre(destino: &Path) -> Result<PathBuf, String> {
    if fs::symlink_metadata(destino).is_err() {
        return Ok(destino.to_path_buf());
    }
    let stem = destino
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = destino
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    for n in 2..10_000 {
        let c = destino.with_file_name(format!("{stem} ({n}){ext}"));
        if fs::symlink_metadata(&c).is_err() {
            return Ok(c);
        }
    }
    Err(format!(
        "No se encontró un nombre libre para \"{}\"",
        destino.display()
    ))
}

/// Comprueba que ningún componente existente entre `base` y `base.join(rel)`
/// sea un enlace simbólico (incluidos enlaces colgantes) ni escape de `base`.
fn verificar_sin_enlaces_en_ruta(base: &Path, relativa: &str) -> Result<(), String> {
    let mut actual = base.to_path_buf();
    for comp in Path::new(relativa).components() {
        actual.push(comp);
        match fs::symlink_metadata(&actual) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(format!(
                    "Destino rechazado por contener un enlace simbólico: \"{}\"",
                    actual.display()
                ));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => {
                return Err(format!(
                    "No se pudo inspeccionar \"{}\": {e}",
                    actual.display()
                ))
            }
        }
    }
    Ok(())
}

/// Previene ataques "Zip Slip" (path traversal vía rutas `../` o rutas
/// absolutas dentro del zip). A diferencia de la versión anterior, esto
/// se valida ANTES de tocar el sistema de archivos: una ruta relativa
/// compuesta solo por componentes "Normal" nunca puede escapar de la
/// carpeta destino al unirla, así que no hace falta crear directorios ni
/// canonicalizar rutas para poder decidir si es segura (la versión
/// anterior sí lo hacía, creando carpetas en cualquier parte del disco
/// antes de siquiera comprobar si la ruta era maliciosa).
fn es_ruta_segura(ruta_relativa: &str) -> bool {
    if ruta_relativa.is_empty()
        || ruta_relativa.contains('\0')
        || ruta_relativa.contains('\\')
        || ruta_relativa.contains(':')
    {
        return false;
    }
    let ruta = Path::new(ruta_relativa);
    ruta.components().all(|c| match c {
        std::path::Component::Normal(s) => {
            let texto = s.to_string_lossy();
            let base = texto
                .split('.')
                .next()
                .unwrap_or(&texto)
                .to_ascii_uppercase();
            !matches!(
                base.as_str(),
                "CON"
                    | "PRN"
                    | "AUX"
                    | "NUL"
                    | "COM1"
                    | "COM2"
                    | "COM3"
                    | "COM4"
                    | "COM5"
                    | "COM6"
                    | "COM7"
                    | "COM8"
                    | "COM9"
                    | "LPT1"
                    | "LPT2"
                    | "LPT3"
                    | "LPT4"
                    | "LPT5"
                    | "LPT6"
                    | "LPT7"
                    | "LPT8"
                    | "LPT9"
            )
        }
        _ => false,
    })
}

#[derive(Debug, Default, serde::Serialize)]
pub struct ResultadoImportacion {
    pub archivos_nuevos: i64,
    pub archivos_actualizados: i64,
    pub obras_mapeadas: i64,
    pub autores_mapeados: i64,
    /// Entradas omitidas (ruta insegura, falta en el zip, hash distinto…).
    pub errores: Vec<String>,
}

/// Importa un .zip generado por `zip_exporter`, resolviendo duplicados de
/// autores (por nombre) y obras (por título+tipo), y sincronizando el
/// progreso de lectura cuando el archivo ya existía localmente.
pub fn importar_desde_zip(
    conn: &mut Connection,
    zip_path: &Path,
    carpeta_destino: &Path,
) -> anyhow::Result<ResultadoImportacion> {
    let mut zipf = zip::ZipArchive::new(fs::File::open(zip_path)?)?;
    if zipf.len() > MAX_ENTRADAS {
        anyhow::bail!("El zip tiene demasiadas entradas ({}).", zipf.len());
    }

    let mut manifest_str = String::new();
    zipf.by_name("metadata.json")?
        .take(MAX_MANIFIESTO_BYTES + 1)
        .read_to_string(&mut manifest_str)?;
    if manifest_str.len() as u64 > MAX_MANIFIESTO_BYTES {
        anyhow::bail!("El manifiesto del zip es demasiado grande.");
    }
    let manifest: serde_json::Value = serde_json::from_str(&manifest_str)?;

    let tx = conn.transaction()?;
    let mut resultado = ResultadoImportacion::default();
    let mut presupuesto = MAX_BYTES_TOTAL;
    // Archivos extraídos en esta importación: se borran si la transacción falla.
    let mut extraidos = GuardaExtraidos::default();
    let mut mapa_obras: std::collections::HashMap<String, i64> = std::collections::HashMap::new();

    // 1) Obras (crea si no existe una con mismo título+tipo)
    if let Some(obras) = manifest.get("obras").and_then(|v| v.as_object()) {
        for (old_id, data) in obras {
            let titulo = data["titulo"].as_str().unwrap_or_default();
            let tipo = data["tipo"].as_str().unwrap_or("OTHER");

            let existente: Option<i64> = tx
                .query_row(
                    "SELECT id FROM obras WHERE titulo = ?1 AND tipo = ?2",
                    params![titulo, tipo],
                    |r| r.get(0),
                )
                .ok();

            let obra_id = match existente {
                Some(id) => id,
                None => {
                    tx.execute(
                        "INSERT INTO obras (titulo, tipo, estado, sinopsis) VALUES (?1, ?2, ?3, ?4)",
                        params![
                            titulo,
                            tipo,
                            data["estado"].as_str().unwrap_or("UNKNOWN"),
                            data["sinopsis"].as_str()
                        ],
                    )?;
                    tx.last_insert_rowid()
                }
            };

            // Sin esto, la obra importada quedaba sin ningún autor
            // vinculado — y el árbol filtra justamente los autores sin
            // obras, así que la obra importada nunca aparecía en la UI.
            if let Some(autores) = data["autores"].as_array() {
                for autor in autores.iter().filter_map(|a| a.as_str()) {
                    let autor_id: i64 = match tx.query_row(
                        "SELECT id FROM autores WHERE nombre = ?1 COLLATE NOCASE",
                        params![autor],
                        |r| r.get(0),
                    ) {
                        Ok(id) => id,
                        Err(_) => {
                            tx.execute("INSERT INTO autores (nombre) VALUES (?1)", params![autor])?;
                            tx.last_insert_rowid()
                        }
                    };
                    tx.execute(
                        "INSERT OR IGNORE INTO obras_autores (obra_id, autor_id, rol) VALUES (?1, ?2, 'AUTOR')",
                        params![obra_id, autor_id],
                    )?;
                    resultado.autores_mapeados += 1;
                }
            }

            if let Some(etiquetas) = data["etiquetas"].as_array() {
                for etiqueta in etiquetas.iter().filter_map(|e| e.as_str()) {
                    let etiqueta_id: i64 = match tx.query_row(
                        "SELECT id FROM etiquetas WHERE nombre = ?1 COLLATE NOCASE",
                        params![etiqueta],
                        |r| r.get(0),
                    ) {
                        Ok(id) => id,
                        Err(_) => {
                            tx.execute(
                                "INSERT INTO etiquetas (nombre) VALUES (?1)",
                                params![etiqueta],
                            )?;
                            tx.last_insert_rowid()
                        }
                    };
                    tx.execute(
                        "INSERT OR IGNORE INTO obras_etiquetas (obra_id, etiqueta_id) VALUES (?1, ?2)",
                        params![obra_id, etiqueta_id],
                    )?;
                }
            }

            mapa_obras.insert(old_id.clone(), obra_id);
            resultado.obras_mapeadas += 1;
        }
    }

    // 2) Archivos: extraer del zip (con protección zip-slip) e insertar/actualizar
    if let Some(archivos) = manifest.get("archivos").and_then(|v| v.as_array()) {
        for arc in archivos {
            let ruta_zip_interna = match arc["ruta_zip"].as_str() {
                Some(r) => r,
                None => continue,
            };

            if !es_ruta_segura(ruta_zip_interna) {
                resultado
                    .errores
                    .push(format!("Ruta insegura omitida: {ruta_zip_interna}"));
                continue;
            }
            let hash_manifiesto: Option<String> = arc["hash_sha256"].as_str().map(String::from);

            if let Err(e) = verificar_sin_enlaces_en_ruta(carpeta_destino, ruta_zip_interna) {
                resultado.errores.push(e);
                continue;
            }
            let mut destino = carpeta_destino.join(ruta_zip_interna);
            if let Some(padre) = destino.parent() {
                fs::create_dir_all(padre)?;
                if let Err(e) = crate::importer::renamer::destino_dentro_de_base(
                    carpeta_destino,
                    Path::new(ruta_zip_interna),
                ) {
                    resultado.errores.push(e);
                    continue;
                }
            }
            // Si ya existe un archivo ahí (o enlace colgante), solo se reutiliza
            // si es un archivo regular y su contenido coincide con el hash declarado;
            // si no, se busca un nombre libre.
            let mut ya_presente = false;
            if let Ok(meta) = fs::symlink_metadata(&destino) {
                let coincide = if meta.is_file() {
                    match (
                        &hash_manifiesto,
                        crate::importer::renamer::calcular_hash_archivo(&destino),
                    ) {
                        (Some(h), Ok(real)) => h.eq_ignore_ascii_case(&real),
                        _ => false,
                    }
                } else {
                    false
                };
                if coincide {
                    ya_presente = true;
                } else {
                    match ruta_libre(&destino) {
                        Ok(libre) => destino = libre,
                        Err(e) => {
                            resultado.errores.push(e);
                            continue;
                        }
                    }
                }
            }
            let mut hash_real: Option<String> = None;
            if !ya_presente {
                match extraer_verificada(
                    &mut zipf,
                    ruta_zip_interna,
                    &destino,
                    hash_manifiesto.as_deref(),
                    &mut presupuesto,
                ) {
                    Ok(h) => {
                        extraidos.rutas.push(destino.clone());
                        hash_real = Some(h);
                    }
                    Err(e) => {
                        // Sin archivo físico NO se crea registro en SQLite.
                        resultado.errores.push(e);
                        continue;
                    }
                }
            }

            let hash: Option<String> = hash_real.or(hash_manifiesto);
            let ruta_str = destino.to_string_lossy().to_string();

            // Reconciliación explícita: resolvemos por hash y por ruta por
            // separado para no elegir arbitrariamente si apuntan a registros distintos.
            let por_hash: Option<i64> = match &hash {
                Some(h) => tx
                    .query_row(
                        "SELECT id FROM archivos WHERE hash_sha256 = ?1 LIMIT 1",
                        params![h],
                        |r| r.get(0),
                    )
                    .ok(),
                None => None,
            };
            let por_ruta: Option<i64> = tx
                .query_row(
                    "SELECT id FROM archivos WHERE ruta_local = ?1 LIMIT 1",
                    params![ruta_str],
                    |r| r.get(0),
                )
                .ok();
            let existente: Option<i64> = match (por_hash, por_ruta) {
                (Some(id_h), Some(id_r)) if id_h != id_r => {
                    resultado.errores.push(format!(
                        "Conflicto de reconciliación en \"{ruta_zip_interna}\": el hash coincide con el archivo #{id_h} pero la ruta pertenece al archivo #{id_r}."
                    ));
                    continue;
                }
                (Some(id_h), _) => Some(id_h),
                (None, Some(id_r)) => Some(id_r),
                (None, None) => None,
            };

            if let Some(id) = existente {
                tx.execute(
                    "UPDATE archivos SET
                        progreso_pagina = MAX(progreso_pagina, ?1),
                        estado_lectura = CASE WHEN ?2 = 'TERMINADO' THEN 'TERMINADO' ELSE estado_lectura END
                     WHERE id = ?3",
                    params![
                        arc["progreso_pagina"].as_i64().unwrap_or(0),
                        arc["estado_lectura"].as_str().unwrap_or(""),
                        id
                    ],
                )?;
                resultado.archivos_actualizados += 1;
            } else {
                let obra_id = arc["obra_id"]
                    .as_i64()
                    .map(|i| i.to_string())
                    .and_then(|k| mapa_obras.get(&k).copied());

                tx.execute(
                    "INSERT INTO archivos (
                        obra_id, titulo_capitulo, numero_volumen, numero_capitulo,
                        ruta_local, formato, hash_sha256, fecha_publicacion,
                        estado_lectura, progreso_pagina, total_paginas
                    ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                    params![
                        obra_id,
                        arc["titulo_capitulo"].as_str(),
                        arc["numero_volumen"].as_f64(),
                        arc["numero_capitulo"].as_f64(),
                        ruta_str,
                        arc["formato"].as_str().unwrap_or("OTHER"),
                        hash,
                        arc["fecha_publicacion"].as_str(),
                        arc["estado_lectura"].as_str().unwrap_or("NO_LEIDO"),
                        arc["progreso_pagina"].as_i64().unwrap_or(0),
                        arc["total_paginas"].as_i64().unwrap_or(0),
                    ],
                )?;
                resultado.archivos_nuevos += 1;
            }
        }
    }

    tx.commit()?;
    extraidos.confirmado = true;
    Ok(resultado)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn conn_con_esquema() -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        crate::db::ejecutar_migraciones(&mut c).unwrap();
        c
    }

    fn hacer_zip(dir: &Path, entradas: &[(&str, &[u8])], manifiesto: &str) -> std::path::PathBuf {
        let ruta = dir.join("t.zip");
        let mut z = zip::ZipWriter::new(fs::File::create(&ruta).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for (n, d) in entradas {
            z.start_file(*n, o).unwrap();
            z.write_all(d).unwrap();
        }
        z.start_file("metadata.json", o).unwrap();
        z.write_all(manifiesto.as_bytes()).unwrap();
        z.finish().unwrap();
        ruta
    }

    fn sha(d: &[u8]) -> String {
        format!("{:x}", Sha256::digest(d))
    }

    #[test]
    fn importa_archivo_valido_y_verifica_hash() {
        let tmp = tempfile::tempdir().unwrap();
        let datos = b"hola mundo";
        let m = format!(
            r#"{{"obras":{{}},"archivos":[{{"ruta_zip":"archivos/1_a.pdf","hash_sha256":"{}","formato":"PDF"}}]}}"#,
            sha(datos)
        );
        let z = hacer_zip(tmp.path(), &[("archivos/1_a.pdf", datos)], &m);
        let mut c = conn_con_esquema();
        let r = importar_desde_zip(&mut c, &z, &tmp.path().join("dest")).unwrap();
        assert_eq!(r.archivos_nuevos, 1);
        assert!(r.errores.is_empty());
    }

    #[test]
    fn rechaza_hash_distinto_y_no_crea_registro() {
        let tmp = tempfile::tempdir().unwrap();
        let m = r#"{"obras":{},"archivos":[{"ruta_zip":"archivos/1_a.pdf","hash_sha256":"00","formato":"PDF"}]}"#;
        let z = hacer_zip(tmp.path(), &[("archivos/1_a.pdf", b"x")], m);
        let mut c = conn_con_esquema();
        let r = importar_desde_zip(&mut c, &z, &tmp.path().join("dest")).unwrap();
        assert_eq!(r.archivos_nuevos, 0);
        assert_eq!(r.errores.len(), 1);
        let n: i64 = c
            .query_row("SELECT count(*) FROM archivos", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
        assert!(!tmp.path().join("dest/archivos/1_a.pdf").exists());
    }

    #[test]
    fn entrada_inexistente_no_crea_registro_fantasma() {
        let tmp = tempfile::tempdir().unwrap();
        let m = r#"{"obras":{},"archivos":[{"ruta_zip":"archivos/falta.pdf","formato":"PDF"}]}"#;
        let z = hacer_zip(tmp.path(), &[], m);
        let mut c = conn_con_esquema();
        let r = importar_desde_zip(&mut c, &z, &tmp.path().join("dest")).unwrap();
        assert_eq!(r.archivos_nuevos, 0);
        assert_eq!(r.errores.len(), 1);
    }

    #[test]
    fn omite_rutas_inseguras() {
        let tmp = tempfile::tempdir().unwrap();
        let m = r#"{"obras":{},"archivos":[{"ruta_zip":"../../evil.pdf","formato":"PDF"},{"ruta_zip":"/etc/x","formato":"PDF"}]}"#;
        let z = hacer_zip(tmp.path(), &[], m);
        let mut c = conn_con_esquema();
        let r = importar_desde_zip(&mut c, &z, &tmp.path().join("dest")).unwrap();
        assert_eq!(r.archivos_nuevos, 0);
        assert_eq!(r.errores.len(), 2);
    }

    #[test]
    fn destino_existente_con_otro_contenido_no_se_reutiliza() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("dest");
        fs::create_dir_all(dest.join("archivos")).unwrap();
        fs::write(dest.join("archivos/1_a.pdf"), b"OTRO CONTENIDO").unwrap();
        let datos = b"el verdadero";
        let m = format!(
            r#"{{"obras":{{}},"archivos":[{{"ruta_zip":"archivos/1_a.pdf","hash_sha256":"{}","formato":"PDF"}}]}}"#,
            sha(datos)
        );
        let z = hacer_zip(tmp.path(), &[("archivos/1_a.pdf", datos)], &m);
        let mut c = conn_con_esquema();
        let r = importar_desde_zip(&mut c, &z, &dest).unwrap();
        assert_eq!(r.archivos_nuevos, 1);
        assert_eq!(
            fs::read(dest.join("archivos/1_a.pdf")).unwrap(),
            b"OTRO CONTENIDO"
        );
        assert_eq!(fs::read(dest.join("archivos/1_a (2).pdf")).unwrap(), datos);
    }

    #[cfg(unix)]
    #[test]
    fn rechaza_escape_por_enlace_simbolico_en_destino() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("dest");
        let fuera = tmp.path().join("fuera");
        fs::create_dir_all(&dest).unwrap();
        fs::create_dir_all(&fuera).unwrap();
        std::os::unix::fs::symlink(&fuera, dest.join("archivos")).unwrap();

        let datos = b"no debe escapar";
        let m = format!(
            r#"{{"obras":{{}},"archivos":[{{"ruta_zip":"archivos/1_a.pdf","hash_sha256":"{}","formato":"PDF"}}]}}"#,
            sha(datos)
        );
        let z = hacer_zip(tmp.path(), &[("archivos/1_a.pdf", datos)], &m);
        let mut c = conn_con_esquema();
        let r = importar_desde_zip(&mut c, &z, &dest).unwrap();
        assert_eq!(r.archivos_nuevos, 0);
        assert_eq!(r.errores.len(), 1);
        assert!(!fuera.join("1_a.pdf").exists());
    }

    #[test]
    fn rechaza_rutas_estilo_windows_y_nombres_reservados() {
        assert!(!es_ruta_segura(r"archivos\..\evil.pdf"));
        assert!(!es_ruta_segura("C:/evil.pdf"));
        assert!(!es_ruta_segura("archivos/CON.pdf"));
        assert!(!es_ruta_segura("archivos/nul"));
        assert!(es_ruta_segura("archivos/1_libro.pdf"));
    }
}
