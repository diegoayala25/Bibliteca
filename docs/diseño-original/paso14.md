Diseña el esquema DDL completo de SQLite para este organizador de biblioteca digital (obras, volúmenes, metadatos, tags y progreso).

Este esquema DDL para **SQLite** está diseñado para garantizar la integridad referencial, optimizar la búsqueda de texto completo con **FTS5** y automatizar los estados de lectura mediante **triggers**.

```sql
PRAGMA foreign_keys = ON;

-- -----------------------------------------------------
-- 1. TABLA: autores
-- -----------------------------------------------------
CREATE TABLE IF NOT EXISTS autores (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    nombre TEXT NOT NULL UNIQUE,
    alias TEXT,
    notas TEXT,
    fecha_creacion DATETIME DEFAULT CURRENT_TIMESTAMP
);

-- -----------------------------------------------------
-- 2. TABLA: obras (Manga, Novelas Ligeras, PDFs)
-- -----------------------------------------------------
CREATE TABLE IF NOT EXISTS obras (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    autor_id INTEGER,
    titulo TEXT NOT NULL,
    titulo_original TEXT,
    tipo TEXT NOT NULL CHECK(tipo IN ('LIGHT_NOVEL', 'MANGA', 'WEB_NOVEL', 'PDF_ACADEMICO', 'LIBRO')),
    estado_emision TEXT DEFAULT 'DESCONOCIDO' CHECK(estado_emision IN ('EN_EMISION', 'FINALIZADO', 'HIATUS', 'CANCELADO', 'DESCONOCIDO')),
    sinopsis TEXT,
    editorial TEXT,
    anio_inicio INTEGER,
    portada_local_path TEXT,
    fecha_creacion DATETIME DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (autor_id) REFERENCES autores(id) ON DELETE SET NULL
);

-- -----------------------------------------------------
-- 3. TABLA: volumenes_capitulos (Estructura Jerárquica)
-- -----------------------------------------------------
CREATE TABLE IF NOT EXISTS volumenes_capitulos (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    obra_id INTEGER NOT NULL,
    numero REAL NOT NULL, -- Admite enteros (Vol. 1) y decimales (Cap. 10.5)
    titulo_secundario TEXT,
    fecha_publicacion DATE,
    FOREIGN KEY (obra_id) REFERENCES obras(id) ON DELETE CASCADE
);

-- -----------------------------------------------------
-- 4. TABLA: archivos (Archivos Físicos e Historial de Lectura)
-- -----------------------------------------------------
CREATE TABLE IF NOT EXISTS archivos (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    volumen_id INTEGER,
    obra_id INTEGER NOT NULL,
    ruta_local TEXT NOT NULL UNIQUE,
    nombre_archivo TEXT NOT NULL,
    formato TEXT NOT NULL CHECK(formato IN ('EPUB', 'PDF', 'CBZ', 'CBR', 'AZW3', 'MOBI')),
    tamano_bytes INTEGER NOT NULL,
    hash_sha256 TEXT UNIQUE,
    progreso_pagina INTEGER DEFAULT 0,
    total_paginas INTEGER DEFAULT 0,
    cfi_ultimo TEXT, -- Posición exacta para EPUB (epubcfi)
    estado_lectura TEXT DEFAULT 'NO_LEIDO' CHECK(estado_lectura IN ('NO_LEIDO', 'LEYENDO', 'TERMINADO')),
    ultimo_acceso DATETIME,
    fecha_agregado DATETIME DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (volumen_id) REFERENCES volumenes_capitulos(id) ON DELETE SET NULL,
    FOREIGN KEY (obra_id) REFERENCES obras(id) ON DELETE CASCADE
);

-- -----------------------------------------------------
-- 5. TABLAS: etiquetas (Relación N:M)
-- -----------------------------------------------------
CREATE TABLE IF NOT EXISTS etiquetas (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    nombre TEXT NOT NULL UNIQUE,
    color_hex TEXT DEFAULT '#6B7280'
);

CREATE TABLE IF NOT EXISTS obra_etiquetas (
    obra_id INTEGER NOT NULL,
    etiqueta_id INTEGER NOT NULL,
    PRIMARY KEY (obra_id, etiqueta_id),
    FOREIGN KEY (obra_id) REFERENCES obras(id) ON DELETE CASCADE,
    FOREIGN KEY (etiqueta_id) REFERENCES etiquetas(id) ON DELETE CASCADE
);

-- -----------------------------------------------------
-- 6. TABLA: metadatos_externos (Sincronización con APIs)
-- -----------------------------------------------------
CREATE TABLE IF NOT EXISTS metadatos_externos (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    obra_id INTEGER NOT NULL UNIQUE,
    fuente TEXT NOT NULL CHECK(fuente IN ('AniList', 'MangaDex', 'CrossRef', 'GoogleBooks')),
    id_externo TEXT NOT NULL,
    url_portada_remota TEXT,
    datos_raw_json TEXT,
    ultima_sincronizacion DATETIME DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (obra_id) REFERENCES obras(id) ON DELETE CASCADE
);

-- -----------------------------------------------------
-- 7. ÍNDICE DE BÚSQUEDA DE TEXTO COMPLETO (FTS5)
-- -----------------------------------------------------
CREATE VIRTUAL TABLE IF NOT EXISTS busqueda_fts USING fts5(
    obra_id UNINDEXED,
    titulo,
    autor,
    sinopsis,
    tokenize = 'unicode61'
);

-- -----------------------------------------------------
-- 8. TRIGGERS Y AUTOMATIZACIÓN
-- -----------------------------------------------------

-- Transición automática del estado de lectura según las páginas avanzadas
CREATE TRIGGER IF NOT EXISTS actualizar_estado_lectura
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

-- Mantenimiento automático del índice de búsqueda al insertar obras
CREATE TRIGGER IF NOT EXISTS fts_insert_obra
AFTER INSERT ON obras
BEGIN
    INSERT INTO busqueda_fts (obra_id, titulo, autor, sinopsis)
    VALUES (
        NEW.id,
        NEW.titulo,
        (SELECT nombre FROM autores WHERE id = NEW.autor_id),
        NEW.sinopsis
    );
END;

-- -----------------------------------------------------
-- 9. ÍNDICES DE RENDIMIENTO
-- -----------------------------------------------------
CREATE INDEX IF NOT EXISTS idx_obras_autor ON obras(autor_id);
CREATE INDEX IF NOT EXISTS idx_archivos_obra ON archivos(obra_id);
CREATE INDEX IF NOT EXISTS idx_archivos_volumen ON archivos(volumen_id);
CREATE INDEX IF NOT EXISTS idx_archivos_estado ON archivos(estado_lectura);
CREATE INDEX IF NOT EXISTS idx_archivos_hash ON archivos(hash_sha256);

```

---

### Decisiones Clave de Arquitectura en la BD

* **Identificación Única por Hash SHA-256:** La columna `hash_sha256` previene la duplicación física de archivos, incluso si se mueven o renombran en el sistema operativo.
* **Compatibilidad con EPUB (`cfi_ultimo`):** Almacena el fragmento *Canonical Fragment Identifier* para reanudar lecturas de EPUB exactamente en la frase o párrafo donde se dejó.
* **Búsqueda Ultrarrápida (FTS5):** Permite ejecutar consultas instantáneas mediante operadores como `MATCH 'mishima AND otome'` directamente desde la barra de búsqueda superior.
* **Gestión de Capítulos Decimales (`numero REAL`):** La columna `numero` en `volumenes_capitulos` permite ordenar adecuadamente secuencias numéricas irregulares (ej. Capítulo 10, Capítulo 10.5, Capítulo 11).
