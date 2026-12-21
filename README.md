# Biblioteca Digital

Organizador de escritorio **local-first** para PDFs, EPUBs, manga/manhwa
(CBZ/CBR), light novels, web novels, Excel y documentos académicos. Corre
100% en tu máquina — tu biblioteca y tus datos de lectura nunca salen de tu
disco salvo que vos elijas exportarlos o conectar una fuente externa
(metadatos, Telegram).

Construido con **Tauri 2** (backend en Rust) + **React/TypeScript**.

> Este proyecto nació como un ejercicio de desarrollo iterativo con IA y
> ahora se libera como código abierto para que cualquiera lo corra
> localmente y lo siga mejorando. Ver [`docs/diseño-original/`](docs/diseño-original)
> para el diseño con el que arrancó todo.

## Funciones

- **Jerarquía Autor → Obra → Archivo**, con autocompletado de autores y
  vinculación de autores sin distinguir mayúsculas al editar o importar
  (el escaneo de carpetas aún compara nombres de autor con mayúsculas).
- **Lectores integrados**: PDF, EPUB, CBZ/CBR, DOCX, TXT y XLSX (cada hoja
  de Excel cuenta como una "página" para el progreso de lectura). Modos
  página / doble página / cascada (virtualizado, soporta archivos largos
  sin consumir memoria de más), zoom con ajuste automático.
- **Metadatos automáticos** desde 6 fuentes en paralelo: MangaDex, AniList,
  Google Books, Open Library, Jikan (MyAnimeList) y CrossRef (papers
  académicos) — más edición manual con autocompletado cuando ninguna
  fuente tiene el dato.
- **Etiquetas** propias, filtros combinables (tipo, estado de publicación,
  etiquetas, estado de lectura) y búsqueda de texto completo (FTS5,
  incluye sinopsis y nombres de capítulo).
- **Lectura en voz alta (TTS)** con motor nativo del sistema operativo
  (no depende del navegador embebido, que en algunos WebViews de Linux ni
  siquiera tiene la Web Speech API): prioriza Piper (neuronal, opcional,
  con descarga de voz en español con un clic) → pico2wave → espeak-ng.
  Selector de idioma (para no forzar pronunciación española sobre texto
  en inglés).
- **Bot de Telegram propio**: reenviale un archivo a tu bot y aparece
  solo en tu biblioteca, con la descripción del mensaje como sinopsis
  inicial.
- **Reorganización masiva** por plantilla (`{tipo}/{autor}/{obra}`) con
  vista previa antes de mover nada.
- **Exportar/Importar** una selección o toda la biblioteca a un `.zip`
  portable (archivos + manifiesto con autores, etiquetas y progreso de
  lectura, verificado con SHA-256). NO es un respaldo completo: no incluye
  la base SQLite, la configuración, las carpetas vigiladas ni las portadas.
- Portadas autogeneradas (primera página / portada embebida del EPUB).

## Stack

| Capa | Tecnología |
|---|---|
| UI | React + TypeScript, layout de 3 paneles (árbol / galería / inspector) |
| Visores | `react-pdf` (PDF), `epub.js` (EPUB), `mammoth` + `dompurify` (DOCX), `read-excel-file` (Excel) |
| Backend | Rust + Tauri 2 (IPC vía `invoke`/eventos) |
| Base de datos | SQLite (WAL, FTS5, triggers), pool `r2d2` |
| TTS | Motor nativo del SO (Piper / pico2wave / speech-dispatcher / espeak-ng / `say` / System.Speech) |
| Metadatos | MangaDex, AniList, Google Books, Open Library, Jikan, CrossRef |

## Estructura

```
biblioteca-digital/
├── src-tauri/                  # Backend Rust
│   ├── migrations/0001_init.sql
│   └── src/
│       ├── db/                 # Conexión, PRAGMAs, consultas, migraciones de compatibilidad
│       ├── importer/           # Escaneo, renombrado, reorganización, comics, export/import ZIP
│       ├── scrapers/           # Proveedores de metadatos (patrón Strategy)
│       ├── telegram/           # Bot de Telegram (long-polling, Bot API oficial)
│       ├── tts/                # Sanitizador de texto + motor de voz nativo
│       ├── commands/           # Comandos Tauri agrupados por dominio
│       ├── storage/            # StoragePort, integridad SHA-256, papelera, lectura por rangos
│       ├── jobs.rs             # JobManager persistente y cancelación cooperativa
│       ├── eventos.rs          # Catálogo único de eventos hacia el frontend
│       ├── secretos.rs         # Cifrado AES-256-GCM de secretos
│       ├── sync_progreso.rs    # Sincronización liviana de progreso entre dispositivos
│       └── watcher/            # Vigilancia de carpetas en vivo
└── frontend/
    └── src/
        ├── components/         # Lector, Inspector, Sidebar, Configuración, etc.
        └── lib/tauri.ts        # Wrappers tipados de invoke()
```

## Requisitos

- **Rust** 1.85+ (necesita soporte de `edition2024` por dependencias
  transitivas — un Rust más viejo instalado vía el gestor de paquetes de
  tu distro puede no alcanzar; instalar vía [rustup.rs](https://rustup.rs)
  para tener siempre una versión reciente).
- **Node.js** 18+ y npm.
- **Tauri CLI**: `cargo install tauri-cli --version "^2.0.0"`.

### Dependencias de sistema (Linux)

Debian/Ubuntu:
```bash
sudo apt install libgtk-3-dev libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev
```
Fedora: `sudo dnf install gtk3-devel webkit2gtk4.1-devel libappindicator-gtk3-devel librsvg2-devel`
Arch: `sudo pacman -S gtk3 webkit2gtk-4.1 libappindicator-gtk3 librsvg`

### Opcional: mejor calidad de voz (TTS)

Sin nada instalado, el TTS cae a `espeak-ng` (robótico pero siempre
funciona si está). Para algo mejor:
- **pico2wave** (más natural, sin configuración): `sudo apt install libttspico-utils` (Debian/Ubuntu) — buscá el paquete equivalente en tu distro.
- **Piper** (voz neuronal, la mejor calidad): `pip install piper-tts`, después "Descargar voz en español" desde Configuración dentro de la app.

## Desarrollo

```bash
# Backend + frontend en modo desarrollo
cd frontend && npm install
cd ../src-tauri && cargo tauri dev

# Build de producción (genera instaladores nsis/msi/dmg/appimage/deb/rpm)
cargo tauri build

# Tests del backend
cd src-tauri && cargo test
```

## Contribuir

Los issues y PRs son bienvenidos — ver [`CONTRIBUTING.md`](CONTRIBUTING.md).

## Roadmap / pendientes conocidos

- Watcher en vivo: ya se arranca desde `lib.rs`, detecta renombrados por
  hash, espera a que los archivos terminen de copiarse y avisa de
  eliminaciones. Pendiente: lista de eliminaciones con acción de limpieza.
- Ya implementados (pendientes de validación en ejecución real con archivos
  y entorno gráfico): token de Telegram cifrado con AES-256-GCM y lista de
  chats autorizados, errores por proveedor de metadatos en la UI, lectura de
  cómics CBZ bajo demanda, lectura de PDF por rangos (`PDFDataRangeTransport`,
  >50 MB), Storage Engine con papelera recuperable y JobManager persistente.
- Pendientes reales: validación visual de PDF por rangos en WebView,
  progreso granular por archivo en el escaneo de carpetas, respaldo integral
  consistente con WAL, pruebas de integración de watcher/UI y medición de RAM
  con bibliotecas de 100 / 1.000 / 10.000 archivos.
- Port a Android/iOS (Tauri 2 lo soporta, pero el TTS nativo por
  subprocesos, el escaneo de carpetas estilo escritorio, y la interfaz
  con barra de título propia necesitan una revisión específica para
  mobile antes de portarlo).
- Firma de código para distribución en macOS/Windows sin advertencias
  de Gatekeeper/SmartScreen (requiere una cuenta de desarrollador de
  Apple y un certificado de firma de Windows — fuera del alcance de lo
  que un repo open source puede resolver por sí solo).

## Licencia

[MIT](LICENSE) — usalo, modificalo, distribuilo, lo que quieras.

## Estructura del backend (`src-tauri/src`)

- `commands/` — comandos Tauri por dominio (`biblioteca`, `lectura`, `metadatos`, `reorganizacion`, `sincronizacion`, `telegram`, `tts`); `mod.rs` guarda `AppState` y utilidades compartidas.
- `db/` — SQLite, migraciones versionadas (`schema_migrations`) y consultas.
- `importer/` — escaneo, ZIP, renombrado/reorganización, diario de recuperación, lectura de cómics.
- `storage/` — Storage Engine (`StoragePort`), integridad por hash, papelera recuperable y lectura por rangos (`rango.rs`, para el lector de PDF).
- `jobs.rs` — trabajos en segundo plano persistidos (importación, reorganización): progreso, cancelación cooperativa y recuperación tras un cierre inesperado.
- `eventos.rs` — catálogo único de eventos que la app emite al frontend.
- `scrapers/`, `telegram/`, `tts/`, `watcher/`, `sync_progreso.rs`, `secretos.rs`.
