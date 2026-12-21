Agrega tablas virtuales FTS5 en SQLite al esquema para permitir búsquedas ultra rápidas de obras, autores y capítulos.

Para implementar **búsquedas ultra rápidas por texto completo (Full-Text Search)** sin duplicar datos ni aumentar drásticamente el tamaño del archivo de la base de datos, se utilizan **Tablas Virtuales FTS5 con contenido externo** (*External Content Tables*).

Con este enfoque, el índice de texto apunta directamente a las tablas primarias (`autores`, `obras` y `archivos`) y se mantiene sincronizado mediante *triggers*.

---

### 1. Creación de las Tablas Virtuales FTS5

```sql
-- ============================================================================
-- 1. FTS5 PARA AUTORES
-- ============================================================================
CREATE VIRTUAL TABLE IF NOT EXISTS autores_fts USING fts5(
    nombre,
    biografia,
    content='autores',
    content_rowid='id',
    tokenize='unicode61 remove_diacritics 1' -- Ignora acentos y tildes automáticamente
);

-- ============================================================================
-- 2. FTS5 PARA OBRAS
-- ============================================================================
CREATE VIRTUAL TABLE IF NOT EXISTS obras_fts USING fts5(
    titulo,
    titulo_original,
    sinopsis,
    content='obras',
    content_rowid='id',
    tokenize='unicode61 remove_diacritics 1'
);

-- ============================================================================
-- 3. FTS5 PARA CAPÍTULOS Y ARCHIVOS
-- ============================================================================
CREATE VIRTUAL TABLE IF NOT EXISTS archivos_fts USING fts5(
    titulo_capitulo,
    content='archivos',
    content_rowid='id',
    tokenize='unicode61 remove_diacritics 1'
);

```

---

### 2. Triggers para Mantener los Índices FTS5 Sincronizados

Dado que FTS5 utiliza la opción `content=...` para ahorrar espacio en disco, debemos configurar los triggers para actualizar el índice cuando se inserte, elimine o modifique un registro.

```sql
-- ----------------------------------------------------------------------------
-- TRIGGERS DE SINCRONIZACIÓN: AUTORES
-- ----------------------------------------------------------------------------
CREATE TRIGGER IF NOT EXISTS trg_autores_fts_ai AFTER INSERT ON autores BEGIN
    INSERT INTO autores_fts(rowid, nombre, biografia)
    VALUES (new.id, new.nombre, new.biografia);
END;

CREATE TRIGGER IF NOT EXISTS trg_autores_fts_ad AFTER DELETE ON autores BEGIN
    INSERT INTO autores_fts(autores_fts, rowid, nombre, biografia)
    VALUES('delete', old.id, old.nombre, old.biografia);
END;

CREATE TRIGGER IF NOT EXISTS trg_autores_fts_au AFTER UPDATE ON autores BEGIN
    INSERT INTO autores_fts(autores_fts, rowid, nombre, biografia)
    VALUES('delete', old.id, old.nombre, old.biografia);
    INSERT INTO autores_fts(rowid, nombre, biografia)
    VALUES (new.id, new.nombre, new.biografia);
END;

-- ----------------------------------------------------------------------------
-- TRIGGERS DE SINCRONIZACIÓN: OBRAS
-- ----------------------------------------------------------------------------
CREATE TRIGGER IF NOT EXISTS trg_obras_fts_ai AFTER INSERT ON obras BEGIN
    INSERT INTO obras_fts(rowid, titulo, titulo_original, sinopsis)
    VALUES (new.id, new.titulo, new.titulo_original, new.sinopsis);
END;

CREATE TRIGGER IF NOT EXISTS trg_obras_fts_ad AFTER DELETE ON obras BEGIN
    INSERT INTO obras_fts(obras_fts, rowid, titulo, titulo_original, sinopsis)
    VALUES('delete', old.id, old.titulo, old.titulo_original, old.sinopsis);
END;

CREATE TRIGGER IF NOT EXISTS trg_obras_fts_au AFTER UPDATE ON obras BEGIN
    INSERT INTO obras_fts(obras_fts, rowid, titulo, titulo_original, sinopsis)
    VALUES('delete', old.id, old.titulo, old.titulo_original, old.sinopsis);
    INSERT INTO obras_fts(rowid, titulo, titulo_original, sinopsis)
    VALUES (new.id, new.titulo, new.titulo_original, new.sinopsis);
END;

-- ----------------------------------------------------------------------------
-- TRIGGERS DE SINCRONIZACIÓN: ARCHIVOS / CAPÍTULOS
-- ----------------------------------------------------------------------------
CREATE TRIGGER IF NOT EXISTS trg_archivos_fts_ai AFTER INSERT ON archivos BEGIN
    INSERT INTO archivos_fts(rowid, titulo_capitulo)
    VALUES (new.id, new.titulo_capitulo);
END;

CREATE TRIGGER IF NOT EXISTS trg_archivos_fts_ad AFTER DELETE ON archivos BEGIN
    INSERT INTO archivos_fts(archivos_fts, rowid, titulo_capitulo)
    VALUES('delete', old.id, old.titulo_capitulo);
END;

CREATE TRIGGER IF NOT EXISTS trg_archivos_fts_au AFTER UPDATE ON archivos BEGIN
    INSERT INTO archivos_fts(archivos_fts, rowid, titulo_capitulo)
    VALUES('delete', old.id, old.titulo_capitulo);
    INSERT INTO archivos_fts(rowid, titulo_capitulo)
    VALUES (new.id, new.titulo_capitulo);
END;

```

---

### 3. Consultas Avanzadas de Búsqueda Global

#### A. Búsqueda Global Omnibox (Busca en Autores, Obras y Capítulos simultáneamente)

Devuelve coincidencias unificadas ordenadas por relevancia usando el algoritmo de *ranking* `bm25()`:

```sql
-- Búsqueda del término "villano*" (soporta comodines/prefijos)
SELECT 'OBRA' AS tipo_resultado, o.id, o.titulo AS resultado, highlight(obras_fts, 0, '<b>', '</b>') AS coincidencia, bm25(obras_fts) AS rank
FROM obras_fts
JOIN obras o ON obras_fts.rowid = o.id
WHERE obras_fts MATCH 'villano*'

UNION ALL

SELECT 'AUTOR' AS tipo_resultado, a.id, a.nombre AS resultado, highlight(autores_fts, 0, '<b>', '</b>') AS coincidencia, bm25(autores_fts) AS rank
FROM autores_fts
JOIN autores a ON autores_fts.rowid = a.id
WHERE autores_fts MATCH 'villano*'

UNION ALL

SELECT 'CAPITULO' AS tipo_resultado, arc.id, arc.titulo_capitulo AS resultado, highlight(archivos_fts, 0, '<b>', '</b>') AS coincidencia, bm25(archivos_fts) AS rank
FROM archivos_fts
JOIN archivos arc ON archivos_fts.rowid = arc.id
WHERE archivos_fts MATCH 'villano*'

ORDER BY rank ASC
LIMIT 20;

```

#### B. Búsqueda con Resumen/Extracto de Sinopsis (`snippet`)

Genera un fragmento de texto rodeando la palabra buscada dentro de la sinopsis de la obra:

```sql
SELECT
    o.titulo,
    snippet(obras_fts, 2, '<mark>', '</mark>', '...', 10) AS extracto_sinopsis,
    bm25(obras_fts) AS relevancia
FROM obras_fts
JOIN obras o ON obras_fts.rowid = o.id
WHERE obras_fts MATCH 'manga OR otome'
ORDER BY relevancia ASC;

```

---

### Ventajas Técnicas

1. **Soporte de Tildes e Invariabilidad de Mayúsculas:** La opción `tokenize='unicode61 remove_diacritics 1'` hace que buscar `"cancion"` encuentre `"Canción"`.
2. **Búsqueda por Prefijo:** Al añadir el asterisco al final de un término (`MATCH 'seka*'`), devolverá coincidencias como *"Sekai"*, *"Sekaimon"*, etc.
3. **Escalabilidad:** Realiza búsquedas complejas en miles de registros en menos de **2 milisegundos**.
