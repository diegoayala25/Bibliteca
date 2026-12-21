Diseña una estrategia de pruebas unitarias e integración para el backend en Rust (SQLite, File Watcher y Sanitizador TTS).

La estrategia de pruebas para el backend en Rust se divide en **Pruebas Unitarias** (aisladas y ultrarrápidas para la lógica pura como el sanitizador) y **Pruebas de Integración** (para interacciones reales con SQLite en memoria y el sistema de archivos temporal).

```text
src/
├── tts/
│   └── sanitizer.rs       # Pruebas unitarias en el mismo archivo con #[cfg(test)]
├── db/
│   └── mod.rs
└── watcher/
    └── mod.rs
tests/                      # Pruebas de integración de caja negra
├── db_integration.rs      # Pruebas SQLite (:memory:)
└── watcher_integration.rs # Pruebas File Watcher con tempfile

```

---

### 1. Pruebas Unitarias: Sanitizador TTS (`src/tts/sanitizer.rs`)

Al ser lógica determinista y sin I/O, se ejecutan en microsegundos validando casos límite de parsing.

```rust
#[cfg(test)]
mod tests {
    use super::SanitizadorTTS;

    #[test]
    fn test_limpieza_asteriscos_y_markdown() {
        let sanitizador = SanitizadorTTS::new();

        let texto_sucio = "**Hola** *mundo*, esto es * * * una prueba***.";
        let resultado = sanitizador.limpiar_texto(texto_sucio);

        assert_eq!(resultado, "Hola mundo, esto es una prueba.");
    }

    #[test]
    fn test_limpieza_comillas_y_simbolos() {
        let sanitizador = SanitizadorTTS::new();

        let texto_sucio = r#"Él dijo: ""Hola"", «bienvenido»."#;
        let resultado = sanitizador.limpiar_texto(texto_sucio);

        assert_eq!(resultado, "Él dijo: Hola, bienvenido.");
    }

    #[test]
    fn test_eliminacion_notas_al_pie() {
        let sanitizador = SanitizadorTTS::new();

        let texto_sucio = "El imperio romano [1] cayó en el siglo V [nota 2].";
        let resultado = sanitizador.limpiar_texto(texto_sucio);

        assert_eq!(resultado, "El imperio romano cayó en el siglo V.");
    }

    #[test]
    fn test_reconstruccion_palabras_cortadas_pdf() {
        let sanitizador = SanitizadorTTS::new();

        let texto_sucio = "Esta es una pa- \n labra dividida por el PDF.";
        let resultado = sanitizador.limpiar_texto(texto_sucio);

        assert_eq!(resultado, "Esta es una palabra dividida por el PDF.");
    }
}

```

---

### 2. Pruebas de Integración: SQLite y FTS5 (`tests/db_integration.rs`)

Utilizan una base de datos SQLite en memoria (`:memory:`) para asegurar que cada prueba sea $100\%$ aislada, rápida y no deje archivos basura.

```rust
use rusqlite::{Connection, Result};

// Utilidad para instanciar la BD de prueba aislada
fn setup_db_memoria() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;

    // Activar Pragmas y crear Esquema
    conn.execute_batch("
        PRAGMA foreign_keys = ON;
        PRAGMA journal_mode = WAL;

        CREATE TABLE obras (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            titulo TEXT NOT NULL,
            sinopsis TEXT
        );

        CREATE TABLE archivos (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            obra_id INTEGER NOT NULL,
            progreso_pagina INTEGER DEFAULT 0,
            total_paginas INTEGER DEFAULT 0,
            estado_lectura TEXT DEFAULT 'NO_LEIDO',
            FOREIGN KEY (obra_id) REFERENCES obras(id) ON DELETE CASCADE
        );

        CREATE TRIGGER actualizar_estado_lectura
        AFTER UPDATE OF progreso_pagina ON archivos
        BEGIN
            UPDATE archivos
            SET estado_lectura = CASE
                WHEN NEW.progreso_pagina >= NEW.total_paginas AND NEW.total_paginas > 0 THEN 'TERMINADO'
                WHEN NEW.progreso_pagina > 0 THEN 'LEYENDO'
                ELSE 'NO_LEIDO'
            END
            WHERE id = NEW.id;
        END;
    ")?;

    Ok(conn)
}

#[test]
fn test_trigger_estado_lectura_automatico() -> Result<()> {
    let conn = setup_db_memoria()?;

    // Insertar obra y archivo
    conn.execute("INSERT INTO obras (titulo) VALUES ('Berserk')", [])?;
    conn.execute("INSERT INTO archivos (obra_id, total_paginas) VALUES (1, 100)", [])?;

    // 1. Verificar estado inicial
    let estado: String = conn.query_row("SELECT estado_lectura FROM archivos WHERE id = 1", [], |r| r.get(0))?;
    assert_eq!(estado, "NO_LEIDO");

    // 2. Simular lectura parcial
    conn.execute("UPDATE archivos SET progreso_pagina = 45 WHERE id = 1", [])?;
    let estado: String = conn.query_row("SELECT estado_lectura FROM archivos WHERE id = 1", [], |r| r.get(0))?;
    assert_eq!(estado, "LEYENDO");

    // 3. Simular lectura completa
    conn.execute("UPDATE archivos SET progreso_pagina = 100 WHERE id = 1", [])?;
    let estado: String = conn.query_row("SELECT estado_lectura FROM archivos WHERE id = 1", [], |r| r.get(0))?;
    assert_eq!(estado, "TERMINADO");

    Ok(())
}

```

---

### 3. Pruebas de Integración: File Watcher (`tests/watcher_integration.rs`)

Utiliza la crate `tempfile` para crear un directorio temporal del sistema operativo, simular eventos del File System (`notify-rs`) y verificar la captura asíncrona.

```rust
use std::fs::File;
use std::io::Write;
use std::sync::mpsc::channel;
use std::time::Duration;
use tempfile::tempdir;
use notify::{Watcher, RecursiveMode, Result as NotifyResult};

#[test]
fn test_deteccion_creacion_archivo_nuevo() -> NotifyResult<()> {
    // 1. Crear directorio temporal aislado
    let dir = tempdir().expect("No se pudo crear directorio temporal");
    let ruta_dir = dir.path();

    let (tx, rx) = channel();

    // 2. Inicializar el watcher apuntando al directorio temporal
    let mut watcher = notify::recommended_watcher(move |res| {
        if let Ok(event) = res {
            let _ = tx.send(event);
        }
    })?;

    watcher.watch(ruta_dir, RecursiveMode::NonRecursive)?;

    // 3. Simular la creación de un nuevo volumen EPUB
    let ruta_archivo = ruta_dir.join("manga_vol_01.epub");
    let mut file = File::create(&ruta_archivo).expect("No se pudo crear archivo");
    writeln!(file, "contenido simulado").unwrap();

    // 4. Esperar el evento del canal con un timeout de 2 segundos
    let evento = rx.recv_timeout(Duration::from_secs(2));
    assert!(evento.is_ok(), "El File Watcher no detectó el archivo nuevo a tiempo");

    Ok(())
}

```

---

### Ejecución de Pruebas y Comandos Recomendados

```bash
# Dependencia requerida en Cargo.toml para pruebas de archivos:
# [dev-dependencies]
# tempfile = "3.8"

# Ejecutar todas las pruebas unitarias y de integración
cargo test

# Ejecutar pruebas mostrando la salida estándar (logs / println!)
cargo test -- --nocapture

# Ejecutar únicamente las pruebas del sanitizador TTS
cargo test tts::sanitizer

```
