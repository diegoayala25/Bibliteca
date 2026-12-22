//! Operaciones de integridad y papelera que combinan BD + disco.

use super::{EstadoArchivo, StoragePort};
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};

pub const MIGRACION_PAPELERA_SQL: &str = "CREATE TABLE IF NOT EXISTS papelera (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ruta_original TEXT NOT NULL,
    ruta_papelera TEXT NOT NULL,
    hash_sha256 TEXT,
    titulo TEXT,
    eliminado_en DATETIME DEFAULT CURRENT_TIMESTAMP
);";

#[derive(Debug, serde::Serialize)]
pub struct ArchivoProblema {
    pub archivo_id: i64,
    pub ruta: String,
    pub titulo: Option<String>,
    pub estado: EstadoArchivo,
}

#[derive(Debug, Default, serde::Serialize)]
pub struct InformeIntegridad {
    pub total: i64,
    pub correctos: i64,
    pub problemas: Vec<ArchivoProblema>,
}

/// Recorre `archivos` y comprueba cada uno. `profundo` recalcula el SHA-256
/// (lento en bibliotecas grandes); si no, solo existencia y tamaño.
pub fn verificar_biblioteca(
    conn: &Connection,
    storage: &dyn StoragePort,
    profundo: bool,
) -> rusqlite::Result<InformeIntegridad> {
    let mut stmt = conn.prepare(
        "SELECT id, ruta_local, tamano_bytes, hash_sha256, titulo_capitulo FROM archivos",
    )?;
    let filas = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<i64>>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<String>>(4)?,
        ))
    })?;
    let mut inf = InformeIntegridad::default();
    for fila in filas {
        let (id, ruta, tam, hash, titulo) = fila?;
        inf.total += 1;
        let estado = storage.verificar(
            Path::new(&ruta),
            tam,
            if profundo { hash.as_deref() } else { None },
        );
        if estado == EstadoArchivo::Ok {
            inf.correctos += 1;
        } else {
            inf.problemas.push(ArchivoProblema {
                archivo_id: id,
                ruta,
                titulo,
                estado,
            });
        }
    }
    Ok(inf)
}

/// Reencuentra archivos faltantes buscándolos por contenido (mismo tamaño y
/// SHA-256) dentro de `carpetas`. Solo hashea candidatos del mismo tamaño que
/// algún faltante, así que es barato. Devuelve (id, ruta_vieja, ruta_nueva).
pub fn relocalizar_faltantes(
    conn: &Connection,
    storage: &dyn StoragePort,
    carpetas: &[PathBuf],
) -> rusqlite::Result<Vec<(i64, String, String)>> {
    let faltantes: Vec<(i64, String, i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT id, ruta_local, tamano_bytes, hash_sha256 FROM archivos
             WHERE tamano_bytes IS NOT NULL AND hash_sha256 IS NOT NULL",
        )?;
        let v: Vec<_> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?;
        v.into_iter()
            .filter(|(_, ruta, ..)| std::fs::symlink_metadata(ruta).is_err())
            .collect()
    };
    let mut resultado = Vec::new();
    if faltantes.is_empty() {
        return Ok(resultado);
    }
    let mut pendientes = faltantes;
    for carpeta in carpetas {
        for e in walkdir::WalkDir::new(carpeta).into_iter().flatten() {
            if pendientes.is_empty() {
                return Ok(resultado);
            }
            if !e.file_type().is_file() {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            let candidatos: Vec<usize> = pendientes
                .iter()
                .enumerate()
                .filter(|(_, (_, _, t, _))| *t as u64 == meta.len())
                .map(|(i, _)| i)
                .collect();
            if candidatos.is_empty() {
                continue;
            }
            let Ok(h) = storage.hash(e.path()) else {
                continue;
            };
            if let Some(&i) = candidatos
                .iter()
                .find(|&&i| pendientes[i].3.eq_ignore_ascii_case(&h))
            {
                let nueva = e.path().to_string_lossy().to_string();
                let (id, vieja, ..) = pendientes[i].clone();
                // Solo si esa ruta no pertenece ya a otro registro.
                let n = conn.execute(
                    "UPDATE archivos SET ruta_local = ?1 WHERE id = ?2
                     AND NOT EXISTS (SELECT 1 FROM archivos WHERE ruta_local = ?1)",
                    params![nueva, id],
                )?;
                if n > 0 {
                    resultado.push((id, vieja, nueva));
                    pendientes.remove(i);
                }
            }
        }
    }
    Ok(resultado)
}

#[derive(Debug, serde::Serialize)]
pub struct EntradaPapelera {
    pub id: i64,
    pub ruta_original: String,
    pub titulo: Option<String>,
    pub eliminado_en: String,
}

/// Mueve un archivo físico a la papelera y lo anota. Se llama DESPUÉS de
/// quitar el registro de la BD: si falla, el archivo queda en su sitio sin
/// indexar (seguro). Si el archivo ya no existe no hace nada.
pub fn enviar_a_papelera(
    conn: &Connection,
    storage: &dyn StoragePort,
    papelera: &Path,
    ruta: &str,
    hash: Option<&str>,
    titulo: Option<&str>,
) -> Result<(), String> {
    let origen = Path::new(ruta);
    if !origen.is_file() {
        return Ok(());
    }
    static CONTADOR_PAPELERA: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = CONTADOR_PAPELERA.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let etiqueta = format!(
        "{}-{}-{}",
        chrono::Utc::now().format("%Y%m%d%H%M%S%6f"),
        std::process::id(),
        seq
    );
    let destino = storage
        .a_papelera(origen, papelera, &etiqueta)
        .map_err(|e| e.to_string())?;
    if let Err(e) = conn.execute(
        "INSERT INTO papelera (ruta_original, ruta_papelera, hash_sha256, titulo) VALUES (?1,?2,?3,?4)",
        params![ruta, destino.to_string_lossy(), hash, titulo],
    ) {
        // Compensación: si falla el registro en papelera, devolver el archivo.
        let _ = storage.mover(&destino, origen);
        return Err(e.to_string());
    }
    Ok(())
}

pub fn listar_papelera(conn: &Connection) -> rusqlite::Result<Vec<EntradaPapelera>> {
    let mut stmt = conn
        .prepare("SELECT id, ruta_original, titulo, eliminado_en FROM papelera ORDER BY id DESC")?;
    let v = stmt
        .query_map([], |r| {
            Ok(EntradaPapelera {
                id: r.get(0)?,
                ruta_original: r.get(1)?,
                titulo: r.get(2)?,
                eliminado_en: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            })
        })?
        .collect();
    v
}

/// Devuelve el archivo a su ruta original (si está libre) y borra la
/// entrada. El llamador debe reindexarlo. Devuelve la ruta restaurada.
pub fn restaurar(conn: &Connection, storage: &dyn StoragePort, id: i64) -> Result<String, String> {
    let (original, en_papelera): (String, String) = conn
        .query_row(
            "SELECT ruta_original, ruta_papelera FROM papelera WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| "Esa entrada de la papelera no existe.".to_string())?;
    storage
        .mover(Path::new(&en_papelera), Path::new(&original))
        .map_err(|e| format!("No se pudo restaurar en \"{original}\": {e}"))?;
    conn.execute("DELETE FROM papelera WHERE id = ?1", [id])
        .map_err(|e| e.to_string())?;
    Ok(original)
}

/// Borra definitivamente una entrada (o todas si `id` es None). Irreversible.
pub fn vaciar(conn: &Connection, id: Option<i64>) -> Result<usize, String> {
    let rutas: Vec<(i64, String)> = {
        let (sql, p): (&str, Vec<i64>) = match id {
            Some(i) => (
                "SELECT id, ruta_papelera FROM papelera WHERE id = ?1",
                vec![i],
            ),
            None => ("SELECT id, ruta_papelera FROM papelera", vec![]),
        };
        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
        let v = stmt
            .query_map(rusqlite::params_from_iter(p), |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        v
    };
    let mut n = 0;
    for (i, ruta) in rutas {
        if std::fs::remove_file(&ruta).is_ok() || !Path::new(&ruta).exists() {
            conn.execute("DELETE FROM papelera WHERE id = ?1", [i])
                .map_err(|e| e.to_string())?;
            n += 1;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::FsStorage;

    fn bd() -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        crate::db::ejecutar_migraciones(&mut c).unwrap();
        c
    }

    fn registrar(c: &Connection, ruta: &Path) -> i64 {
        let h = FsStorage.hash(ruta).unwrap();
        let t = std::fs::metadata(ruta).unwrap().len() as i64;
        c.execute(
            "INSERT INTO archivos (ruta_local, formato, tamano_bytes, hash_sha256) VALUES (?1,'PDF',?2,?3)",
            params![ruta.to_string_lossy(), t, h],
        )
        .unwrap();
        c.last_insert_rowid()
    }

    #[test]
    fn detecta_faltantes_y_modificados() {
        let tmp = tempfile::tempdir().unwrap();
        let c = bd();
        let (a, b, d) = (
            tmp.path().join("a.pdf"),
            tmp.path().join("b.pdf"),
            tmp.path().join("c.pdf"),
        );
        for f in [&a, &b, &d] {
            std::fs::write(f, b"contenido").unwrap();
            registrar(&c, f);
        }
        std::fs::remove_file(&b).unwrap();
        std::fs::write(&d, b"cambiado!!").unwrap();
        let inf = verificar_biblioteca(&c, &FsStorage, false).unwrap();
        assert_eq!((inf.total, inf.correctos, inf.problemas.len()), (3, 1, 2));
    }

    #[test]
    fn relocaliza_por_contenido() {
        let tmp = tempfile::tempdir().unwrap();
        let c = bd();
        let a = tmp.path().join("a.pdf");
        std::fs::write(&a, b"contenido unico").unwrap();
        let id = registrar(&c, &a);
        std::fs::create_dir_all(tmp.path().join("otra")).unwrap();
        let nueva = tmp.path().join("otra/renombrado.pdf");
        std::fs::rename(&a, &nueva).unwrap();
        // distractor del mismo tamaño pero distinto contenido
        std::fs::write(tmp.path().join("otra/distractor.pdf"), b"contenido XXXXX").unwrap();
        let r = relocalizar_faltantes(&c, &FsStorage, &[tmp.path().to_path_buf()]).unwrap();
        assert_eq!(r.len(), 1);
        let ruta: String = c
            .query_row("SELECT ruta_local FROM archivos WHERE id=?1", [id], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(ruta, nueva.to_string_lossy());
    }

    #[test]
    fn papelera_ciclo_completo() {
        let tmp = tempfile::tempdir().unwrap();
        let c = bd();
        let a = tmp.path().join("lib/a.pdf");
        std::fs::create_dir_all(a.parent().unwrap()).unwrap();
        std::fs::write(&a, b"importante").unwrap();
        let pap = tmp.path().join("papelera");
        enviar_a_papelera(&c, &FsStorage, &pap, &a.to_string_lossy(), None, Some("A")).unwrap();
        assert!(!a.exists());
        let l = listar_papelera(&c).unwrap();
        assert_eq!(l.len(), 1);
        restaurar(&c, &FsStorage, l[0].id).unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), b"importante");
        assert!(listar_papelera(&c).unwrap().is_empty());
        // vaciar es definitivo
        enviar_a_papelera(&c, &FsStorage, &pap, &a.to_string_lossy(), None, None).unwrap();
        assert_eq!(vaciar(&c, None).unwrap(), 1);
        assert!(std::fs::read_dir(&pap).unwrap().next().is_none());
    }
}
