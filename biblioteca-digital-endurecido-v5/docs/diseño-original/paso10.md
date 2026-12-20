Describe la distribución de interfaz recomendada (UI/UX) para un organizador de biblioteca digital jerárquico.

Para un organizador de biblioteca digital con soporte masivo y jerárquico, la distribución de interfaz recomendada sigue el **patrón de 3 paneles (Master-Detail con Explorador Jerárquico)**, utilizado en herramientas profesionales de gestión de activos.

---

### Esquema Visual de la Interfaz (Wireframe Desktop)

```text
+---------------------------------------------------------------------------------------------------+
| [≡]  [ Búsqueda Omnibox FTS5...                  🔍 ]   [+ Añadir Archivos/Carpetas]  [Sync: 🟢 ON]  |
+---------------------+-----------------------------------------------+-----------------------------+
| NAVEGACIÓN Y ÁRBOL  | CONTENIDO PRINCIPAL                           | INSPECTOR DE METADATOS      |
|                     | [ ▦ Grid | ☰ Lista | 🌳 Árbol ]  Filtro: [Todos ▾]| (Colapsable / Lateral)      |
| 📌 VISTAS RÁPIDAS   |                                               |                             |
|  • 📖 Leyendo (8)   | +-----------------+    +-----------------+    |   +---------------------+   |
|  • 🆕 No leídos     | | [ PORTADA ]     |    | [ PORTADA ]     |    |   |                     |   |
|  • ✅ Terminados    | |                 |    |                 |    |   |   PORTADA EN ALTA   |   |
|                     | | Otome Game Sekai|    | Mi Villano...   |    |   |     RESOLUCIÓN      |   |
| 📂 JERARQUÍA        | | LN • Vol. 1-5   |    | Web Novel • Cap |    |   |                     |   |
|  ▼ Autor A          | | [██████░░░] 65% |    | [█████████] 100%|    |   +---------------------+   |
|    ► Obra 1         | +-----------------+    +-----------------+    |                             |
|    ▼ Obra 2         | +-----------------+    +-----------------+    |  Otome Game wa Sekai...     |
|      • Vol 01.epub  | | [ PORTADA ]     |    | [ PORTADA ]     |    |  Autor: Yumu Mishima        |
|      • Vol 02.epub  | |                 |    |                 |    |  Tipo: Light Novel          |
|  ► Autor B          | | Paper IA.pdf    |    | Jujutsu Kaisen  |    |  Estado: 🟡 En Emisión      |
|                     | | Académico       |    | Manga • Cap 240 |    |                             |
| 🏷️ ETIQUETAS        | | [░░░░░░░░░] 0%  |    | [███░░░░░░] 30% |    |  📝 SINOPSIS:               |
|  • Fantasía (42)    | +-----------------+    +-----------------+    |  Leon, un ex-oficinista...  |
|  • Universidad (15) |                                               |                             |
|                     | Acciones Masivas: [Seleccionar Todos] [Editar]|  [ 🌐 Actualizar de API ]   |
| ⚙️ CONFIGURACIÓN    |                                               |  [ 📂 Abrir carpeta local ] |
+---------------------+-----------------------------------------------+-----------------------------+
| 🟢 Monitoreando carpeta: C:/MiBiblioteca | 1,420 archivos indexados | SQLite 2.4 MB | Sync: En espera  |
+---------------------------------------------------------------------------------------------------+

```

---

### Descripción Detallada de Módulos (UI/UX)

#### 1. Barra Superior (Header & Omnibox)

* **Barra de Búsqueda Omnibox (FTS5):** Permite escribir términos como `"mishima otome"`, `"estado:leyendo"` o `"autor:Gege"`. Muestra autocompletado instantáneo desplegable con resaltado de palabras clave.
* **Botonera de Acción Rápida:** Botón masivo para importar carpetas/archivos y selector *Toggle* para activar o desactivar la **Sincronización Física** de carpetas en vivo.

#### 2. Panel Izquierdo: Navegación y Árbol Jerárquico

* **Sección de Filtros Rápidos:** Accesos directos según el `estado_lectura` (*Leyendo*, *No leído*, *Terminado*).
* **Árbol Jerárquico Desplegable:** Estructura anidada `Autor ➔ Obra / Saga ➔ Volúmenes / Capítulos`. Hacer clic en un Autor filtra inmediatamente todas sus obras en la pantalla central.
* **Arrastrar y Soltar (Drag & Drop UX):** Si arrastras un archivo huérfano dentro del árbol sobre un "Autor X", el software reasigna la relación en la base de datos y reorganiza la carpeta en disco automáticamente (si la sincronización física está activa).

#### 3. Área Central: Galería / Lista de Contenidos

* **Conmutador de Vistas:**
* **Vista de Rejilla (Grid/Cards):** Muestra la portada del libro, el tipo (*Manga*, *Light Novel*, *PDF*), una **barra de progreso visual** en la parte inferior de la tarjeta y un badge de estado de emisión (*En Emisión*, *Hiatus*, *Finalizado*).
* **Vista de Lista/Tabla:** Estructura detallada para edición masiva (muestra columnas de tamaño, fecha de publicación, formato, hash, etc.).


* **Barra de Acciones Masivas:** Aparece flotando al seleccionar varios archivos mediante `Ctrl + Clic` o `Shift + Clic`. Permite marcar múltiples obras como *Terminadas*, cambiar autor en lote o descargar metadatos masivamente.

#### 4. Panel Derecho: Inspector de Metadatos y Acciones

Este panel se actualiza en tiempo real al seleccionar cualquier obra o capítulo:

* **Vista Previa:** Portada en alta resolución e información extendida (Sinopsis, Fecha de inicio/fin, Ilustradores, Editorial/Journal).
* **Gestión de Metadatos:**
* Boton **"🌐 Obtener de Internet"**: Abre un selector visual para elegir coincidencias de MangaDex, AniList o CrossRef si el nombre automático no coincide exactamente.
* Indicador de estado de emisión para saber si la obra sigue publicándose o concluyó.


* **Acciones Directas:**
* Boton **"📖 Leer Ahora"**: Abre el lector integrado o ejecuta el lector externo por defecto del sistema (ej. SumatraPDF, Thorium).
* Boton **"📁 Ver en el Explorador"**: Abre la carpeta exacta en Windows Explorer / macOS Finder.
* Boton **"📦 Exportar a ZIP"**: Genera el archivo comprimido ejecutable con el manifiesto `metadata.json`.



#### 5. Barra de Estado Inferior

* Muestra el estado del **File Watcher en tiempo real** (*🟢 Monitoreando carpeta / 🟡 Indexando nuevos archivos / 🔴 Sin conexión*).
* Muestra el recuento global de la biblioteca (*archivos indexados, espacio total ocupado*).
