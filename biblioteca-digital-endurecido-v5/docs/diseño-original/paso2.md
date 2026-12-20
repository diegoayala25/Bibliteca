Muestra ejemplos de consultas SQL avanzadas para este esquema (obtener árbol jerárquico de autor-obra-capítulo, filtrar por estado de lectura y calcular progreso).

**1. Árbol Jerárquico Completo (Estructura JSON en una sola consulta)**

Aprovecha las funciones nativas de JSON de SQLite para devolver todo el árbol de **Autor ➔ Obras ➔ Archivos/Capítulos** anidado de forma directa para consumo directo en la UI:

```sql
SELECT
    a.id AS autor_id,
    a.nombre AS autor_nombre,
    json_group_array(
        json_object(
            'obra_id', o.id,
            'titulo', o.titulo,
            'tipo', o.tipo,
            'estado_publicacion', o.estado,
            'archivos', (
                SELECT json_group_array(
                    json_object(
                        'archivo_id', arc.id,
                        'volumen', arc.numero_volumen,
                        'capitulo', arc.numero_capitulo,
                        'titulo_capitulo', arc.titulo_capitulo,
                        'formato', arc.formato,
                        'estado_lectura', arc.estado_lectura,
                        'progreso_pagina', arc.progreso_pagina,
                        'total_paginas', arc.total_paginas,
                        'ruta_local', arc.ruta_local
                    )
                )
                FROM archivos arc
                WHERE arc.obra_id = o.id
                ORDER BY arc.numero_volumen ASC, arc.numero_capitulo ASC
            )
        )
    ) AS obras
FROM autores a
INNER JOIN obras_autores oa ON a.id = oa.autor_id
INNER JOIN obras o ON oa.obra_id = o.id
GROUP BY a.id
ORDER BY a.nombre ASC;

```

---

**2. Cálculo de Progreso de Lectura Global por Obra**

Calcula métricas agregadas por obra: total de archivos, cuántos están terminados/leyendo/sin leer, total de páginas leídas vs. totales y el **porcentaje real de avance**:

```sql
SELECT
    o.id AS obra_id,
    o.titulo AS obra_titulo,
    o.tipo,
    COUNT(arc.id) AS total_capitulos_archivos,

    -- Desglose por estado de lectura
    COUNT(CASE WHEN arc.estado_lectura = 'TERMINADO' THEN 1 END) AS completados,
    COUNT(CASE WHEN arc.estado_lectura = 'LEYENDO' THEN 1 END) AS en_progreso,
    COUNT(CASE WHEN arc.estado_lectura = 'NO_LEIDO' THEN 1 END) AS no_leidos,

    -- Páginas acumuladas
    COALESCE(SUM(arc.progreso_pagina), 0) AS paginas_leidas,
    COALESCE(SUM(arc.total_paginas), 0) AS paginas_totales,

    -- % de páginas leídas (evita división por cero con NULLIF)
    ROUND(
        (CAST(SUM(arc.progreso_pagina) AS FLOAT) / NULLIF(SUM(arc.total_paginas), 0)) * 100,
        2
    ) AS porcentaje_paginas,

    -- % de capítulos/volúmenes completados
    ROUND(
        (CAST(COUNT(CASE WHEN arc.estado_lectura = 'TERMINADO' THEN 1 END) AS FLOAT) / NULLIF(COUNT(arc.id), 0)) * 100,
        2
    ) AS porcentaje_capitulos

FROM obras o
LEFT JOIN archivos arc ON o.id = arc.obra_id
GROUP BY o.id
ORDER BY en_progreso DESC, porcentaje_capitulos DESC;

```

---

**3. Filtrado por Archivos en Estado "LEYENDO" (Lista de Continuación Rápida)**

Muestra los archivos que el usuario está leyendo actualmente, ordenados por la fecha del **último acceso**:

```sql
SELECT
    a.nombre AS autor,
    o.titulo AS obra,
    arc.numero_volumen AS vol,
    arc.numero_capitulo AS cap,
    COALESCE(arc.titulo_capitulo, 'Sin Título') AS titulo_capitulo,
    arc.formato,
    arc.progreso_pagina,
    arc.total_paginas,
    ROUND((CAST(arc.progreso_pagina AS FLOAT) / NULLIF(arc.total_paginas, 0)) * 100, 1) AS porcentaje_progreso,
    arc.ultimo_acceso,
    arc.ruta_local
FROM archivos arc
INNER JOIN obras o ON arc.obra_id = o.id
INNER JOIN obras_autores oa ON o.id = oa.obra_id
INNER JOIN autores a ON oa.autor_id = a.id
WHERE arc.estado_lectura = 'LEYENDO'
ORDER BY arc.ultimo_acceso DESC;

```

---

**4. Métrica de Biblioteca Global por Autor**

Permite visualizar la cantidad de contenido almacenado y completado para cada autor dentro de la biblioteca:

```sql
SELECT
    a.id AS autor_id,
    a.nombre AS autor,
    COUNT(DISTINCT o.id) AS total_obras,
    COUNT(arc.id) AS total_archivos_poseidos,
    COUNT(CASE WHEN arc.estado_lectura = 'TERMINADO' THEN 1 END) AS capitulos_terminados,
    ROUND(
        (CAST(COUNT(CASE WHEN arc.estado_lectura = 'TERMINADO' THEN 1 END) AS FLOAT) / NULLIF(COUNT(arc.id), 0)) * 100,
        1
    ) AS pct_avance_autor
FROM autores a
LEFT JOIN obras_autores oa ON a.id = oa.autor_id
LEFT JOIN obras o ON oa.obra_id = o.id
LEFT JOIN archivos arc ON o.id = arc.obra_id
GROUP BY a.id
HAVING total_archivos_poseidos > 0
ORDER BY total_archivos_poseidos DESC;

```
