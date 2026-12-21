//! Utilidades del watcher sin dependencia de Tauri (para poder probarlas):
//! espera de estabilidad de archivos y detección de renombrados por hash.

use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Espera a que el tamaño del archivo deje de cambiar (copia/descarga
/// terminada). Devuelve `false` si no es un archivo regular o si sigue
/// cambiando tras `max_intentos` comprobaciones. Evita calcular el hash
/// de un archivo a medio escribir (que luego quedaría registrado mal).
pub fn esperar_archivo_estable(ruta: &Path, intervalo: Duration, max_intentos: u32) -> bool {
    let mut anterior: Option<u64> = None;
    for _ in 0..max_intentos {
        let Ok(meta) = std::fs::metadata(ruta) else {
            return false;
        };
        if !meta.is_file() {
            return false;
        }
        let tam = meta.len();
        if anterior == Some(tam) && tam > 0 {
            return true;
        }
        anterior = Some(tam);
        std::thread::sleep(intervalo);
    }
    false
}

/// Para cada ruta eliminada que estaba registrada, busca entre los
/// archivos nuevos uno con el mismo hash SHA-256: es un renombrado/
/// movimiento, no un archivo distinto. Actualiza `ruta_local` (conserva
/// progreso, etiquetas y vínculos) y quita esa ruta de `nuevos`.
/// Devuelve los pares (ruta_vieja, ruta_nueva) reasignados.
pub fn reasignar_renombrados(
    conn: &Connection,
    eliminados: &[PathBuf],
    nuevos: &mut Vec<PathBuf>,
) -> Vec<(String, String)> {
    let mut reasignados = Vec::new();
    if eliminados.is_empty() || nuevos.is_empty() {
        return reasignados;
    }
    for viejo in eliminados {
        let viejo_s = viejo.to_string_lossy().to_string();
        let fila: Option<(i64, Option<String>)> = conn
            .query_row(
                "SELECT id, hash_sha256 FROM archivos WHERE ruta_local = ?1",
                params![viejo_s],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        let Some((id, Some(hash))) = fila else {
            continue;
        };

        let pos = nuevos.iter().position(|n| {
            crate::importer::renamer::calcular_hash_archivo(n)
                .map(|h| h.eq_ignore_ascii_case(&hash))
                .unwrap_or(false)
        });
        if let Some(i) = pos {
            let nuevo = nuevos.remove(i);
            let nuevo_s = nuevo.to_string_lossy().to_string();
            // Si ya hay otro registro con esa ruta no se toca nada.
            if conn
                .execute(
                    "UPDATE archivos SET ruta_local = ?1 WHERE id = ?2
                     AND NOT EXISTS (SELECT 1 FROM archivos WHERE ruta_local = ?1)",
                    params![nuevo_s, id],
                )
                .map(|n| n > 0)
                .unwrap_or(false)
            {
                reasignados.push((viejo_s, nuevo_s));
            } else {
                nuevos.push(nuevo);
            }
        }
    }
    reasignados
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archivo_estable_y_inexistente() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("a.pdf");
        std::fs::write(&f, b"datos").unwrap();
        assert!(esperar_archivo_estable(&f, Duration::from_millis(10), 5));
        assert!(!esperar_archivo_estable(
            &tmp.path().join("no.pdf"),
            Duration::from_millis(10),
            3
        ));
        assert!(!esperar_archivo_estable(
            tmp.path(),
            Duration::from_millis(10),
            3
        )); // directorio
    }

    #[test]
    fn renombrado_conserva_registro_y_progreso() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::ejecutar_migraciones(&mut conn).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let viejo = tmp.path().join("cap1.pdf");
        std::fs::write(&viejo, b"contenido").unwrap();
        let hash = crate::importer::renamer::calcular_hash_archivo(&viejo).unwrap();
        conn.execute(
            "INSERT INTO archivos (ruta_local, formato, hash_sha256, progreso_pagina) VALUES (?1,'PDF',?2,7)",
            params![viejo.to_string_lossy(), hash],
        ).unwrap();
        let nuevo = tmp.path().join("cap1-final.pdf");
        std::fs::rename(&viejo, &nuevo).unwrap();

        let mut nuevos = vec![nuevo.clone()];
        let r = reasignar_renombrados(&conn, &[viejo], &mut nuevos);
        assert_eq!(r.len(), 1);
        assert!(nuevos.is_empty());
        let (ruta, prog): (String, i64) = conn
            .query_row(
                "SELECT ruta_local, progreso_pagina FROM archivos",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(ruta, nuevo.to_string_lossy());
        assert_eq!(prog, 7);
    }
}
