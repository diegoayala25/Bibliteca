# Registro de cambios — Endurecimiento tras la auditoría técnica

**Fecha:** 2026-11-07 (v5) · 2026-12-20 (v5.1/v5.2) · 2026-12-21/22 (v5.2.2, ver abajo) · **Base:** `biblioteca-digital-corregido.zip` (v0.1.0)

## v5.2.2 (continuación) — Cierre de lo que quedó "pendiente de ejecución local" (2026-12-21/22)

Esta entrada documenta trabajo ejecutado con `npm`, `cargo`, `rustfmt` y
`clippy` reales (entorno con red limitada a los registros de paquetes y
toolchain Rust instalado ad hoc, ver nota al final). Reemplaza los puntos
de la sección anterior marcados como "pendiente de ejecución local".

### Implementado y probado automáticamente
- **`frontend/package-lock.json`:** `npm ci` fallaba (lockfile desincronizado
  del override `@xmldom/xmldom`: pedía `0.8.15`, el lockfile traía `0.9.12`,
  fuera del rango que Mammoth declara soportar). Regenerado con
  `npm install --package-lock-only`. Verificado: `npm ci` ✅, `npm run build` ✅,
  `npm audit --omit=dev --audit-level=high` ✅ (0 vulnerabilidades).
- **`frontend/vite.config.ts`:** `npm run build` fallaba por separado (hallazgo
  nuevo, no estaba en el encargo): `manualChunks` referenciaba el paquete
  `read-excel-file` sin subruta; esa librería ya no tiene entrada raíz en
  `exports`. Corregido a `read-excel-file/universal-single-thread` (la
  subruta que ya usa `Lector.tsx`).
- **`src-tauri/src/db/mod.rs`:** `cargo check --all-targets` fallaba
  (E0425, función no encontrada): faltaba `abrir_en_memoria()`, usada por
  los tests de `zip_exporter.rs`. Añadida (`#[cfg(test)]`): SQLite `:memory:`
  + migraciones reales.
- **`src-tauri/src/importer/zip_exporter.rs`:** al poder correr por fin esa
  suite, `exportar_detecta_archivo_modificado_y_no_deja_zip` fallaba en
  runtime: insertaba `obras.estado = 'READING'`, valor que **nunca** fue
  válido para esa columna (confundía `obras.estado`, estado de publicación,
  con `archivos.estado_lectura`). Corregido a `'ONGOING'`. Este test nunca
  se había ejecutado con éxito en el historial del repo (dependía de la
  función que faltaba).
- **`src-tauri/src/secretos.rs`, `src-tauri/Cargo.toml`:** warning
  `unused_mut` y dependencia `thiserror` sin un solo uso en `src/`; ambos
  corregidos.
- **`src-tauri/Cargo.lock`:** no existía versionado. Generado (formato v4,
  cargo 1.100) y confirmado que `cargo check --locked --all-targets`
  funciona con él.
- **`cargo fmt --check`:** fallaba en 7 archivos (solo envoltura de líneas
  largas, sin cambios de lógica). Aplicado `cargo fmt`.
- **`cargo clippy --locked --all-targets -- -D warnings`:** limpio, 0 warnings.
- **`cargo test --locked`:** ejecutada la suite completa **antes** de la
  corrección anterior: 73 aprobados, 1 fallido (el de `obras.estado`, ver
  arriba) — es el resultado real que motivó ese fix. **No se pudo re-ejecutar
  la suite completa después del fix**: el entorno de este agente se quedó sin
  espacio en disco al recompilar el stack GTK/WebKit2GTK completo que Tauri
  enlaza incluso para tests (`[dev-dependencies] tauri = { features = ["test"] }`
  arrastra `wry`/`tao`/`webkit2gtk-sys` en Linux). El fix es una corrección de
  un literal de un solo carácter de enum contra un `CHECK` ya leído
  directamente del esquema (`migrations/0001_init.sql`), por lo que se considera
  de bajo riesgo, pero **queda pendiente de validación en CI** (que sí tiene
  recursos de sobra para este build).
- **`.github/workflows/ci.yml`:** acciones de terceros (`actions/checkout`,
  `actions/setup-node`, `dtolnay/rust-toolchain@stable`) fijadas a SHA de
  commit en vez de tags/ramas movibles; añadido `--locked` a
  `cargo check`/`clippy`/`test` en CI (antes no lo llevaban, pese a que ahora
  sí existe `Cargo.lock` para hacerlo cumplir).

### Pendiente de validación (no ejecutable en este entorno)
- Re-ejecución de `cargo test --locked` tras el último fix (ver nota de disco
  arriba) — pedir a CI que confirme.
- Fase 6 completa del encargo: PDF >50 MB, EPUB/DOCX/XLSX/CBZ/CBR reales,
  Telegram, watcher, reorganización, papelera, migraciones de DBs antiguas:
  nada de esto se ejecutó contra archivos reales ni interfaz gráfica en esta
  sesión; no se declara "probado", solo lo que `cargo test`/`npm` cubren como
  unitarios (ver lista de arriba).
- Auditoría línea por línea de TOCTOU en `storage/mod.rs`/`renamer.rs` más
  allá de lo que ya cubren sus tests existentes (`rechaza_enlace_colgante_en_destino`,
  `destino_no_escapa_de_la_base`, etc., todos en verde): no se añadió hardening
  nuevo en esta sesión, solo se confirmó que el existente compila, pasa
  clippy y pasa sus tests.
- Comparación detallada de `biblioteca-digital-endurecido-v5/` más allá de
  confirmar que ningún archivo es exclusivo de esa carpeta (todo lo que
  contiene tiene una versión más nueva en el árbol activo); se recomienda
  archivarla fuera del árbol de trabajo pero no se ejecuta esa acción aquí.

**Nota de entorno:** esta sesión instaló Rust 1.100 vía conda-forge porque
el `rustc` 1.75 de los repositorios `apt` del contenedor es demasiado
antiguo para el árbol de dependencias actual (`edition2024` en una
dependencia transitiva). El runner real de GitHub Actions usa
`dtolnay/rust-toolchain@stable`, que no tiene este problema.

## v5.2.2 — Corrección sintáctica ZIP, eliminación de TOCTOU y guard RAII (2026-12-21)

**Base:** `biblioteca-digital-endurecido-v5.2.1` (conservando `v5`, `v5.1`, `v5.2` y `v5.2.1`).

### Correcciones aplicadas
1. **`src-tauri/src/importer/zip_exporter.rs`:**
   - Corregidos los **3 literales de cadena con comillas sin escapar** (`\"{}\"`) en los mensajes de destino existente, archivo modificado y destino aparecido durante exportación.
   - Añadido **`GuardTemporal<'a>` (RAII)** que elimina el archivo temporal `.exportando.tmp` ante cualquier error temprano, `?` o pánico; solo se desarma tras `std::fs::rename`.
   - Los archivos de origen se abren una sola vez con `crate::storage::abrir_regular_sin_seguir` (sin TOCTOU entre inspección y lectura).
2. **`src-tauri/src/storage/mod.rs`:** añadido `abrir_regular_sin_seguir()` con `O_NOFOLLOW` en Linux (`0o400000`) y macOS/BSD (`0x0100`) y comprobación de `file.metadata().is_file()` sobre el descriptor abierto. `FsStorage::verificar()` abre, verifica tamaño y calcula SHA-256 sobre el **mismo descriptor**.
3. **`src-tauri/src/secretos.rs`:** reutiliza `abrir_regular_sin_seguir()` y aplica `file.set_permissions(0o600)` directamente sobre el descriptor abierto (`fchmod`), cerrando la ventana TOCTOU entre `symlink_metadata`, `set_permissions` y `read`.
4. **`src-tauri/src/jobs.rs`:** añadido `AsaJob::progreso_persistido() -> Result<bool, String>` para distinguir progreso reportado de progreso persistido sin cancelar trabajos por fallos transitorios de SQLite (`progreso()` conserva compatibilidad).
5. **`frontend/src/components/Lector.tsx`:** añadido `rutaActivaRef` para evitar que el closure antiguo de `onLoadError` compare siempre contra el mismo `archivo.ruta_local` al cambiar rápido de documento.

### Pendiente de ejecución local (no ejecutable en este entorno)
- `frontend`: `npm install && npm ls @xmldom/xmldom && npm ci && npm run build && npm audit --omit=dev` (y commitear `package-lock.json`).
- `src-tauri`: `cargo fmt && cargo fmt --check && cargo check --all-targets && cargo clippy --all-targets -- -D warnings && cargo test` (y commitear `Cargo.lock`, luego activar `--locked` en CI).
- GitHub: archivar `biblioteca-digital-endurecido-v5/` bajo `docs/archivo/v5-original/` y confirmar una ejecución verde de GitHub Actions.

## v5.2.1 — Estabilización e integridad (2026-12-20)

**Base:** `biblioteca-digital-endurecido-v5.2` (conservando `v5`, `v5.1` y `v5.2`).

### Hallazgos confirmados y corregidos
1. **JobManager (`src-tauri/src/jobs.rs`):** eliminados los dos `self.cancelaciones.lock().unwrap()` residuales en `solicitar_cancelacion()` y `listar()`. `actualizar()` ahora devuelve `Result<bool, String>`, y `completar()`/`fallar()`/`marcar_cancelado()` solo retiran la bandera de cancelación si SQLite confirmó la transición o la fila ya era terminal. Nuevas pruebas: `mutex_envenenado_no_provoca_panico` y `error_sqlite_en_transicion_terminal_conserva_bandera`.
2. **Storage Engine (`src-tauri/src/storage/mod.rs`):** `FsStorage::verificar()` usa `symlink_metadata` y rechaza enlaces simbólicos (válidos o colgantes) como `EstadoArchivo::NoEsArchivo`. Prueba añadida en `verifica_estados` (`#[cfg(unix)]`).
3. **Exportación ZIP (`src-tauri/src/importer/zip_exporter.rs`):** rechaza sobrescribir destinos existentes (`symlink_metadata(zip_destino)`), rechaza enlaces simbólicos en el origen y calcula **SHA-256 real durante el streaming**; si difiere del hash guardado en SQLite aborta y elimina el temporal. Nuevas pruebas: `exportar_rechaza_destino_existente` y `exportar_detecta_archivo_modificado_y_no_deja_zip`.
4. **Secretos (`src-tauri/src/secretos.rs`):** rechaza enlaces simbólicos y archivos no regulares antes de leer `secret.key`; en Unix intenta restringir permisos abiertos a `0600` y falla explícitamente si no puede. Nueva prueba: `rechaza_enlace_simbolico_y_endurece_permisos`.
5. **Lector PDF (`frontend/src/components/Lector.tsx`):** `TransportePdf` deja de silenciar errores IPC con `new Uint8Array(0)`; ahora soporta `cancelar()` y callback de error para disparar **una sola vez** el fallback a carga completa con protección contra respuestas tardías (`fallbackPdfRef`).
6. **Reproducibilidad y CI (`.gitignore`, `.github/workflows/ci.yml`):** eliminado `/src-tauri/Cargo.lock` de `.gitignore` (pendiente generarlo y commitearlo en local) y añadido `cargo check --all-targets` + `node-version: 22` en CI.

### Acciones obligatorias en tu repositorio local (no ejecutables desde este entorno)
1. **Sincronizar `frontend/package-lock.json`:** ejecutar `cd frontend && npm install && npm ls @xmldom/xmldom && npm ci && npm run build && npm audit --omit=dev`. (En este entorno no hay acceso a internet ni `npm` con caché para regenerar el lockfile real.)
2. **Generar `Cargo.lock`, formatear y validar backend:** ejecutar `cd src-tauri && cargo fmt && cargo fmt --check && cargo check --all-targets && cargo clippy --all-targets -- -D warnings && cargo test`.
3. **Higiene del repositorio en GitHub:** archivar o retirar la copia duplicada `biblioteca-digital-endurecido-v5/` bajo `docs/archivo/v5-original/` para que exista una sola fuente de código activa.
4. **Pruebas pendientes:** PDFs de 51/100/300 MB con errores IPC/truncado, bibliotecas de 100/1.000/10.000 archivos, migraciones desde DB antiguas y lectores DOCX/CBZ/CBR tras sincronizar `@xmldom/xmldom`.

## v5.2 — Correcciones de ejecución real y optimizaciones (2026-12-20)

**Base:** `biblioteca-digital-endurecido-v5.1` (conservando `v5` y `v5.1` recuperables).

### Correcciones aplicadas
1. **DOCX (`frontend/package.json`, `frontend/src/components/Lector.tsx`):** `overrides["@xmldom/xmldom"]` revertido de `0.9.12` a `0.8.15`. `mammoth` llama a `DOMParser.parseFromString(...)` sin segundo argumento (`mimeType`), lo que en `0.9.x` rompía cualquier `.docx` con `TypeError: DOMParser.parseFromString: the provided mimeType "undefined" is not valid`. Además se pasa un slice seguro del `ArrayBuffer` (`bytes.buffer.slice(...)`) a `mammoth.convertToHtml`.
2. **Clippy limpio de fábrica (`src-tauri/src/importer/zip_exporter.rs`):** eliminado `mut` innecesario en `let archivo = zip.finish()?;`.
3. **Selector de archivos en Linux (`frontend/src/components/AddMenu.tsx`):** añadido filtro `"Todos los archivos"` (`extensions: ["*"]`) junto a `"Libros y documentos"` para evitar que portales XDG/KDE oculten `.cbz`/`.cbr` por mapeo MIME.
4. **Caché de regex en escaneo (`src-tauri/src/importer/escaneo.rs`):** las 6 expresiones regulares de `extraer_volumen`, `extraer_capitulo`, `limpiar_titulo_desde_archivo` y `limpiar_titulo_busqueda` ahora se compilan una sola vez con `OnceLock<Regex>` en vez de por cada archivo.
5. **Seguridad CBZ (`src-tauri/src/importer/comic.rs`):** `extraer_paginas_cbz` ahora aplica el mismo límite `MAX_BYTES_PAGINA` (64 MB) y lectura acotada `.take(MAX_BYTES_PAGINA + 1)` que `leer_pagina_cbz`.
6. **RAM y seguridad en `CACHE_RAR` (`src-tauri/src/commands/lectura.rs`):** se reemplazó `.unwrap()` por recuperación de poison (`unwrap_or_else(|e| e.into_inner())`) y se libera la caché RAR anterior cuando se abre un CBZ.
7. **Fuente única de extensiones (`src-tauri/src/watcher/mod.rs`, `src-tauri/src/telegram/mod.rs`):** ambos módulos ahora reutilizan `crate::importer::escaneo::EXTENSIONES_SOPORTADAS` (habilitando también `docx`, `txt`, `xlsx` y `xls` vía Telegram).
8. **Bundle del frontend (`frontend/vite.config.ts`):** `manualChunks` separa `pdf`, `epub`, `office` y `vendor` para evitar un único chunk de ~1.3 MB.

### Validación real ejecutada
- **v5.1 (en máquina local Linux):** `cargo fmt`, `cargo clippy --all-targets -- -D warnings` (PASS, 0 warnings tras quitar `mut`), `cargo test` (**69/69 PASS**), `npx tsc --noEmit` (PASS), `npx vite build` (PASS).
- **Lectores probados en GUI (v5.1):** **PDF** (336 págs., modo cascada, OK), **EPUB** (TOC y controles, OK), **TXT** (texto y controles, OK), **XLSX** (valores y filas con `read-excel-file`, OK; *limitación esperada:* sin colores, bordes ni celdas combinadas), **DOCX** (fallaba por `@xmldom/xmldom` `0.9.12` — corregido en v5.2).
- **Pendiente de volver a ejecutar en v5.2:** `npm install` en `frontend/` (para aplicar `@xmldom/xmldom@0.8.15` al `package-lock.json`), `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npx tsc --noEmit && npx vite build`, y prueba GUI de **DOCX**, **CBZ** y **CBR**.
- **Nota `npm audit`:** el aviso de `esbuild <= 0.24.2` (`GHSA-67mh-4wv8-2f99`) afecta solo al servidor de desarrollo de Vite (`vite dev`), no al bundle compilado de Tauri. No ejecutar `npm audit fix --force` sin planear la migración de Vite 5 a Vite 8.

## v5.1 — Auditoría técnica y correcciones críticas (2026-12-20)
- `reorganizacion.rs`: cierre de lote en `diario_movimientos`, `symlink_metadata`, compensación vía `StoragePort::mover`.
- `secretos.rs`: no sobrescribe `secret.key` corrupta o ilegible; creación atómica `create_new` (`0o600` en Unix).
- `renamer.rs`: regex cacheado con `OnceLock`, `symlink_metadata`, rechazo de enlaces colgantes o fuera de `base`.
- `zip_importer.rs` / `zip_exporter.rs`: temporales únicos con `create_new` + `sync_all`, validación de symlinks y nombres reservados de Windows, reconciliación explícita de duplicados.
- `jobs.rs`: preserva porcentaje al fallar/cancelar, no sobrescribe estados terminales, evita `.lock().unwrap()`, añade `limpiar_antiguos`.
- `db/queries.rs`: `COALESCE(archivos.titulo_capitulo, '')` en `buscar_fts`.
- `storage/integridad.rs`: `symlink_metadata`, etiquetas de papelera sin colisión, compensación ante fallo de inserción.
- `frontend/src/lib/tauri.ts`, `Reorganizar.tsx`, `Lector.tsx`: contratos alineados, aviso de cancelación y slice seguro de `ArrayBuffer` para `epub.js`.
- `README.md` y `CONTRIBUTING.md` actualizados al código real.

## Informe de validación (segunda pasada, 2026-11-07)

| Paso | Resultado |
|---|---|
| `cargo check --all-targets` (Tauri completo) | **PASS** (tras corregir el fallo 1 de abajo) |
| `cargo test` | **PASS 45/45** (tras corregir el fallo 2) |
| `cargo clippy --all-targets -- -D warnings` | **PASS** |
| `cargo fmt --check` | **PASS** |
| `tsc` + `vite build` | **PASS** |
| `npm audit --omit=dev` | **PARCIAL**: queda solo `xlsx` (se resuelve con el tarball oficial, ver abajo) |
| `npm ci` | **FAIL hasta que corras `npm install`** (ver abajo) |
| Pruebas funcionales con archivos reales, carga 100/1.000/10.000, RAM con PDF/CBZ grandes, instalación limpia, sync entre dos equipos | **NO EJECUTADAS** (requieren tu máquina y datos reales) |

### Fallos encontrados en la validación y corregidos
1. **`cargo check`/CI no compilaban**: faltaba la feature `protocol-asset` de Tauri en `Cargo.toml` (`cargo tauri build` la añadía solo, por eso no se notaba).
2. **Bug TTS preexistente** (prueba rota): el regex del sanitizador había perdido las comillas tipográficas `“ ” ‘ ’` y se leían en voz alta. Corregido con escapes Unicode.
3. **Sin `busy_timeout` en SQLite**: dos escrituras simultáneas (watcher + comando) fallaban al instante con `SQLITE_BUSY`. Añadido `busy_timeout=8000` y transacciones `IMMEDIATE`; la prueba de concurrencia falla 3/3 sin el arreglo y pasa con él.
4. **Permisos Tauri demasiado amplios**: `opener:allow-open-path` permitía al frontend abrir cualquier ruta (con XSS, ejecutar binarios). Ahora `abrir_archivo`/`revelar_archivo` son comandos del backend que solo aceptan archivos registrados; `openUrl` solo admite http(s).
5. **`@xmldom/xmldom` vulnerable** (vía epubjs, lector EPUB): forzado a 0.8.15 con `overrides`.
6. **Telegram sin control de remitente**: nueva lista de chats autorizados (vacía = el bot ignora todo; el último chat rechazado se puede autorizar desde Configuración) y tope de 200 MB por documento.
7. **Reorganización interrumpida por cierre forzado**: diario persistente (`diario_movimientos`, migración 6) y recuperación al arrancar; limpieza de temporales `.importando.tmp`. Prueba incluida.

### Lo que debes hacer tú (no pude desde este entorno)
- `cd frontend && npm install` con internet: descarga SheetJS 0.20.3 de cdn.sheetjs.com y actualiza `package-lock.json`. Hasta entonces `npm ci` falla (package.json y lock no coinciden). Después: `npm audit --omit=dev` debería quedar limpio. Haz commit del lock.
- Pruebas funcionales de la tabla anterior con archivos reales.

## Fase 1 — Seguridad
- **DOCX:** el HTML de mammoth ahora pasa por DOMPurify (sin scripts, handlers, iframes ni protocolos `javascript:`); los enlaces del documento no navegan la WebView. (`Lector.tsx`)
- **CSP:** `"csp": null` sustituido por una política restrictiva. *Riesgo:* si algo deja de cargar (EPUB, portadas remotas), el ajuste va en `tauri.conf.json`.
- **XLSX:** dependencia movida a SheetJS 0.20.3 (parchea CVE-2023-30533 y CVE-2024-22363); mientras tanto el lector rechaza hojas > 25 MB y desactiva fórmulas/HTML de celdas.
- **Rutas arbitrarias:** `leer_archivo_bytes` y `leer_paginas_comic` solo aceptan rutas registradas en `archivos.ruta_local`, exigen archivo regular y limitan a 300 MB.
- **Reorganización:** `validar_plantilla` rechaza `..`, rutas absolutas, `\`-escapes y unidades (`C:`); `destino_dentro_de_base` comprueba (con enlaces simbólicos) que el destino quede dentro de la carpeta base, en la vista previa y otra vez justo antes de mover; nunca se sobrescribe un archivo existente; `sanitizar_nombre("..")` ya no devuelve vacío.
- **ZIP:** límites de entradas, tamaño por archivo/total, ratio de compresión y manifiesto; extracción en streaming a temporal con SHA-256 verificado contra el manifiesto; entrada ausente o hash distinto → no se crea registro; destino existente con otro contenido → nombre libre `(2)`; limpieza de archivos extraídos si falla la transacción.

## Fase 2 — Integridad de datos
- **Migraciones versionadas** (`schema_migrations`, cada una en transacción, con `foreign_keys` apagadas durante la migración).
- **FTS5:** reconstrucción (`rebuild`) de los tres índices tras recrear tablas. Prueba incluida.
- **Reorganización:** compensación de movimientos si falla la BD o el `commit` (se devuelven los archivos).
- **Exportación:** archivos inexistentes ya no se listan en el manifiesto; copia en streaming.

## Fase 3 — Sincronización y watcher
- Renombrados/movimientos detectados por hash (conservan progreso y vínculos) — `importer/renombrados.rs`.
- Espera de tamaño estable antes de indexar; solo archivos regulares.
- `watcher-archivo-eliminado` y `watcher-archivo-renombrado` ahora los escucha `App.tsx` (aviso + refresco).
- Sync de progreso: campo `version`, escritura atómica (temporal + rename), validación de entradas remotas y tope de tamaño.
- Cierre seguro: `preventDefault()` + sync con tope de 5 s + `destroy()` (permiso `core:window:allow-destroy` añadido).

## Fase 4 — Lectura y metadatos
- Nuevo comando `registrar_progreso_con_total` (total + progreso en una transacción): corrige la carrera TXT/DOCX.
- EPUB: progreso 0–100 por `locations` de epub.js con total 100 (antes nunca llegaba a TERMINADO). *No probado con EPUB reales.*
- Metadatos: los autores del proveedor ahora se vinculan a la obra; timeouts de 5 s/10 s por petición y 12 s por proveedor.
- Descarga de voz Piper con timeout.

## Fase 5 — Calidad y documentación
- CI en `.github/workflows/ci.yml` (build frontend, `npm audit`, `cargo clippy`, `cargo test`).
- README corregido (watcher, exportación ≠ respaldo, duplicados).
- Suite Rust: 45 pruebas (ZIP, renamer, migraciones, renombrados, sync, concurrencia, diario de recuperación, Telegram).

## Tercera pasada (2026-11-08): pendientes y fase 0.9 inicial

Verificación: `cargo fmt --check`, `clippy --all-targets -D warnings` y `tsc`/`vite build` **PASS**; **49/49** pruebas Rust. Sigue sin ejecutarse la app con archivos reales (ver "Lo que debes hacer tú").

- **Token de Telegram cifrado** (AES-256-GCM, `secretos.rs`): la clave vive en `secret.key` (0600) fuera de la base SQLite; los tokens guardados en texto plano se migran solos al arrancar. Protege contra copiar/respaldar solo el `.db`; **no** contra malware con acceso a todo tu directorio de datos (eso exigiría el almacén de credenciales del SO).
- **Errores por proveedor de metadatos**: el backend devuelve resultados + errores; el Inspector distingue "sin conexión", "sin resultados" y "algunos proveedores fallaron".
- **Cómics bajo demanda**: `listar_paginas_comic` + `leer_pagina_comic` (CBZ por acceso aleatorio al zip, límite 64 MB por imagen). El lector guarda solo nombres y una caché de ~16 páginas con precarga de la siguiente. Los RAR reales siguen extrayéndose completos (una vez, en caché del backend). *Sin medir RAM real ni probar en cómics grandes.*
- **Pruebas de recuperación de sync**: JSON truncado, temporal huérfano y sincronización entre dos dispositivos.
- **Fase 0.9, paso 1**: `commands.rs` (1.500 líneas) dividido en `commands/{biblioteca, lectura, metadatos, reorganizacion, sincronizacion, telegram, tts}.rs` + `mod.rs` (estado y utilidades compartidas), sin cambio de comportamiento; la API hacia el frontend es idéntica.

## Cuarta pasada (2026-11-08): Storage Engine (fase 0.9, paso 2)

Verificación: `cargo fmt --check`, `clippy -D warnings`, `tsc`/`vite build` **PASS**; **54/54** pruebas Rust. UI nueva sin probar en ejecución.

- **Módulo `storage/`**: trait `StoragePort` + `FsStorage` (hash, verificar, mover sin sobrescribir con copia verificada entre discos, enviar a papelera). Permite sustituir el backend o usar dobles en pruebas.
- **Identidad por contenido**: `relocalizar_faltantes` reencuentra por tamaño + SHA-256 los archivos movidos o renombrados fuera de la app, buscando en las carpetas vigiladas (solo hashea candidatos del mismo tamaño).
- **Verificación de integridad**: rápida (existencia + tamaño) o a fondo (SHA-256); informe de faltantes/modificados.
- **Papelera recuperable** (migración 7): "eliminar del disco" ya no es `remove_file` irreversible. Ahora se borra primero el registro y después el archivo va a la papelera de la app (`<datos>/papelera`); si algo falla queda el archivo sin indexar, nunca un registro huérfano. Restaurar devuelve el archivo a su ruta y lo reindexa; "borrar para siempre" pide confirmación.
- **UI**: panel "Integridad y papelera" en Configuración (verificar, buscar movidos, restaurar, vaciar).
- Orden de migraciones corregido (6 antes que 7).

*Limitaciones:* restaurar reindexa con la jerarquía de carpetas (Autor/Obra) y no recupera etiquetas ni progreso del registro borrado; la papelera copia el archivo si la biblioteca está en otro disco (lento en archivos enormes); `reorganizacion` y `watcher` aún no usan `StoragePort` (siguen con su propio código de movimiento).

## Quinta pasada (2026-12-15/16): cierre de pendientes

Verificación de esta pasada: `cargo fmt --check`, `clippy --all-targets -D warnings`, `tsc`/`vite build` **PASS**; **65/65** pruebas Rust; `npm audit --omit=dev` **0 vulnerabilidades**; `npm ci` funciona. Sigue sin probarse la app en ejecución real (sin entorno gráfico aquí).

- **SheetJS resuelto de verdad**: `cdn.sheetjs.com` sigue bloqueado desde aquí y el repositorio de GitHub de SheetJS se congeló en 0.18.12 (último commit: "exit stage left" — dejaron de publicar código abierto desde esa versión). En vez de seguir dependiendo de un CDN externo inalcanzable, se reemplazó la librería del lector de Excel por `read-excel-file` (mantenida, en el registro de npm, dependencias mínimas). Resultado: `npm audit` queda en **0 vulnerabilidades** sin ningún override necesario para xlsx, y el bundle del frontend bajó de 1.80 MB a 1.32 MB.
- **TOCTOU en movimiento de archivos**: se usa `symlink_metadata` en vez de `exists()` (no se deja engañar por un enlace colgante), y la copia entre discos distintos reclama el destino de forma atómica (`create_new`) antes de escribir nada — cierra la ventana de carrera para operaciones concurrentes de la propia app. El camino normal de `rename` en el mismo disco conserva una ventana diminuta e inevitable con Rust estándar de forma portable (documentado como riesgo residual, no reclamado como eliminado). Esta lógica, que antes vivía duplicada en `renamer.rs`, ahora vive una sola vez en `StoragePort::mover`.
- **Pruebas de rutas estilo Windows**: UNC, unidades (`C:\`), nombres reservados (CON/PRN/NUL/COM1-9/LPT1-9) y nombres terminados en punto o espacio.
- **PDF por bloques**: nuevos comandos `tamano_archivo` y `leer_rango_archivo` (lectura parcial con `seek`, sin cargar el archivo completo). El lector usa `PDFDataRangeTransport` de pdf.js (API soportada oficialmente por `react-pdf`, confirmada en sus propios tipos) para PDFs mayores a 50 MB; por debajo de ese umbral se mantiene el camino de siempre, sin cambios. Si la carga por rangos falla, el lector reintenta automáticamente con el archivo completo. *Esta integración del lado del navegador no se pudo probar visualmente (sin entorno gráfico aquí); la lectura parcial en sí (backend) tiene pruebas exactas de límites.*
- **Eventos internos** (`eventos.rs`): catálogo único de los eventos que la app emite al frontend, con los mismos nombres de string que ya existían (`watcher-*`, `telegram-*`) — cero cambios de compatibilidad para el frontend. Se añadieron eventos nuevos para el progreso de trabajos.
- **JobManager persistente** (`jobs.rs`, migración 8/`trabajos`): operaciones largas (importar una carpeta, reorganizar) se registran como un trabajo con progreso y estado, recuperable tras un cierre inesperado (un trabajo que quedó "en progreso" se marca fallido al arrancar, igual que el diario de movimientos). La reorganización tiene cancelación cooperativa real y probada: cancelar detiene el inicio de nuevos movimientos sin deshacer los ya hechos. Panel nuevo "Tareas en segundo plano" en la UI.
  - *Alcance:* solo escaneo/importación de carpetas y reorganización manual pasan por el JobManager; la importación/exportación ZIP y la ingesta por Telegram no se tocaron (ya tenían su propia atomicidad, y envolverlas no aportaba lo mismo sin más riesgo).
  - *Progreso granular:* real y probado para reorganización (por archivo); el escaneo de carpetas reporta solo inicio/fin (0% → 100%), no un contador por archivo, porque eso exigía tocar el núcleo de `escanear_carpeta` con más riesgo del que parecía razonable sin poder ejecutar la app.

## Pendiente
- **PDF**: la lectura por rangos del lado del navegador no se verificó abriendo un PDF real en la app — antes de confiar en archivos grandes, probarlo a mano.
- **TOCTOU**: mitigado en el camino de copia entre discos; el camino normal (mismo disco) conserva una ventana residual pequeña e inevitable con Rust estándar de forma portable.
- Progreso granular por archivo en el escaneo de carpetas (hoy es solo 0%→100%).
- Importación/exportación ZIP y Telegram sin pasar por el JobManager.
- Capa de dominio con repositorios (la separación que proponía la "Biblioteca Digital 1.0" original): no se tocó; el proyecto ya tiene Storage Engine, JobManager y eventos, que eran las piezas con mejor relación valor/riesgo.
- Pruebas de recuperación de miniaturas; pruebas de integración de extremo a extremo (UI); validación con uso real y datos reales.
