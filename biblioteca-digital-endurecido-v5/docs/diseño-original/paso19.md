Explica las mejores configuraciones de PRAGMA en SQLite para optimizar lectura/escritura y reducir consumo de RAM en la aplicación.

Para optimizar **SQLite** en un entorno desktop Local-First (como Rust + Tauri), la clave está en equilibrar la **concurrencia de lectura/escritura multihilo** (UI, File Watcher, Scrapers) con un **bajo consumo de memoria RAM** y un impacto mínimo en el disco SSD.

A continuación se detallan los ajustes de `PRAGMA` recomendados, su explicación técnica y cómo aplicarlos en la inicialización de la base de datos.

---

### Configuración SQL Recomendada para Inicialización

Ejecuta estas sentencias **inmediatamente después de abrir cada conexión** a la base de datos:

```sql
-- 1. Modo de diario e integridad de sincronización
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;

-- 2. Control de memoria RAM y caché
PRAGMA cache_size = -4000;         -- Máximo ~4 MB de RAM por caché de conexión
PRAGMA temp_store = MEMORY;        -- Tablas temporales e índices en RAM

-- 3. Manejo de concurrencia y bloqueos multihilo
PRAGMA busy_timeout = 5000;        -- Espera hasta 5000 ms antes de lanzar SQLITE_BUSY

-- 4. Optimización de almacenamiento física y rendimiento de disco
PRAGMA page_size = 4096;           -- Tamaño de página alineado con bloques SSD (4 KiB)
PRAGMA foreign_keys = ON;          -- Integridad referencial activada
PRAGMA auto_vacuum = INCREMENTAL;  -- Reclamación progresiva de espacio en disco

```

---

### Desglose Detallado por Objetivo

#### 1. Maximizar Rendimiento de Lectura y Escritura

| PRAGMA | Valor Recomendado | ¿Por qué optimiza el rendimiento? |
| --- | --- | --- |
| **`journal_mode`** | `WAL` *(Write-Ahead Logging)* | Reemplaza el diaro de transacciones tradicional por un archivo log (`-wal`). Permite que **múltiples hilos lean simultáneamente mientras otro hilo escribe**, sin bloquear la base de datos. |
| **`synchronous`** | `NORMAL` | En modo `WAL`, la configuración `NORMAL` garantiza integridad ante fallos de la aplicación y cortes de energía, reduciendo drásticamente las llamadas a disco (`fsync`) en comparación con `FULL`. |

> **Impacto:** Las operaciones de lectura de la UI (visor EPUB, búsquedas) no se congelan mientras el *File Watcher* o el *Scraper* insertan cientos de capítulos en segundo plano.

---

#### 2. Reducir y Controlar el Consumo de Memoria RAM

| PRAGMA | Valor Recomendado | ¿Por qué reduce el consumo de RAM? |
| --- | --- | --- |
| **`cache_size`** | `-4000` | Define el límite de páginas mantenidas en caché. Un valor **negativo** especifica el límite en KiB (ej. `-4000` = **4.000 KiB / ~4 MB**). Evita que SQLite consuma cientos de MBs de caché en bases de datos grandes. |
| **`temp_store`** | `MEMORY` | Guarda tablas temporales y resultados intermedios de ordenamiento (`ORDER BY`, `FTS5`) en RAM en lugar de crear archivos temporales en disco. Dado que el tamaño del caché está controlado, esto acelerará las búsquedas sin disparar la memoria. |
| **`mmap_size`** | `0` *(por defecto)* o `268435456` *(256MB max)* | Memory-Mapped I/O mapea partes de la DB a la RAM del proceso. Para mantener el consumo de RAM al mínimo absoluto en equipos modestos, se recomienda dejarlo deshabilitado (`0`) o limitar su tamaño. |

---

#### 3. Prevenir Errores de Concurrencia Multihilo (`SQLITE_BUSY`)

| PRAGMA | Valor Recomendado | ¿Por qué es vital en Rust? |
| --- | --- | --- |
| **`busy_timeout`** | `5000` | Si el *Scraper* está ejecutando una transacción de escritura en un hilo secundario y la UI intenta actualizar el punto de lectura, SQLite esperará **hasta 5 segundos** a que se libere el cerrojo antes de devolver un error `Database Locked`. |

---

#### 4. Alineación de Disco y Mantenimiento

* **`page_size = 4096`**: Ajusta el tamaño de página a 4 KB, que coincide exactamente con el tamaño de sector por defecto de los sistemas de archivos modernos (NTFS, EXT4, APFS) y unidades de estado sólido (SSD).
* **`auto_vacuum = INCREMENTAL`**: Cuando se eliminan libros o metadatos, en lugar de dejar huecos vacíos en la base de datos que fragmentan la memoria y el disco, `INCREMENTAL` permite ejecutar `PRAGMA incremental_vacuum(100);` periódicamente en segundo plano para liberar espacio sin congelar la app.

---

### Ejemplo de Aplicación en Rust (`rusqlite` / `sqlx`)

Al configurar el pool de conexiones en Rust, es imprescindible aplicar estos pragmas al abrir cada conexión.

#### Con `rusqlite`:

```rust
use rusqlite::{Connection, Result};

fn abrir_base_datos(ruta: &str) -> Result<Connection> {
    let conn = Connection::open(ruta)?;

    // Aplicar configuraciones de optimización
    conn.execute_batch("
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA cache_size = -4000;
        PRAGMA temp_store = MEMORY;
        PRAGMA busy_timeout = 5000;
        PRAGMA foreign_keys = ON;
    ")?;

    Ok(conn)
}

```

#### Con `sqlx` (Pool de Conexiones Asíncrono):

```rust
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions, SqliteJournalMode, SqliteSynchronous};
use std::str::FromStr;
use std::time::Duration;

pub async fn crear_pool_db(ruta_db: &str) -> Result<sqlx::SqlitePool, sqlx::Error> {
    let options = SqliteConnectOptions::from_str(ruta_db)?
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_millis(5000))
        .page_size(4096);

    SqlitePoolOptions::new()
        .max_connections(5) // Un número bajo de conexiones es ideal en SQLite WAL
        .connect_with(options)
        .await
}

```
