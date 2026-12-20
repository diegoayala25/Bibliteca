Resume la arquitectura general del sistema agrupando la UI, base de datos, file watcher, scrapers e importador/exportador.

La arquitectura general del organizador de biblioteca digital está diseñada bajo el patrón **Local-First / Offline-First**, utilizando **Tauri (Rust)** como motor de alto rendimiento en el sistema operativo y **React / Vue** como capa de presentación.

---

### Diagrama de Arquitectura del Sistema

```text
┌─────────────────────────────────────────────────────────────────────────────────┐
│                           CAPA DE PRESENTACIÓN (UI)                             │
│                     [ React / Vue + TypeScript + Tailwind ]                     │
│  • Layout de 3 Paneles (Árbol - Galería - Inspector)                            │
│  • Visores Integrados (EPUB vía epub.js / PDF vía pdf.js)                        │
│  • Reproductor TTS Karaoke (Resaltado en vivo + Controles de velocidad)         │
└──────────────────────────────────────┬──────────────────────────────────────────┘
                                       │ IPC (Invoke / Event Stream)
┌──────────────────────────────────────▼──────────────────────────────────────────┐
│                          BACKEND RUST (Tauri Core)                              │
│                                                                                 │
│  ┌─────────────────────────┐  ┌────────────────────────┐  ┌──────────────────┐  │
│  │     FILE WATCHER        │  │   MOTOR SCRAPERS API   │  │   MOTOR TTS      │  │
│  │   (Hilo notify-rs)      │  │ (AniList / MangaDex)   │  │ (Piper Neural)   │  │
│  └────────────┬────────────┘  └───────────┬────────────┘  └────────┬─────────┘  │
│               │                           │                        │            │
│  ┌────────────▼────────────┐  ┌───────────▼────────────┐  ┌────────▼─────────┐  │
│  │ Importador/Exportador   │  │ DTO Metadatos          │  │ Sanitizador      │  │
│  │ (Hash SHA256/ZIP)       │  │ Unificados             │  │ Regex Anti-Signos│  │
│  └────────────┬────────────┘  └───────────┬────────────┘  └────────┬─────────┘  │
└───────────────┼───────────────────────────┼────────────────────────┼────────────┘
                │                           │                        │
┌───────────────▼───────────────────────────▼────────────────────────▼────────────┐
│                        ALMACENAMIENTO Y PERSISTENCIA                            │
│                                                                                 │
│   ┌───────────────────────────────────┐     ┌───────────────────────────────┐   │
│   │   Base de Datos SQLite (WAL Mode) │     │  Sistema de Archivos Local    │   │
│   │   • Integridad Referencial        │     │  • PDF, EPUB, CBZ, Portadas   │   │
│   │   • Búsqueda FTS5 (Búsqueda rápida)│    │  • Modelos de Voz ONNX        │   │
│   │   • Triggers Automatizados        │     │  • Exportaciones (.zip)       │   │
│   └───────────────────────────────────┘     └───────────────────────────────┘   │
└─────────────────────────────────────────────────────────────────────────────────┘

```

---

### Desglose de Módulos Generales

#### 1. Capa de Interfaz de Usuario (UI / Frontend)

* **Layout de 3 Paneles:** Panel izquierdo con árbol jerárquico (`Autor ➔ Obra ➔ Capítulo`), panel central con selector de vista (Grid/Lista) y panel derecho con inspector de metadatos.
* **Visores Web Integrados:**
* *EPUB Reader:* Renderizado dinámico con navegación basada en **CFI** para conservar la posición exacta independientemente de la resolución o tamaño de fuente.
* *PDF Reader:* Renderizado por número de página absoluto.


* **Reproductor TTS Inteligente:** Interfaz flotante con barra de velocidad ($0.5x \dots 2.0x$), botones de navegación y resaltado en pantalla de la oración en lectura activa mediante eventos en tiempo real.

#### 2. Base de Datos (SQLite + FTS5)

* **Esquema Relacional Estricto:** Tablas normativizadas para autores, obras, volúmenes/capítulos, archivos físicos, etiquetas (relación $N:M$) y metadatos externos.
* **Índice de Búsqueda FTS5:** Motor de búsqueda de texto completo que indexa títulos, autores y sinopsis para responder consultas en milisegundos.
* **Triggers de Automatización:** Actualizan automáticamente el campo `estado_lectura` (`NO_LEIDO` ➔ `LEYENDO` ➔ `TERMINADO`) al actualizar la página actual o el CFI en la base de datos.

#### 3. Sincronizador y Monitoreo Físico (File Watcher)

* **Hilo de Monitoreo (`notify-rs`):** Monitorea carpetas locales en segundo plano para registrar automáticamente archivos nuevos, renombrados o eliminados.
* **Detección de Duplicados:** Calcula un **Hash SHA-256** por archivo para evitar indexar o almacenar copias idénticas.
* **Manejo de Operaciones Físicas:** Al arrastrar un archivo dentro del árbol jerárquico de la UI, el backend actualiza la relación en SQLite y, opcionalmente, mueve la carpeta física en disco.

#### 4. Buscador y Agregador de Metadatos (Scrapers)

* **Ejecución Concurrente:** Búsqueda en paralelo mediante `tokio::join!` en APIs públicas:
* *AniList:* Cliente GraphQL para mangas y novelas ligeras.
* *MangaDex:* Cliente REST API para portadas y volúmenes.


* **Normalización DTO:** Mapea las respuestas heterogeneous de internet hacia una estructura unificada (`MetadatosUnificados`).
* **Persistencia Local de Portadas:** Descarga y guarda las imágenes en el almacenamiento local para uso offline.

#### 5. Motor de Síntesis de Voz (TTS Offline & Sanitizador)

* **Motor Piper TTS (Neural ONNX):** Corre localmente en el backend sin depender de servidores o conexión a internet, generando audio natural en español.
* **Sanitizador y Filtro de Texto (Regex):** Preprocesa los bloques de texto antes de enviarlos a la síntesis vocal:
* Elimina símbolos de formato (`*`, `_`, `#`).
* Convierte comillas dobles o repetidas (`""`) en micro-pausas sin pronunciar su nombre.
* Filtra citas o notas al pie (`[1]`, `[nota]`) y reconstruye palabras divididas por saltos de línea en PDFs.



#### 6. Importador / Exportador

* **Extracción de Metadatos Internos:** Extrae metadatos embebidos en archivos `.epub` y `.pdf` durante la primera indexación.
* **Exportación Portable:** Empaqueta obras completas con sus capítulos, portadas y manifiesto de metadatos `metadata.json` en un contenedor `.zip` listo para migrar.
