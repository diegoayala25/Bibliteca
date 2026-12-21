use rusqlite::Connection;
use serde_json::{json, Value};
use std::fs::File;
use std::io::Write;
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

/// Empaqueta la biblioteca completa (o una selección de `archivo_id`s) en
/// un .zip que incluye cada archivo físico más un `metadata.json` con
/// autores, obras y estado de lectura, para poder reimportarlo íntegro
/// en otra instancia del programa (ver zip_importer.rs).
pub fn exportar_a_zip(
    conn: &Connection,
    ids_seleccionados: Option<&[i64]>,
    zip_destino: &Path,
) -> anyhow::Result<()> {
    let filtro = ids_seleccionados
        .map(|ids| {
            let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
            format!("WHERE arc.id IN ({placeholders})")
        })
        .unwrap_or_default();

    let sql = format!(
        "SELECT arc.id, arc.obra_id, arc.titulo_capitulo, arc.numero_volumen,
                arc.numero_capitulo, arc.ruta_local, arc.formato, arc.hash_sha256,
                arc.fecha_publicacion, arc.estado_lectura, arc.progreso_pagina,
                arc.total_paginas, o.titulo, o.tipo, o.estado, o.sinopsis
         FROM archivos arc
         LEFT JOIN obras o ON o.id = arc.obra_id
         {filtro}"
    );

    let mut stmt = conn.prepare(&sql)?;
    let padre = zip_destino.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(padre)?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_zip = padre.join(format!(
        ".{}.{}.{nanos}.exportando.tmp",
        zip_destino
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "export.zip".into()),
        std::process::id()
    ));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp_zip)?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    let mut archivos_json: Vec<Value> = Vec::new();
    let mut obras_json: std::collections::HashMap<i64, Value> = std::collections::HashMap::new();

    let params: Vec<&dyn rusqlite::ToSql> = ids_seleccionados
        .map(|ids| ids.iter().map(|i| i as &dyn rusqlite::ToSql).collect())
        .unwrap_or_default();

    let mut rows = stmt.query(params.as_slice())?;
    while let Some(row) = rows.next()? {
        let archivo_id: i64 = row.get(0)?;
        let obra_id: Option<i64> = row.get(1)?;
        let ruta_local: String = row.get(5)?;

        let ruta_origen = Path::new(&ruta_local);
        // Si la ruta guardada no tiene componente de nombre de archivo
        // (caso raro: cadena vacía, o termina en "/"), no hay razón para
        // tirar abajo toda la exportación — se usa un nombre de reemplazo
        // y se sigue con el resto de la biblioteca.
        let nombre_archivo = ruta_origen
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("archivo_{archivo_id}"));
        let ruta_zip_interna = format!("archivos/{archivo_id}_{nombre_archivo}");

        // Un archivo que ya no existe en disco no se incluye NI se lista
        // en el manifiesto: antes se listaba igual y la importación creaba
        // un registro apuntando a un archivo inexistente.
        if !ruta_origen.is_file() {
            continue;
        }
        zip.start_file(&ruta_zip_interna, options)?;
        // Copia en streaming (antes read_to_end cargaba el archivo entero en RAM).
        let mut f = File::open(ruta_origen)?;
        std::io::copy(&mut f, &mut zip)?;

        archivos_json.push(json!({
            "archivo_id": archivo_id,
            "obra_id": obra_id,
            "ruta_zip": ruta_zip_interna,
            "titulo_capitulo": row.get::<_, Option<String>>(2)?,
            "numero_volumen": row.get::<_, Option<f64>>(3)?,
            "numero_capitulo": row.get::<_, Option<f64>>(4)?,
            "formato": row.get::<_, String>(6)?,
            "hash_sha256": row.get::<_, Option<String>>(7)?,
            "fecha_publicacion": row.get::<_, Option<String>>(8)?,
            "estado_lectura": row.get::<_, String>(9)?,
            "progreso_pagina": row.get::<_, i64>(10)?,
            "total_paginas": row.get::<_, i64>(11)?,
        }));

        if let Some(oid) = obra_id {
            if let std::collections::hash_map::Entry::Vacant(e) = obras_json.entry(oid) {
                // Sin esto, la obra importada queda sin ningún autor
                // vinculado — y el árbol filtra justamente los autores sin
                // obras, así que la obra importada nunca aparecía en la UI.
                let autores: Vec<String> = conn
                    .prepare(
                        "SELECT au.nombre FROM autores au
                         JOIN obras_autores oa ON oa.autor_id = au.id
                         WHERE oa.obra_id = ?1 AND oa.rol = 'AUTOR'",
                    )?
                    .query_map([oid], |r| r.get::<_, String>(0))?
                    .filter_map(|r| r.ok())
                    .collect();
                let etiquetas: Vec<String> = conn
                    .prepare(
                        "SELECT e.nombre FROM etiquetas e
                         JOIN obras_etiquetas oe ON oe.etiqueta_id = e.id
                         WHERE oe.obra_id = ?1",
                    )?
                    .query_map([oid], |r| r.get::<_, String>(0))?
                    .filter_map(|r| r.ok())
                    .collect();

                e.insert(json!({
                    "titulo": row.get::<_, Option<String>>(12)?,
                    "tipo": row.get::<_, Option<String>>(13)?,
                    "estado": row.get::<_, Option<String>>(14)?,
                    "sinopsis": row.get::<_, Option<String>>(15)?,
                    "autores": autores,
                    "etiquetas": etiquetas,
                }));
            }
        }
    }

    let manifest = json!({
        "version": 1,
        "generado_en": chrono::Utc::now().to_rfc3339(),
        "obras": obras_json,
        "archivos": archivos_json,
    });

    let resultado = (|| -> anyhow::Result<()> {
        zip.start_file("metadata.json", options)?;
        zip.write_all(serde_json::to_string_pretty(&manifest)?.as_bytes())?;
        let archivo = zip.finish()?;
        archivo.sync_all()?;
        Ok(())
    })();
    if let Err(e) = resultado {
        let _ = std::fs::remove_file(&tmp_zip);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp_zip, zip_destino) {
        let _ = std::fs::remove_file(&tmp_zip);
        return Err(e.into());
    }

    Ok(())
}
