use rusqlite::Connection;
use serde::Serialize;

/// Devuelve el árbol completo Autor -> Obras -> Archivos como JSON,
/// aprovechando json_group_array/json_object nativos de SQLite para
/// que el frontend reciba la jerarquía ya anidada en una sola consulta.
pub fn arbol_autor_obra_archivo(conn: &Connection) -> rusqlite::Result<String> {
    let sql = r#"
        SELECT json_group_array(
            json_object(
                'autor_id', a.id,
                'autor_nombre', a.nombre,
                'obras', (
                    SELECT json_group_array(
                        json_object(
                            'obra_id', o.id,
                            'titulo', o.titulo,
                            'titulo_original', o.titulo_original,
                            'tipo', o.tipo,
                            'estado_publicacion', o.estado,
                            'sinopsis', o.sinopsis,
                            'fecha_inicio', o.fecha_inicio,
                            'portada_path', o.portada_path,
                            'autor_nombre', a.nombre,
                            'etiquetas', (
                                SELECT json_group_array(json_object('id', e.id, 'nombre', e.nombre))
                                FROM etiquetas e
                                JOIN obras_etiquetas oe ON oe.etiqueta_id = e.id
                                WHERE oe.obra_id = o.id
                                ORDER BY e.nombre
                            ),
                            'archivos', (
                                SELECT json_group_array(
                                    json_object(
                                        'archivo_id', arc.id,
                                        'titulo_capitulo', arc.titulo_capitulo,
                                        'numero_volumen', arc.numero_volumen,
                                        'numero_capitulo', arc.numero_capitulo,
                                        'ruta_local', arc.ruta_local,
                                        'formato', arc.formato,
                                        'estado_lectura', arc.estado_lectura,
                                        'progreso_pagina', arc.progreso_pagina,
                                        'total_paginas', arc.total_paginas,
                                        'fecha_publicacion', arc.fecha_publicacion
                                    )
                                )
                                FROM archivos arc WHERE arc.obra_id = o.id
                                ORDER BY arc.numero_volumen, arc.numero_capitulo
                            )
                        )
                    )
                    FROM obras o
                    JOIN obras_autores oa ON oa.obra_id = o.id
                    WHERE oa.autor_id = a.id
                )
            )
        )
        FROM autores a
        WHERE EXISTS (SELECT 1 FROM obras_autores oa WHERE oa.autor_id = a.id)
        ORDER BY a.nombre;
    "#;
    conn.query_row(sql, [], |row| row.get::<_, String>(0))
}

#[derive(Serialize)]
pub struct ProgresoObra {
    pub obra_id: i64,
    pub titulo: String,
    pub total_archivos: i64,
    pub archivos_terminados: i64,
    pub porcentaje: f64,
}

/// Progreso agregado de lectura por obra (para las barras de progreso
/// de la galería / grid de portadas).
pub fn progreso_por_obra(conn: &Connection) -> rusqlite::Result<Vec<ProgresoObra>> {
    let sql = r#"
        SELECT
            o.id,
            o.titulo,
            COUNT(arc.id) AS total,
            SUM(CASE WHEN arc.estado_lectura = 'TERMINADO' THEN 1 ELSE 0 END) AS terminados
        FROM obras o
        LEFT JOIN archivos arc ON arc.obra_id = o.id
        GROUP BY o.id
        ORDER BY o.titulo;
    "#;
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |row| {
        let total: i64 = row.get(2)?;
        let terminados: i64 = row.get(3)?;
        let porcentaje = if total > 0 {
            (terminados as f64 / total as f64) * 100.0
        } else {
            0.0
        };
        Ok(ProgresoObra {
            obra_id: row.get(0)?,
            titulo: row.get(1)?,
            total_archivos: total,
            archivos_terminados: terminados,
            porcentaje,
        })
    })?;
    rows.collect()
}

/// Filtra archivos por estado de lectura (NO_LEIDO / LEYENDO / TERMINADO).
pub fn archivos_por_estado(conn: &Connection, estado: &str) -> rusqlite::Result<Vec<i64>> {
    let mut stmt = conn.prepare("SELECT id FROM archivos WHERE estado_lectura = ?1")?;
    let rows = stmt.query_map([estado], |row| row.get(0))?;
    rows.collect()
}

#[derive(Serialize)]
pub struct CarpetaVigilada {
    pub ruta_absoluta: String,
    pub sync_activo: bool,
    pub reorganizar_automatico: bool,
}

/// Carpetas registradas al usar "Añadir carpeta completa", para
/// mostrarlas en el panel de Configuración.
pub fn carpetas_vigiladas(conn: &Connection) -> rusqlite::Result<Vec<CarpetaVigilada>> {
    let mut stmt = conn.prepare(
        "SELECT ruta_absoluta, sync_activo, reorganizar_automatico FROM carpetas_vigiladas ORDER BY created_at DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(CarpetaVigilada {
            ruta_absoluta: row.get(0)?,
            sync_activo: row.get::<_, i64>(1)? != 0,
            reorganizar_automatico: row.get::<_, i64>(2)? != 0,
        })
    })?;
    rows.collect()
}

/// Construye un patrón MATCH seguro para FTS5 a partir de texto libre del
/// usuario: separa por palabras, escapa comillas dobles y envuelve cada
/// palabra entre comillas con un `*` de prefijo (`"harry"* "pot"*`), para
/// que busque coincidencias parciales mientras se escribe en vez de exigir
/// la palabra completa, y para que caracteres con sintaxis especial en
/// FTS5 (comillas, guiones, dos puntos) no rompan la consulta.
fn construir_patron_fts(termino: &str) -> String {
    termino
        .split_whitespace()
        .map(|palabra| format!("\"{}\"*", palabra.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Búsqueda de texto completo combinada sobre autores, obras (incluye
/// sinopsis) y archivos (nombre de capítulo).
pub fn buscar_fts(
    conn: &Connection,
    termino: &str,
) -> rusqlite::Result<Vec<(String, i64, String)>> {
    let patron = construir_patron_fts(termino);
    if patron.is_empty() {
        return Ok(Vec::new());
    }
    let sql = r#"
        SELECT 'obra' AS tipo, obras_fts.rowid, obras.titulo AS texto
        FROM obras_fts JOIN obras ON obras.id = obras_fts.rowid
        WHERE obras_fts MATCH ?1
        UNION ALL
        SELECT 'autor', autores_fts.rowid, autores.nombre
        FROM autores_fts JOIN autores ON autores.id = autores_fts.rowid
        WHERE autores_fts MATCH ?1
        UNION ALL
        SELECT 'archivo', archivos_fts.rowid, COALESCE(archivos.titulo_capitulo, '')
        FROM archivos_fts JOIN archivos ON archivos.id = archivos_fts.rowid
        WHERE archivos_fts MATCH ?1
        LIMIT 100;
    "#;
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([&patron], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    rows.collect()
}

#[cfg(test)]
mod tests_fts {
    use super::construir_patron_fts;

    #[test]
    fn construye_prefijo_por_palabra() {
        assert_eq!(construir_patron_fts("harry pot"), "\"harry\"* \"pot\"*");
    }

    #[test]
    fn escapa_comillas_dobles_del_usuario() {
        assert_eq!(
            construir_patron_fts("el \"raro\""),
            "\"el\"* \"\"\"raro\"\"\"*"
        );
    }

    #[test]
    fn termino_vacio_no_genera_patron() {
        assert_eq!(construir_patron_fts("   "), "");
    }
}
