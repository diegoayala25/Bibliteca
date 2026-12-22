pub mod queries;

use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::Connection;
use std::path::Path;

pub type Pool = r2d2::Pool<SqliteConnectionManager>;

const SCHEMA_SQL: &str = include_str!("../../migrations/0001_init.sql");

/// Aplica los PRAGMAs recomendados para un entorno desktop local-first:
/// WAL para lecturas concurrentes con escrituras en curso, cache acotado
/// para no disparar el consumo de RAM, y llaves foráneas activas.
fn apply_pragmas(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        PRAGMA busy_timeout = 8000;  -- esperar bloqueos de otro escritor en vez de fallar
        PRAGMA foreign_keys = ON;
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA cache_size = -4000;   -- ~4 MB por conexión
        PRAGMA temp_store = MEMORY;
        PRAGMA mmap_size = 134217728; -- 128 MB
        ",
    )
}

/// Crea (o abre) la base de datos en `db_path`, aplica PRAGMAs y ejecuta
/// las migraciones si las tablas todavía no existen. Devuelve un pool
/// r2d2 para uso concurrente desde comandos Tauri y el file watcher.
pub fn init_pool(db_path: &Path) -> anyhow::Result<Pool> {
    let manager = SqliteConnectionManager::file(db_path).with_init(|c| apply_pragmas(c));
    let pool = r2d2::Pool::builder().max_size(8).build(manager)?;

    let mut conn = pool.get()?;
    ejecutar_migraciones(&mut conn)?;

    Ok(pool)
}

/// Abre una base de datos SQLite en memoria con el esquema ya migrado,
/// para usar en pruebas unitarias que necesitan una `Connection` real
/// (no un pool) sin tocar el disco. No aplica `apply_pragmas`: el modo
/// WAL no existe para `:memory:` y las pruebas no necesitan los demás
/// ajustes de concurrencia pensados para un pool compartido.
#[cfg(test)]
pub(crate) fn abrir_en_memoria() -> anyhow::Result<Connection> {
    let mut conn = Connection::open_in_memory()?;
    ejecutar_migraciones(&mut conn)?;
    Ok(conn)
}

/// Reconstruye los índices FTS5 "externos" (content=...) desde sus tablas
/// de origen. Imprescindible después de recrear una tabla (DROP + RENAME):
/// el índice conserva entradas de las filas viejas y puede devolver
/// resultados que apuntan a filas distintas con el mismo rowid.
pub(crate) fn reconstruir_indices_fts(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "INSERT INTO autores_fts(autores_fts) VALUES('rebuild');
         INSERT INTO obras_fts(obras_fts) VALUES('rebuild');
         INSERT INTO archivos_fts(archivos_fts) VALUES('rebuild');",
    )
}

/// Migraciones versionadas: cada una corre en su propia transacción y se
/// registra en `schema_migrations`. Las funciones `migrar_*` son
/// idempotentes, así que una base creada antes de existir este sistema
/// simplemente las recorre una vez y queda registrada.
type Migracion = fn(&Connection) -> rusqlite::Result<()>;

fn migraciones() -> Vec<(i64, &'static str, Migracion)> {
    vec![
        (1, "esquema_inicial", |c| c.execute_batch(SCHEMA_SQL)),
        (2, "check_proveedor", migrar_check_proveedor),
        (3, "check_formato_y_triggers_fts", |c| {
            migrar_check_formato(c)?;
            // Recrear `archivos` borra sus triggers: se restauran y se
            // reconstruye el índice FTS5 (hallazgo de auditoría).
            c.execute_batch(SCHEMA_SQL)?;
            reconstruir_indices_fts(c)
        }),
        (4, "trigger_auto_leyendo", |c| {
            migrar_trigger_auto_leyendo(c)?;
            c.execute_batch(SCHEMA_SQL)
        }),
        (5, "reconstruir_fts", reconstruir_indices_fts),
        (6, "diario_movimientos", |c| {
            c.execute_batch(crate::importer::diario::MIGRACION_SQL)
        }),
        (7, "papelera", |c| {
            c.execute_batch(crate::storage::integridad::MIGRACION_PAPELERA_SQL)
        }),
        (8, "trabajos", |c| {
            c.execute_batch(crate::jobs::MIGRACION_SQL)
        }),
    ]
}

pub(crate) fn ejecutar_migraciones(conn: &mut Connection) -> anyhow::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            nombre TEXT NOT NULL,
            aplicada_en DATETIME DEFAULT CURRENT_TIMESTAMP
        );",
    )?;
    for (version, nombre, f) in migraciones() {
        let ya: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
            [version],
            |r| r.get(0),
        )?;
        if ya {
            continue;
        }
        // Con llaves foráneas activas, DROP TABLE hace un DELETE implícito
        // (y puede disparar ON DELETE SET NULL/CASCADE): se apagan mientras
        // dura la migración, como recomienda la documentación de SQLite.
        conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
        let resultado = (|| -> anyhow::Result<()> {
            let tx = conn.transaction()?;
            f(&tx)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, nombre) VALUES (?1, ?2)",
                rusqlite::params![version, nombre],
            )?;
            tx.commit()?;
            Ok(())
        })();
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        resultado.map_err(|e| anyhow::anyhow!("Migración {version} ({nombre}) falló: {e}"))?;
    }
    Ok(())
}

/// Bases de datos creadas antes de sumar CrossRef/Jikan como proveedores
/// tienen un `CHECK(proveedor IN (...))` con una lista cerrada que no los
/// incluye. Como el esquema solo usa `CREATE TABLE IF NOT EXISTS` (sin
/// migraciones versionadas), ese CHECK viejo nunca se actualiza solo en
/// una base ya existente — hay que recrear la tabla explícitamente.
/// SQLite no permite modificar un CHECK con ALTER TABLE directamente.
fn migrar_check_proveedor(conn: &Connection) -> rusqlite::Result<()> {
    let sql_actual: Option<String> = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='metadatos_externos'",
            [],
            |r| r.get(0),
        )
        .ok();
    let Some(sql_actual) = sql_actual else {
        return Ok(());
    };
    if !sql_actual.contains("CHECK") {
        return Ok(()); // ya está migrada (o es una base nueva sin el CHECK viejo)
    }

    conn.execute_batch(
        "
        CREATE TABLE metadatos_externos_nuevo (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            obra_id INTEGER NOT NULL,
            proveedor TEXT NOT NULL,
            id_externo TEXT NOT NULL,
            datos_json TEXT,
            updated_at DATETIME DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY (obra_id) REFERENCES obras(id) ON DELETE CASCADE,
            UNIQUE(obra_id, proveedor)
        );
        INSERT INTO metadatos_externos_nuevo SELECT * FROM metadatos_externos;
        DROP TABLE metadatos_externos;
        ALTER TABLE metadatos_externos_nuevo RENAME TO metadatos_externos;
        ",
    )
}

/// Igual que `migrar_check_proveedor`, pero para `archivos.formato`
/// (necesario para que XLSX, y cualquier formato futuro, no choque con
/// un CHECK cerrado en bases de datos ya existentes).
fn migrar_check_formato(conn: &Connection) -> rusqlite::Result<()> {
    let sql_actual: Option<String> = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='archivos'",
            [],
            |r| r.get(0),
        )
        .ok();
    let Some(sql_actual) = sql_actual else {
        return Ok(());
    };
    if !sql_actual.contains("CHECK(formato") {
        return Ok(()); // ya está migrada (o es una base nueva sin el CHECK viejo)
    }

    conn.execute_batch(
        "
        CREATE TABLE archivos_nuevo (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            obra_id INTEGER,
            titulo_capitulo TEXT,
            numero_volumen REAL,
            numero_capitulo REAL,
            ruta_local TEXT NOT NULL UNIQUE,
            formato TEXT NOT NULL,
            tamano_bytes INTEGER,
            hash_sha256 TEXT,
            fecha_publicacion DATE,
            estado_lectura TEXT NOT NULL DEFAULT 'NO_LEIDO' CHECK(estado_lectura IN ('NO_LEIDO','LEYENDO','TERMINADO')),
            progreso_pagina INTEGER DEFAULT 0,
            total_paginas INTEGER DEFAULT 0,
            ultimo_acceso DATETIME,
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
            updated_at DATETIME DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY (obra_id) REFERENCES obras(id) ON DELETE SET NULL
        );
        INSERT INTO archivos_nuevo SELECT * FROM archivos;
        DROP TABLE archivos;
        ALTER TABLE archivos_nuevo RENAME TO archivos;
        ",
    )
}

/// Bases de datos creadas antes del fix de la condición de carrera entre
/// `trg_archivos_auto_terminado` y `trg_archivos_auto_leyendo` (un
/// archivo que pasa de 0 al 100% en un solo paso quedaba en LEYENDO en
/// vez de TERMINADO) tienen la versión vieja del segundo trigger, sin la
/// condición extra que evita pisar el TERMINADO. A diferencia de una
/// tabla, un trigger no tiene datos propios que preservar: alcanza con
/// borrarlo para que el siguiente `execute_batch(SCHEMA_SQL)` lo
/// reconstruya ya con la versión corregida (misma idea que la
/// reconstrucción de triggers tras `migrar_check_formato`).
fn migrar_trigger_auto_leyendo(conn: &Connection) -> rusqlite::Result<()> {
    let sql_actual: Option<String> = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='trigger' AND name='trg_archivos_auto_leyendo'",
            [],
            |r| r.get(0),
        )
        .ok();
    let Some(sql_actual) = sql_actual else {
        return Ok(());
    };
    if sql_actual.contains("total_paginas = 0") {
        return Ok(()); // ya está migrado
    }
    conn.execute_batch("DROP TRIGGER trg_archivos_auto_leyendo;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crea_esquema_en_memoria() {
        let manager = SqliteConnectionManager::memory();
        let pool = r2d2::Pool::builder().build(manager).unwrap();
        let conn = pool.get().unwrap();
        apply_pragmas(&conn).unwrap();
        conn.execute_batch(SCHEMA_SQL).unwrap();

        let count: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='obras'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn migra_check_proveedor_preservando_datos() {
        let manager = SqliteConnectionManager::memory();
        let pool = r2d2::Pool::builder().build(manager).unwrap();
        let conn = pool.get().unwrap();
        apply_pragmas(&conn).unwrap();
        conn.execute_batch(SCHEMA_SQL).unwrap();

        // Simula una base "vieja": recrea metadatos_externos con el CHECK
        // cerrado que tenían las versiones anteriores del esquema.
        conn.execute_batch(
            "
            DROP TABLE metadatos_externos;
            CREATE TABLE metadatos_externos (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                obra_id INTEGER NOT NULL,
                proveedor TEXT NOT NULL CHECK(proveedor IN ('MANGADEX','ANILIST')),
                id_externo TEXT NOT NULL,
                datos_json TEXT,
                updated_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                FOREIGN KEY (obra_id) REFERENCES obras(id) ON DELETE CASCADE,
                UNIQUE(obra_id, proveedor)
            );
            INSERT INTO obras (id, titulo, tipo) VALUES (1, 'Obra de prueba', 'BOOK');
            INSERT INTO metadatos_externos (obra_id, proveedor, id_externo) VALUES (1, 'MANGADEX', 'abc123');
            ",
        )
        .unwrap();

        migrar_check_proveedor(&conn).unwrap();

        // El dato viejo se preservó...
        let id_externo: String = conn
            .query_row(
                "SELECT id_externo FROM metadatos_externos WHERE proveedor = 'MANGADEX'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(id_externo, "abc123");

        // ...y ahora un proveedor que antes no estaba en la lista funciona.
        conn.execute(
            "INSERT INTO metadatos_externos (obra_id, proveedor, id_externo) VALUES (1, 'JIKAN', 'xyz789')",
            [],
        )
        .unwrap();
    }

    #[test]
    fn migra_check_formato_preservando_datos() {
        let manager = SqliteConnectionManager::memory();
        let pool = r2d2::Pool::builder().build(manager).unwrap();
        let conn = pool.get().unwrap();
        apply_pragmas(&conn).unwrap();
        conn.execute_batch(SCHEMA_SQL).unwrap();

        // Simula una base "vieja": recrea archivos con el CHECK cerrado
        // que tenían las versiones anteriores del esquema (sin XLSX).
        conn.execute_batch(
            "
            DROP TABLE archivos;
            CREATE TABLE archivos (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                obra_id INTEGER,
                titulo_capitulo TEXT,
                numero_volumen REAL,
                numero_capitulo REAL,
                ruta_local TEXT NOT NULL UNIQUE,
                formato TEXT NOT NULL CHECK(formato IN ('PDF','EPUB','CBZ','CBR','MOBI','AZW3','DOCX','TXT','OTHER')),
                tamano_bytes INTEGER,
                hash_sha256 TEXT,
                fecha_publicacion DATE,
                estado_lectura TEXT NOT NULL DEFAULT 'NO_LEIDO' CHECK(estado_lectura IN ('NO_LEIDO','LEYENDO','TERMINADO')),
                progreso_pagina INTEGER DEFAULT 0,
                total_paginas INTEGER DEFAULT 0,
                ultimo_acceso DATETIME,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                updated_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                FOREIGN KEY (obra_id) REFERENCES obras(id) ON DELETE SET NULL
            );
            INSERT INTO obras (id, titulo, tipo) VALUES (1, 'Obra de prueba', 'BOOK');
            INSERT INTO archivos (obra_id, ruta_local, formato) VALUES (1, '/tmp/prueba.pdf', 'PDF');
            ",
        )
        .unwrap();

        migrar_check_formato(&conn).unwrap();
        // Re-ejecutar el esquema, igual que hace init_pool, para
        // reconstruir los triggers que se perdieron al recrear la tabla.
        conn.execute_batch(SCHEMA_SQL).unwrap();

        let ruta: String = conn
            .query_row(
                "SELECT ruta_local FROM archivos WHERE formato = 'PDF'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ruta, "/tmp/prueba.pdf");

        // Un formato que antes no estaba en la lista ahora funciona.
        conn.execute(
            "INSERT INTO archivos (obra_id, ruta_local, formato) VALUES (1, '/tmp/prueba.xlsx', 'XLSX')",
            [],
        )
        .unwrap();

        // Los triggers se reconstruyeron: marcar progreso debe disparar
        // el cambio automático a LEYENDO.
        conn.execute(
            "UPDATE archivos SET progreso_pagina = 1, total_paginas = 10 WHERE ruta_local = '/tmp/prueba.xlsx'",
            [],
        )
        .unwrap();
        let estado: String = conn
            .query_row(
                "SELECT estado_lectura FROM archivos WHERE ruta_local = '/tmp/prueba.xlsx'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(estado, "LEYENDO");
    }

    #[test]
    fn progreso_de_cero_a_total_en_un_paso_queda_terminado() {
        // Reproduce el bug reportado: un documento de 1 sola página (o
        // cualquier archivo que salte de 0 al 100% en un único UPDATE, sin
        // pasos intermedios) debe quedar TERMINADO, no pisado por el
        // trigger de "auto-leyendo".
        let manager = SqliteConnectionManager::memory();
        let pool = r2d2::Pool::builder().build(manager).unwrap();
        let conn = pool.get().unwrap();
        apply_pragmas(&conn).unwrap();
        conn.execute_batch(SCHEMA_SQL).unwrap();

        conn.execute_batch(
            "
            INSERT INTO obras (id, titulo, tipo) VALUES (1, 'Obra de prueba', 'BOOK');
            INSERT INTO archivos (id, obra_id, ruta_local, formato, total_paginas)
            VALUES (1, 1, '/tmp/una_pagina.pdf', 'PDF', 1);
            ",
        )
        .unwrap();

        conn.execute("UPDATE archivos SET progreso_pagina = 1 WHERE id = 1", [])
            .unwrap();

        let estado: String = conn
            .query_row(
                "SELECT estado_lectura FROM archivos WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(estado, "TERMINADO");
    }

    #[test]
    fn migraciones_son_idempotentes_y_reconstruyen_fts() {
        let mut conn = Connection::open_in_memory().unwrap();
        apply_pragmas(&conn).unwrap();
        ejecutar_migraciones(&mut conn).unwrap();
        ejecutar_migraciones(&mut conn).unwrap(); // segunda vez: no hace nada
        let n: i64 = conn
            .query_row("SELECT count(*) FROM schema_migrations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 8);

        conn.execute_batch(
            "INSERT INTO obras (id, titulo, tipo) VALUES (1, 'O', 'BOOK');
             INSERT INTO archivos (id, obra_id, ruta_local, formato, titulo_capitulo) VALUES (1, 1, '/a.pdf', 'PDF', 'zorro');",
        ).unwrap();
        // Simula el desfase: el índice queda con un término viejo tras recrear la tabla.
        conn.execute_batch("DROP TRIGGER IF EXISTS trg_archivos_ad; DELETE FROM archivos;")
            .unwrap();
        conn.execute_batch("INSERT INTO archivos (id, obra_id, ruta_local, formato, titulo_capitulo) VALUES (1, 1, '/b.pdf', 'PDF', 'lobo');").unwrap();
        reconstruir_indices_fts(&conn).unwrap();
        let viejo: i64 = conn
            .query_row(
                "SELECT count(*) FROM archivos_fts WHERE archivos_fts MATCH 'zorro'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let nuevo: i64 = conn
            .query_row(
                "SELECT count(*) FROM archivos_fts WHERE archivos_fts MATCH 'lobo'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(viejo, 0);
        assert_eq!(nuevo, 1);
    }
}
