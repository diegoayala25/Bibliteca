//! Diario persistente de movimientos de archivos (recuperación ante cierre
//! forzado o corte eléctrico durante una reorganización).
//!
//! Los movimientos físicos no participan en la transacción SQLite. Si el
//! proceso muere con la mitad movida, la BD conserva rutas viejas y el disco
//! tiene archivos en rutas nuevas. Antes de mover se anotan los pares
//! (origen, destino) en `diario_movimientos` (fuera de la transacción); al
//! terminar se borra el lote; al arrancar, `recuperar_pendientes` cierra los
//! lotes abandonados reconciliando BD y disco.

use rusqlite::{params, Connection};
use std::path::Path;

pub const MIGRACION_SQL: &str = "CREATE TABLE IF NOT EXISTS diario_movimientos (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    lote TEXT NOT NULL,
    origen TEXT NOT NULL,
    destino TEXT NOT NULL,
    creado_en DATETIME DEFAULT CURRENT_TIMESTAMP
);
CREATE INDEX IF NOT EXISTS idx_diario_lote ON diario_movimientos(lote);";

pub fn registrar_lote(
    conn: &Connection,
    lote: &str,
    pares: &[(String, String)],
) -> rusqlite::Result<()> {
    let mut stmt =
        conn.prepare("INSERT INTO diario_movimientos (lote, origen, destino) VALUES (?1, ?2, ?3)")?;
    for (o, d) in pares {
        stmt.execute(params![lote, o, d])?;
    }
    Ok(())
}

pub fn cerrar_lote(conn: &Connection, lote: &str) {
    let _ = conn.execute(
        "DELETE FROM diario_movimientos WHERE lote = ?1",
        params![lote],
    );
}

/// Reconcilia lotes abandonados. Si el archivo ya está en el destino y no en
/// el origen, la BD se actualiza a la ruta real (se completa la intención).
/// Si sigue en el origen, no hay nada que hacer. Devuelve cuántas rutas de
/// la BD se corrigieron. Nunca borra ni mueve archivos.
pub fn recuperar_pendientes(conn: &Connection) -> rusqlite::Result<usize> {
    let pendientes: Vec<(String, String)> = {
        let mut stmt =
            conn.prepare("SELECT origen, destino FROM diario_movimientos ORDER BY id")?;
        let filas = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        filas.collect::<Result<_, _>>()?
    };
    let mut corregidos = 0;
    for (origen, destino) in pendientes {
        if !Path::new(&origen).exists() && Path::new(&destino).is_file() {
            corregidos += conn.execute(
                "UPDATE archivos SET ruta_local = ?1 WHERE ruta_local = ?2
                 AND NOT EXISTS (SELECT 1 FROM archivos WHERE ruta_local = ?1)",
                params![destino, origen],
            )?;
        }
    }
    conn.execute("DELETE FROM diario_movimientos", [])?;
    Ok(corregidos)
}

/// Borra temporales huérfanos de importaciones interrumpidas.
pub fn limpiar_temporales(carpeta: &Path) -> usize {
    let mut n = 0;
    for e in walkdir::WalkDir::new(carpeta).into_iter().flatten() {
        let es_temporal =
            e.file_type().is_file() && e.file_name().to_string_lossy().ends_with(".importando.tmp");
        if es_temporal && std::fs::remove_file(e.path()).is_ok() {
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recupera_reorganizacion_interrumpida() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::ejecutar_migraciones(&mut conn).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        // 3 archivos; "se movieron" 2 antes del cierre forzado.
        let mut pares = Vec::new();
        for i in 0..3 {
            let o = tmp.path().join(format!("o{i}.pdf"));
            let d = tmp.path().join(format!("d{i}.pdf"));
            std::fs::write(&o, b"x").unwrap();
            conn.execute(
                "INSERT INTO archivos (ruta_local, formato) VALUES (?1,'PDF')",
                params![o.to_string_lossy()],
            )
            .unwrap();
            pares.push((
                o.to_string_lossy().to_string(),
                d.to_string_lossy().to_string(),
            ));
        }
        registrar_lote(&conn, "L1", &pares).unwrap();
        for (o, d) in pares.iter().take(2) {
            std::fs::rename(o, d).unwrap(); // BD sin actualizar: la transacción murió
        }
        assert_eq!(recuperar_pendientes(&conn).unwrap(), 2);
        let n_inexistentes: i64 = {
            let mut s = conn.prepare("SELECT ruta_local FROM archivos").unwrap();
            let rutas: Vec<String> = s
                .query_map([], |r| r.get(0))
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            rutas.iter().filter(|r| !Path::new(r).exists()).count() as i64
        };
        assert_eq!(n_inexistentes, 0, "BD y disco coherentes tras recuperar");
        let quedan: i64 = conn
            .query_row("SELECT count(*) FROM diario_movimientos", [], |r| r.get(0))
            .unwrap();
        assert_eq!(quedan, 0);
    }

    #[test]
    fn limpia_temporales_huerfanos() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.pdf.importando.tmp"), b"x").unwrap();
        std::fs::write(tmp.path().join("b.pdf"), b"x").unwrap();
        assert_eq!(limpiar_temporales(tmp.path()), 1);
        assert!(tmp.path().join("b.pdf").exists());
    }
}
