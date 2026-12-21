-- ============================================================================
-- BIBLIOTECA DIGITAL · Esquema inicial (SQLite)
-- Consolida: paso1 (tablas base), paso3 (triggers), paso6 (FTS5), paso14
-- ============================================================================
PRAGMA foreign_keys = ON;

-- ----------------------------------------------------------------------------
-- 1. AUTORES
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS autores (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    nombre TEXT NOT NULL UNIQUE,
    alias TEXT,
    biografia TEXT,
    foto_url TEXT,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
);

-- ----------------------------------------------------------------------------
-- 2. OBRAS / SERIES (Manga, Light Novel, Web Novel, PDF académico, Libro...)
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS obras (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    titulo TEXT NOT NULL,
    titulo_original TEXT,
    tipo TEXT NOT NULL CHECK(tipo IN ('MANGA','LIGHT_NOVEL','WEB_NOVEL','ACADEMIC_PDF','BOOK','OTHER')),
    estado TEXT NOT NULL DEFAULT 'UNKNOWN' CHECK(estado IN ('ONGOING','HIATUS','COMPLETED','CANCELLED','UNKNOWN')),
    sinopsis TEXT,
    portada_path TEXT,
    fecha_inicio DATE,
    fecha_fin DATE,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
);

-- ----------------------------------------------------------------------------
-- 3. OBRAS <-> AUTORES (N:M, con rol: autor/ilustrador/traductor/editor)
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS obras_autores (
    obra_id INTEGER NOT NULL,
    autor_id INTEGER NOT NULL,
    rol TEXT NOT NULL DEFAULT 'AUTOR' CHECK(rol IN ('AUTOR','ILUSTRADOR','TRADUCTOR','EDITOR')),
    PRIMARY KEY (obra_id, autor_id, rol),
    FOREIGN KEY (obra_id) REFERENCES obras(id) ON DELETE CASCADE,
    FOREIGN KEY (autor_id) REFERENCES autores(id) ON DELETE CASCADE
);

-- ----------------------------------------------------------------------------
-- 4. ETIQUETAS / GÉNEROS
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS etiquetas (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    nombre TEXT NOT NULL UNIQUE
);

CREATE TABLE IF NOT EXISTS obras_etiquetas (
    obra_id INTEGER NOT NULL,
    etiqueta_id INTEGER NOT NULL,
    PRIMARY KEY (obra_id, etiqueta_id),
    FOREIGN KEY (obra_id) REFERENCES obras(id) ON DELETE CASCADE,
    FOREIGN KEY (etiqueta_id) REFERENCES etiquetas(id) ON DELETE CASCADE
);

-- ----------------------------------------------------------------------------
-- 5. ARCHIVOS FÍSICOS (capítulos / volúmenes / documentos individuales)
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS archivos (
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

-- ----------------------------------------------------------------------------
-- 6. METADATOS EXTERNOS (caché de APIs: MangaDex, AniList, CrossRef, etc.)
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS metadatos_externos (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    obra_id INTEGER NOT NULL,
    proveedor TEXT NOT NULL,
    id_externo TEXT NOT NULL,
    datos_json TEXT,
    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (obra_id) REFERENCES obras(id) ON DELETE CASCADE,
    UNIQUE(obra_id, proveedor)
);

-- ----------------------------------------------------------------------------
-- 7. CONFIGURACIÓN DE CARPETAS SINCRONIZADAS (opt-in por carpeta)
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS carpetas_vigiladas (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ruta_absoluta TEXT NOT NULL UNIQUE,
    sync_activo INTEGER NOT NULL DEFAULT 1 CHECK(sync_activo IN (0,1)),
    reorganizar_automatico INTEGER NOT NULL DEFAULT 0 CHECK(reorganizar_automatico IN (0,1)),
    plantilla_carpetas TEXT DEFAULT '{tipo}/{autor}/{obra}',
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
);

-- ----------------------------------------------------------------------------
-- 8. CONFIGURACIÓN CLAVE-VALOR (token de Telegram y otras preferencias
--    simples que no ameritan una tabla propia)
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS configuracion (
    clave TEXT PRIMARY KEY,
    valor TEXT NOT NULL
);

-- ----------------------------------------------------------------------------
-- 9. ÍNDICES
-- ----------------------------------------------------------------------------
CREATE INDEX IF NOT EXISTS idx_autores_nombre ON autores(nombre);
CREATE INDEX IF NOT EXISTS idx_obras_titulo ON obras(titulo);
CREATE INDEX IF NOT EXISTS idx_obras_tipo ON obras(tipo);
CREATE INDEX IF NOT EXISTS idx_archivos_obra_id ON archivos(obra_id);
CREATE INDEX IF NOT EXISTS idx_archivos_estado_lectura ON archivos(estado_lectura);
CREATE INDEX IF NOT EXISTS idx_archivos_ruta ON archivos(ruta_local);
CREATE INDEX IF NOT EXISTS idx_archivos_hash ON archivos(hash_sha256);
CREATE INDEX IF NOT EXISTS idx_obras_autores_autor ON obras_autores(autor_id);
CREATE INDEX IF NOT EXISTS idx_obras_etiquetas_etiqueta ON obras_etiquetas(etiqueta_id);

-- ============================================================================
-- 10. TRIGGERS: updated_at automático
-- ============================================================================
CREATE TRIGGER IF NOT EXISTS trg_autores_updated_at
AFTER UPDATE ON autores FOR EACH ROW WHEN OLD.updated_at = NEW.updated_at
BEGIN
    UPDATE autores SET updated_at = CURRENT_TIMESTAMP WHERE id = NEW.id;
END;

CREATE TRIGGER IF NOT EXISTS trg_obras_updated_at
AFTER UPDATE ON obras FOR EACH ROW WHEN OLD.updated_at = NEW.updated_at
BEGIN
    UPDATE obras SET updated_at = CURRENT_TIMESTAMP WHERE id = NEW.id;
END;

CREATE TRIGGER IF NOT EXISTS trg_archivos_updated_at
AFTER UPDATE ON archivos FOR EACH ROW WHEN OLD.updated_at = NEW.updated_at
BEGIN
    UPDATE archivos SET updated_at = CURRENT_TIMESTAMP WHERE id = NEW.id;
END;

-- Auto-completar lectura cuando progreso_pagina alcanza total_paginas
CREATE TRIGGER IF NOT EXISTS trg_archivos_auto_terminado
AFTER UPDATE OF progreso_pagina ON archivos FOR EACH ROW
WHEN NEW.total_paginas > 0 AND NEW.progreso_pagina >= NEW.total_paginas
     AND NEW.estado_lectura != 'TERMINADO'
BEGIN
    UPDATE archivos SET estado_lectura = 'TERMINADO' WHERE id = NEW.id;
END;

-- Pasar a "LEYENDO" automáticamente en el primer avance de página. La
-- condición extra evita pisar el TERMINADO recién puesto por el trigger
-- de arriba: ambos triggers ven la MISMA foto de NEW/OLD del UPDATE
-- original (no el resultado del otro), así que sin esta condición un
-- archivo que pasa de 0 al 100% en un solo paso (documento de 1 página,
-- TXT/DOCX corto, Excel de 1 hoja) terminaba en LEYENDO en vez de
-- TERMINADO, porque este trigger se ejecuta después y no "sabe" que el
-- otro ya lo marcó completo.
CREATE TRIGGER IF NOT EXISTS trg_archivos_auto_leyendo
AFTER UPDATE OF progreso_pagina ON archivos FOR EACH ROW
WHEN NEW.progreso_pagina > 0 AND OLD.progreso_pagina = 0
     AND NEW.estado_lectura = 'NO_LEIDO'
     AND (NEW.total_paginas = 0 OR NEW.progreso_pagina < NEW.total_paginas)
BEGIN
    UPDATE archivos SET estado_lectura = 'LEYENDO' WHERE id = NEW.id;
END;

-- ============================================================================
-- 11. FTS5 (búsqueda de texto completo, content-linked a tablas primarias)
-- ============================================================================
CREATE VIRTUAL TABLE IF NOT EXISTS autores_fts USING fts5(
    nombre, biografia,
    content='autores', content_rowid='id',
    tokenize='unicode61 remove_diacritics 1'
);

CREATE VIRTUAL TABLE IF NOT EXISTS obras_fts USING fts5(
    titulo, titulo_original, sinopsis,
    content='obras', content_rowid='id',
    tokenize='unicode61 remove_diacritics 1'
);

CREATE VIRTUAL TABLE IF NOT EXISTS archivos_fts USING fts5(
    titulo_capitulo,
    content='archivos', content_rowid='id',
    tokenize='unicode61 remove_diacritics 1'
);

-- Sincronización FTS5 <-> autores
CREATE TRIGGER IF NOT EXISTS trg_autores_ai AFTER INSERT ON autores BEGIN
    INSERT INTO autores_fts(rowid, nombre, biografia) VALUES (new.id, new.nombre, new.biografia);
END;
CREATE TRIGGER IF NOT EXISTS trg_autores_ad AFTER DELETE ON autores BEGIN
    INSERT INTO autores_fts(autores_fts, rowid, nombre, biografia) VALUES('delete', old.id, old.nombre, old.biografia);
END;
CREATE TRIGGER IF NOT EXISTS trg_autores_au AFTER UPDATE ON autores BEGIN
    INSERT INTO autores_fts(autores_fts, rowid, nombre, biografia) VALUES('delete', old.id, old.nombre, old.biografia);
    INSERT INTO autores_fts(rowid, nombre, biografia) VALUES (new.id, new.nombre, new.biografia);
END;

-- Sincronización FTS5 <-> obras
CREATE TRIGGER IF NOT EXISTS trg_obras_ai AFTER INSERT ON obras BEGIN
    INSERT INTO obras_fts(rowid, titulo, titulo_original, sinopsis) VALUES (new.id, new.titulo, new.titulo_original, new.sinopsis);
END;
CREATE TRIGGER IF NOT EXISTS trg_obras_ad AFTER DELETE ON obras BEGIN
    INSERT INTO obras_fts(obras_fts, rowid, titulo, titulo_original, sinopsis) VALUES('delete', old.id, old.titulo, old.titulo_original, old.sinopsis);
END;
CREATE TRIGGER IF NOT EXISTS trg_obras_au AFTER UPDATE ON obras BEGIN
    INSERT INTO obras_fts(obras_fts, rowid, titulo, titulo_original, sinopsis) VALUES('delete', old.id, old.titulo, old.titulo_original, old.sinopsis);
    INSERT INTO obras_fts(rowid, titulo, titulo_original, sinopsis) VALUES (new.id, new.titulo, new.titulo_original, new.sinopsis);
END;

-- Sincronización FTS5 <-> archivos
CREATE TRIGGER IF NOT EXISTS trg_archivos_ai AFTER INSERT ON archivos BEGIN
    INSERT INTO archivos_fts(rowid, titulo_capitulo) VALUES (new.id, new.titulo_capitulo);
END;
CREATE TRIGGER IF NOT EXISTS trg_archivos_ad AFTER DELETE ON archivos BEGIN
    INSERT INTO archivos_fts(archivos_fts, rowid, titulo_capitulo) VALUES('delete', old.id, old.titulo_capitulo);
END;
CREATE TRIGGER IF NOT EXISTS trg_archivos_au AFTER UPDATE ON archivos BEGIN
    INSERT INTO archivos_fts(archivos_fts, rowid, titulo_capitulo) VALUES('delete', old.id, old.titulo_capitulo);
    INSERT INTO archivos_fts(rowid, titulo_capitulo) VALUES (new.id, new.titulo_capitulo);
END;
