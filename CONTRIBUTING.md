# Contribuir a Biblioteca Digital

Gracias por el interés en mejorar el proyecto. Esto es informal a
propósito — es un proyecto hobby, no una empresa con proceso.

## Antes de escribir código

- Para cambios chicos (bug fix puntual, typo, mejora menor): directo a un
  PR.
- Para cambios grandes (nueva función, refactor de una parte central):
  abrí un issue primero para discutir el enfoque antes de invertir tiempo
  escribiendo algo que capaz no encaja con la dirección del proyecto.

## Setup local

Ver la sección "Desarrollo" del [README](README.md). En resumen:

```bash
cd frontend && npm install
cd ../src-tauri && cargo tauri dev
```

## Convenciones del proyecto

- **Idioma**: identificadores, comentarios y UI están en español. Mantené
  esa convención en código nuevo (los nombres de crates/paquetes externos
  quedan en inglés, obviamente).
- **Comentarios que explican el "por qué", no el "qué"**: el código ya
  dice qué hace; los comentarios están para explicar decisiones no
  obvias, trade-offs, o bugs que se evitan a propósito. Si vas a tocar
  algo con un comentario así, leelo — probablemente hay una razón para
  que esté como está.
- **Migraciones de esquema**: el proyecto utiliza un sistema de migraciones
  versionadas en `src-tauri/src/db/mod.rs` registrado en la tabla
  `schema_migrations` (actualmente versiones 1 a 8).
  - Cada migración se ejecuta en su propia transacción con
    `PRAGMA foreign_keys = OFF` durante la ejecución (y restaurado a `ON` al
    finalizar, incluso si ocurre un error).
  - Al agregar una nueva migración: asigná el siguiente número entero,
    hacela idempotente cuando sea posible, usá listas explícitas de columnas
    en `INSERT INTO ... SELECT`, y preservá los datos existentes.
  - Si recreás una tabla (`DROP` + `RENAME`) que tenga triggers o índices
    FTS5 asociados (`autores`, `obras`, `archivos`), volvé a aplicar
    `SCHEMA_SQL` y llamá a `reconstruir_indices_fts`.
  - Toda migración nueva debe incluir una prueba que parta de una base de
    la versión anterior y verifique integridad de datos, claves foráneas y
    búsqueda FTS5.
- **Tests**: si arreglás un bug, un test que lo reproduzca es la mejor
  forma de que no vuelva. `cargo test` corre los del backend.

## Antes de abrir el PR

- `cargo test` (backend) y `npx tsc --noEmit` + `npx vite build`
  (frontend) tienen que pasar limpio.
- Si tocaste algo relacionado a TTS, extracción de archivos, o cualquier
  cosa que dependa de herramientas externas del sistema operativo,
  contá en la descripción del PR en qué plataforma lo probaste — es un
  proyecto multiplataforma (Windows/macOS/Linux) y varias partes tienen
  comportamiento específico por sistema operativo que no siempre se
  puede validar en CI.

## Reportar bugs

Un issue con: qué esperabas que pasara, qué pasó en realidad, y los
pasos para reproducirlo. Si es algo del backend en Rust, el log de
`cargo tauri dev` suele tener la pista real.
