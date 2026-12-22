use super::*;
use tauri::State;

#[derive(serde::Serialize, Clone)]
pub struct CambioPlanificado {
    pub archivo_id: i64,
    pub ruta_actual: String,
    pub ruta_nueva: String,
    pub omitido: bool,
    pub motivo_omitido: Option<String>,
}

/// Calcula, para cada archivo de la biblioteca QUE ESTÉ DENTRO de
/// `carpeta_base`, a dónde iría a parar si se aplicara `plantilla` (p. ej.
/// "{tipo}/{autor}/{obra}"). No mueve nada todavía — es la base tanto de
/// la vista previa como de `aplicar_reorganizacion` (que recalcula lo
/// mismo justo antes de mover, por si la biblioteca cambió mientras el
/// usuario tenía la vista previa abierta).
///
/// Antes esta consulta traía TODOS los archivos de la base de datos sin
/// filtrar por `carpeta_base`, así que "reorganizar" una carpeta
/// recalculaba (y podía terminar moviendo) archivos que ni siquiera
/// estaban dentro de ella. Ahora se filtra en Rust con
/// `Path::starts_with` (no con `LIKE 'carpeta%'` en SQL, que rompería con
/// prefijos parciales como `/Libros` matcheando `/LibrosViejos`).
pub(crate) fn planificar_reorganizacion(
    conn: &rusqlite::Connection,
    carpeta_base: &str,
    plantilla: &str,
) -> Result<Vec<CambioPlanificado>, String> {
    crate::importer::renamer::validar_plantilla(plantilla)?;
    let mut stmt = conn
        .prepare(
            "SELECT arc.id, arc.ruta_local, o.tipo, o.titulo, a.nombre
             FROM archivos arc
             LEFT JOIN obras o ON o.id = arc.obra_id
             LEFT JOIN obras_autores oa ON oa.obra_id = o.id AND oa.rol = 'AUTOR'
             LEFT JOIN autores a ON a.id = oa.autor_id
             ORDER BY arc.id",
        )
        .map_err(|e| e.to_string())?;

    let base = std::path::PathBuf::from(carpeta_base);
    let filas = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?
                    .unwrap_or_else(|| "OTHER".into()),
                r.get::<_, Option<String>>(3)?
                    .unwrap_or_else(|| "Sin obra".into()),
                r.get::<_, Option<String>>(4)?
                    .unwrap_or_else(|| "Autor Desconocido".into()),
            ))
        })
        .map_err(|e| e.to_string())?;

    let mut cambios = Vec::new();
    // Destinos ya asignados a otro archivo de este mismo lote: sin esto,
    // dos archivos con el mismo nombre en carpetas de origen distintas
    // (misma obra/autor) calculan la MISMA ruta nueva, y como ninguno de
    // los dos existe todavía ahí durante la planificación, ambos pasan la
    // validación — para que el segundo en aplicarse pise/destruya al
    // primero.
    let mut destinos_asignados: std::collections::HashSet<std::path::PathBuf> =
        std::collections::HashSet::new();

    for fila in filas {
        let (archivo_id, ruta_actual, tipo, obra_titulo, autor_nombre) =
            fila.map_err(|e| e.to_string())?;
        let origen = std::path::Path::new(&ruta_actual);

        // Filtro clave: si el archivo no está dentro de la carpeta que se
        // está reorganizando, ni se calcula su destino — antes esto no
        // existía y CUALQUIER archivo de la biblioteca (de cualquier otra
        // carpeta vigilada) podía terminar en la lista de "cambios",
        // aunque no tuviera nada que ver con la carpeta elegida.
        if !origen.starts_with(&base) {
            continue;
        }

        let subcarpeta = crate::importer::renamer::interpolar_plantilla(
            plantilla,
            &tipo,
            &autor_nombre,
            &obra_titulo,
            None,
        );
        let nombre_archivo = origen
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let ruta_nueva = base.join(&subcarpeta).join(&nombre_archivo);
        let ruta_nueva_str = ruta_nueva.to_string_lossy().to_string();

        let fuera_de_base = crate::importer::renamer::destino_dentro_de_base(
            &base,
            &std::path::Path::new(&subcarpeta).join(&nombre_archivo),
        )
        .err();

        let (omitido, motivo) = if let Some(e) = fuera_de_base {
            (true, Some(e))
        } else if ruta_nueva_str == ruta_actual {
            (true, Some("Ya está en la ubicación correcta".to_string()))
        } else if std::fs::symlink_metadata(&ruta_nueva).is_ok() {
            (
                true,
                Some(
                    "Ya existe un archivo distinto (o enlace) con ese nombre en el destino"
                        .to_string(),
                ),
            )
        } else if std::fs::symlink_metadata(origen).is_err() {
            (
                true,
                Some("El archivo original ya no existe en el disco".to_string()),
            )
        } else if destinos_asignados.contains(&ruta_nueva) {
            (
                true,
                Some("Otro archivo de este mismo lote ya se va a mover a ese nombre".to_string()),
            )
        } else {
            destinos_asignados.insert(ruta_nueva.clone());
            (false, None)
        };

        cambios.push(CambioPlanificado {
            archivo_id,
            ruta_actual,
            ruta_nueva: ruta_nueva_str,
            omitido,
            motivo_omitido: motivo,
        });
    }
    Ok(cambios)
}

/// Vista previa: qué se movería a dónde si se aplica la plantilla, sin
/// tocar el disco ni la base de datos todavía.
#[tauri::command(async)]
pub fn previsualizar_reorganizacion(
    state: State<AppState>,
    carpeta_base: String,
    plantilla: String,
) -> Result<Vec<CambioPlanificado>, String> {
    let conn = state.pool.get().map_err(|e| e.to_string())?;
    planificar_reorganizacion(&conn, &carpeta_base, &plantilla)
}

#[derive(serde::Serialize)]
pub struct ResultadoReorganizacion {
    pub movidos: i64,
    pub omitidos: i64,
    pub errores: Vec<String>,
    /// `true` si se detuvo a mitad por una cancelación pedida desde la UI.
    /// Lo ya movido en ese momento se conserva (BD y disco coherentes);
    /// solo se dejó de empezar a mover archivos nuevos.
    pub cancelado: bool,
}

/// Mueve físicamente cada archivo a la carpeta calculada por la plantilla
/// y actualiza `ruta_local` en la base de datos. Un error moviendo un
/// archivo puntual no aborta el resto del lote (queda listado en
/// `errores`); el nombre del archivo en sí no cambia, solo la carpeta que
/// lo contiene. Extraída de lo que antes era el cuerpo entero del comando
/// Tauri para poder llamarla también desde el watcher (reorganización
/// automática) sin pasar por la capa de comandos.
pub(crate) fn ejecutar_reorganizacion<R: tauri::Runtime>(
    conn: &mut rusqlite::Connection,
    carpeta_base: &str,
    plantilla: &str,
    asa: Option<&crate::jobs::AsaJob<R>>,
) -> Result<ResultadoReorganizacion, String> {
    let cambios = planificar_reorganizacion(conn, carpeta_base, plantilla)?;
    let total = cambios.len().max(1) as i64;

    let base = std::path::PathBuf::from(carpeta_base);
    let mut movidos = 0i64;
    let mut omitidos = 0i64;
    let mut errores = Vec::new();

    // Diario persistente ANTES de tocar el disco: si la app muere a mitad,
    // `recuperar_pendientes` (al arrancar) reconcilia la BD con el disco.
    let lote = format!(
        "reorg-{}",
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    );
    let pares: Vec<(String, String)> = cambios
        .iter()
        .filter(|c| !c.omitido)
        .map(|c| (c.ruta_actual.clone(), c.ruta_nueva.clone()))
        .collect();
    crate::importer::diario::registrar_lote(conn, &lote, &pares).map_err(|e| e.to_string())?;

    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    // Registro de movimientos físicos ya hechos (origen, destino): si la
    // transacción falla al confirmar, se deshacen en orden inverso para
    // que disco y base de datos no queden desincronizados.
    let mut hechos: Vec<(std::path::PathBuf, std::path::PathBuf)> = Vec::new();
    let mut cancelado = false;
    for (idx, cambio) in cambios.iter().enumerate() {
        if cambio.omitido {
            omitidos += 1;
            continue;
        }
        if let Some(asa) = asa {
            if asa.cancelado() {
                // Cooperativa: deja de EMPEZAR movimientos nuevos; lo ya
                // movido antes de este punto se conserva tal cual.
                cancelado = true;
                break;
            }
        }
        let origen = std::path::Path::new(&cambio.ruta_actual);
        let subcarpeta = std::path::Path::new(&cambio.ruta_nueva)
            .strip_prefix(&base)
            .ok()
            .and_then(|p| p.parent())
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();

        match crate::importer::renamer::mover_a_carpeta_organizada(origen, &base, &subcarpeta) {
            Ok(nueva_ruta) => {
                let nueva_ruta_str = nueva_ruta.to_string_lossy().to_string();
                match tx.execute(
                    "UPDATE archivos SET ruta_local = ?1 WHERE id = ?2",
                    rusqlite::params![nueva_ruta_str, cambio.archivo_id],
                ) {
                    Ok(_) => {
                        hechos.push((origen.to_path_buf(), nueva_ruta));
                        movidos += 1;
                    }
                    Err(e) => {
                        // Compensar de inmediato: devolver el archivo a su sitio.
                        let _ = crate::storage::StoragePort::mover(
                            &crate::storage::FsStorage,
                            &nueva_ruta,
                            origen,
                        );
                        errores.push(format!(
                            "{}: no se pudo actualizar la BD, se revirtió el movimiento ({e})",
                            cambio.ruta_actual
                        ));
                    }
                }
            }
            Err(e) => {
                errores.push(format!("{}: {e}", cambio.ruta_actual));
            }
        }
        if let Some(asa) = asa {
            asa.progreso(
                (idx as i64 + 1) * 100 / total,
                format!("{} de {}", idx + 1, total),
            );
        }
    }
    if let Err(e) = tx.commit() {
        for (origen, destino) in hechos.iter().rev() {
            let _ = crate::storage::StoragePort::mover(&crate::storage::FsStorage, destino, origen);
        }
        crate::importer::diario::cerrar_lote(conn, &lote);
        return Err(format!(
            "No se pudo confirmar la reorganización; se revirtieron los movimientos: {e}"
        ));
    }
    // Solo se cierra el lote DESPUÉS del commit: así un corte previo al
    // commit siempre deja el diario listo para reconciliar en el arranque.
    crate::importer::diario::cerrar_lote(conn, &lote);

    Ok(ResultadoReorganizacion {
        movidos,
        omitidos,
        errores,
        cancelado,
    })
}

#[tauri::command(async)]
pub fn aplicar_reorganizacion(
    state: State<AppState>,
    carpeta_base: String,
    plantilla: String,
) -> Result<ResultadoReorganizacion, String> {
    let mut conn = state.pool.get().map_err(|e| e.to_string())?;
    let asa = state.jobs.crear("Reorganizacion")?;
    match ejecutar_reorganizacion(&mut conn, &carpeta_base, &plantilla, Some(&asa)) {
        Ok(r) if r.cancelado => {
            asa.marcar_cancelado(format!(
                "Cancelado: se movieron {} de {}.",
                r.movidos,
                r.movidos + r.omitidos
            ));
            Ok(r)
        }
        Ok(r) => {
            asa.completar(format!(
                "Se movieron {} archivos ({} omitidos).",
                r.movidos, r.omitidos
            ));
            Ok(r)
        }
        Err(e) => {
            asa.fallar(e.clone());
            Err(e)
        }
    }
}

/// Devuelve los trabajos de reorganización/importación recientes (más
/// nuevos primero), para mostrar su progreso en la UI.
#[tauri::command]
pub fn listar_trabajos(state: State<AppState>) -> Result<Vec<crate::jobs::Job>, String> {
    state.jobs.listar(50)
}

/// Pide cancelar un trabajo en curso. Cooperativo: el trabajo se detiene
/// en el siguiente punto donde comprueba la bandera, no al instante.
#[tauri::command]
pub fn cancelar_trabajo(state: State<AppState>, id: i64) -> Result<bool, String> {
    Ok(state.jobs.solicitar_cancelacion(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bd_con_archivos(tmp: &std::path::Path) -> (rusqlite::Connection, Vec<std::path::PathBuf>) {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::ejecutar_migraciones(&mut conn).unwrap();
        let carpeta = tmp.join("Suelto");
        std::fs::create_dir_all(&carpeta).unwrap();
        let rutas: Vec<_> = (0..3)
            .map(|i| {
                let f = carpeta.join(format!("cap{i}.pdf"));
                std::fs::write(&f, format!("contenido {i}")).unwrap();
                f
            })
            .collect();
        crate::importer::escaneo::anadir_archivos_sueltos(&mut conn, &rutas).unwrap();
        (conn, rutas)
    }

    #[test]
    fn reorganizacion_sin_trabajo_funciona_igual_que_antes() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut conn, rutas) = bd_con_archivos(tmp.path());
        let r = ejecutar_reorganizacion(
            &mut conn,
            &tmp.path().to_string_lossy(),
            "{tipo}/{autor}/{obra}",
            None::<&crate::jobs::AsaJob>,
        )
        .unwrap();
        assert!(!r.cancelado);
        assert_eq!(r.movidos, rutas.len() as i64);
        let pendientes: i64 = conn
            .query_row("SELECT count(*) FROM diario_movimientos", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            pendientes, 0,
            "el lote del diario debe cerrarse tras el commit"
        );
    }

    #[test]
    fn cancelacion_pedida_antes_de_empezar_no_mueve_nada() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut conn, rutas) = bd_con_archivos(tmp.path());

        let manager_conn = r2d2_sqlite::SqliteConnectionManager::memory();
        let pool = r2d2::Pool::new(manager_conn).unwrap();
        crate::db::ejecutar_migraciones(&mut pool.get().unwrap()).unwrap();
        let app = tauri::test::mock_app();
        let jobs = crate::jobs::JobManager::nuevo(pool, app.handle().clone());
        let asa = jobs.crear("Reorganizacion").unwrap();
        jobs.solicitar_cancelacion(asa.id());

        let r = ejecutar_reorganizacion(
            &mut conn,
            &tmp.path().to_string_lossy(),
            "{tipo}/{autor}/{obra}",
            Some(&asa),
        )
        .unwrap();
        assert!(r.cancelado);
        assert_eq!(r.movidos, 0);
        // Nada se tocó en disco: los archivos siguen en su ruta original.
        for ruta in &rutas {
            assert!(
                ruta.exists(),
                "la cancelación previa no debe mover ningún archivo"
            );
        }
    }
}
