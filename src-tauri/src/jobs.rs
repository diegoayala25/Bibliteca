//! Trabajos en segundo plano, persistidos en SQLite.
//!
//! Operaciones largas (escanear una carpeta grande, reorganizar la
//! biblioteca) se registran como un trabajo con progreso y estado, en vez de
//! ser una llamada bloqueante sin forma de ver cuánto falta o cancelarla.
//! El registro sobrevive a un cierre inesperado: al arrancar,
//! `recuperar_huerfanos` marca como fallidos los trabajos que quedaron
//! "en progreso" porque el proceso murió a mitad, igual que el diario de
//! movimientos hace con las reorganizaciones.
//!
//! La cancelación es cooperativa: `solicitar_cancelacion` solo levanta una
//! bandera en memoria que el propio trabajo consulta entre pasos (por
//! ejemplo, entre un archivo y el siguiente); no interrumpe a la fuerza una
//! operación en curso.

use crate::eventos::{EventoDominio, PayloadTrabajoActualizado};
use r2d2::Pool;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::params;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const MIGRACION_SQL: &str = "CREATE TABLE IF NOT EXISTS trabajos (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    tipo TEXT NOT NULL,
    estado TEXT NOT NULL,
    porcentaje INTEGER NOT NULL DEFAULT 0,
    mensaje TEXT,
    creado_en DATETIME DEFAULT CURRENT_TIMESTAMP,
    actualizado_en DATETIME DEFAULT CURRENT_TIMESTAMP
);";

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EstadoJob {
    Pendiente,
    EnProgreso,
    Completado,
    Fallido,
    Cancelado,
}

impl EstadoJob {
    fn codigo(self) -> &'static str {
        match self {
            Self::Pendiente => "PENDIENTE",
            Self::EnProgreso => "EN_PROGRESO",
            Self::Completado => "COMPLETADO",
            Self::Fallido => "FALLIDO",
            Self::Cancelado => "CANCELADO",
        }
    }

    fn desde_texto(s: &str) -> Self {
        match s {
            "EN_PROGRESO" => Self::EnProgreso,
            "COMPLETADO" => Self::Completado,
            "FALLIDO" => Self::Fallido,
            "CANCELADO" => Self::Cancelado,
            _ => Self::Pendiente,
        }
    }

    fn terminal(self) -> bool {
        matches!(self, Self::Completado | Self::Fallido | Self::Cancelado)
    }
}

#[derive(Debug, serde::Serialize)]
pub struct Job {
    pub id: i64,
    pub tipo: String,
    pub estado: EstadoJob,
    pub porcentaje: i64,
    pub mensaje: Option<String>,
    pub creado_en: String,
    pub actualizado_en: String,
    pub cancelable: bool,
}

/// Asa que una operación larga recibe al crear su trabajo: permite avisar
/// progreso y comprobar si el usuario pidió cancelar, sin que quien hace el
/// trabajo (escaneo, reorganización…) necesite saber nada de SQLite ni de
/// eventos Tauri.
pub struct AsaJob<R: tauri::Runtime = tauri::Wry> {
    id: i64,
    tipo: String,
    ultimo_porcentaje: std::sync::atomic::AtomicI64,
    manager: JobManager<R>,
    cancelado: Arc<AtomicBool>,
}

impl<R: tauri::Runtime> AsaJob<R> {
    pub fn id(&self) -> i64 {
        self.id
    }

    pub fn cancelado(&self) -> bool {
        self.cancelado.load(Ordering::Relaxed)
    }

    /// Actualiza progreso en memoria y trata de persistirlo en SQLite sin
    /// abortar el trabajo ante un fallo transitorio de disco/base de datos.
    pub fn progreso(&self, porcentaje: i64, mensaje: impl Into<String>) {
        let _ = self.progreso_persistido(porcentaje, mensaje);
    }

    /// Variante observable que distingue progreso reportado en memoria de
    /// progreso efectivamente persistido en SQLite.
    pub fn progreso_persistido(
        &self,
        porcentaje: i64,
        mensaje: impl Into<String>,
    ) -> Result<bool, String> {
        let pct = porcentaje.clamp(0, 100);
        self.ultimo_porcentaje.store(pct, Ordering::Relaxed);
        self.manager.actualizar(
            self.id,
            &self.tipo,
            EstadoJob::EnProgreso,
            pct,
            Some(mensaje.into()),
        )
    }

    fn finalizar(&self, estado: EstadoJob, porcentaje: i64, mensaje: String) {
        // Solo retira la bandera de cancelación si SQLite confirmó la
        // transición (Ok(true)) o la fila ya estaba terminal (Ok(false)).
        // Si la persistencia falla (Err), se conserva para que el usuario
        // pueda seguir solicitando cancelación en esta sesión.
        if self
            .manager
            .actualizar(self.id, &self.tipo, estado, porcentaje, Some(mensaje))
            .is_ok()
        {
            self.manager
                .cancelaciones
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&self.id);
        }
    }

    pub fn completar(&self, mensaje: impl Into<String>) {
        self.ultimo_porcentaje.store(100, Ordering::Relaxed);
        self.finalizar(EstadoJob::Completado, 100, mensaje.into());
    }

    pub fn fallar(&self, mensaje: impl Into<String>) {
        let pct = self.ultimo_porcentaje.load(Ordering::Relaxed);
        self.finalizar(EstadoJob::Fallido, pct, mensaje.into());
    }

    /// Se llama cuando el propio trabajo detecta `cancelado() == true` y
    /// decide detenerse (la cancelación nunca interrumpe nada por sí sola).
    pub fn marcar_cancelado(&self, mensaje: impl Into<String>) {
        let pct = self.ultimo_porcentaje.load(Ordering::Relaxed);
        self.finalizar(EstadoJob::Cancelado, pct, mensaje.into());
    }
}

/// Genérico sobre el runtime de Tauri (`R`, por defecto `Wry`, el runtime
/// real) únicamente para poder construirse en pruebas con
/// `tauri::test::mock_app()`, que usa `MockRuntime` en vez de `Wry`; el
/// resto de la app nunca necesita nombrar `R` explícitamente.
pub struct JobManager<R: tauri::Runtime = tauri::Wry> {
    pool: Pool<SqliteConnectionManager>,
    app: tauri::AppHandle<R>,
    cancelaciones: Arc<Mutex<HashMap<i64, Arc<AtomicBool>>>>,
}

impl<R: tauri::Runtime> Clone for JobManager<R> {
    fn clone(&self) -> Self {
        Self {
            pool: self.pool.clone(),
            app: self.app.clone(),
            cancelaciones: self.cancelaciones.clone(),
        }
    }
}

impl<R: tauri::Runtime> JobManager<R> {
    pub fn nuevo(pool: Pool<SqliteConnectionManager>, app: tauri::AppHandle<R>) -> Self {
        Self {
            pool,
            app,
            cancelaciones: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Crea un trabajo (estado inicial PENDIENTE) y devuelve el asa para
    /// reportar su progreso. `tipo` es libre ("Importacion", "Reorganizacion"…).
    pub fn crear(&self, tipo: &str) -> Result<AsaJob<R>, String> {
        let conn = self.pool.get().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO trabajos (tipo, estado, porcentaje) VALUES (?1, ?2, 0)",
            params![tipo, EstadoJob::Pendiente.codigo()],
        )
        .map_err(|e| e.to_string())?;
        let id = conn.last_insert_rowid();
        let bandera = Arc::new(AtomicBool::new(false));
        self.cancelaciones
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, bandera.clone());
        Ok(AsaJob {
            id,
            tipo: tipo.to_string(),
            ultimo_porcentaje: std::sync::atomic::AtomicI64::new(0),
            manager: self.clone(),
            cancelado: bandera,
        })
    }

    fn actualizar(
        &self,
        id: i64,
        tipo: &str,
        estado: EstadoJob,
        porcentaje: i64,
        mensaje: Option<String>,
    ) -> Result<bool, String> {
        let conn = self.pool.get().map_err(|e| {
            let msg = format!("no se pudo obtener conexión para actualizar trabajo #{id}: {e}");
            eprintln!("[jobs] {msg}");
            msg
        })?;
        let pct = porcentaje.clamp(0, 100);
        // No permitir que una actualización tardía sobrescriba un estado terminal.
        let filas = conn
            .execute(
                "UPDATE trabajos SET estado = ?1, porcentaje = ?2, mensaje = ?3,
                 actualizado_en = CURRENT_TIMESTAMP
                 WHERE id = ?4 AND estado NOT IN ('COMPLETADO', 'FALLIDO', 'CANCELADO')",
                params![estado.codigo(), pct, mensaje.as_deref(), id],
            )
            .map_err(|e| {
                let msg = format!("no se pudo persistir estado del trabajo #{id}: {e}");
                eprintln!("[jobs] {msg}");
                msg
            })?;
        if filas == 0 {
            return Ok(false);
        }
        EventoDominio::TrabajoActualizado(PayloadTrabajoActualizado {
            id,
            tipo: tipo.to_string(),
            estado: estado.codigo().to_string(),
            porcentaje: pct,
            mensaje,
        })
        .emitir(&self.app);
        Ok(true)
    }

    /// Elimina trabajos terminales más antiguos que `dias` días.
    pub fn limpiar_antiguos(&self, dias: i64) -> Result<usize, String> {
        let conn = self.pool.get().map_err(|e| e.to_string())?;
        let ventana = format!("-{} days", dias.max(1));
        conn.execute(
            "DELETE FROM trabajos
             WHERE estado IN ('COMPLETADO', 'FALLIDO', 'CANCELADO')
               AND actualizado_en < datetime('now', ?1)",
            params![ventana],
        )
        .map_err(|e| e.to_string())
    }

    /// Pide cancelar un trabajo en curso. No lo detiene por sí solo: el
    /// trabajo debe consultar `AsaJob::cancelado()` entre pasos.
    pub fn solicitar_cancelacion(&self, id: i64) -> bool {
        if let Some(bandera) = self
            .cancelaciones
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
        {
            bandera.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    }

    pub fn listar(&self, limite: i64) -> Result<Vec<Job>, String> {
        let conn = self.pool.get().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, tipo, estado, porcentaje, mensaje, creado_en, actualizado_en
                 FROM trabajos ORDER BY id DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let cancelables: std::collections::HashSet<i64> = self
            .cancelaciones
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .copied()
            .collect();
        let v = stmt
            .query_map(params![limite], |r| {
                let id: i64 = r.get(0)?;
                let estado = EstadoJob::desde_texto(&r.get::<_, String>(2)?);
                Ok(Job {
                    id,
                    tipo: r.get(1)?,
                    estado,
                    porcentaje: r.get(3)?,
                    mensaje: r.get(4)?,
                    creado_en: r.get(5)?,
                    actualizado_en: r.get(6)?,
                    cancelable: !estado.terminal(),
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(v.into_iter()
            .map(|mut j| {
                j.cancelable = j.cancelable && cancelables.contains(&j.id);
                j
            })
            .collect())
    }

    /// Al arrancar: cualquier trabajo que quedó EN_PROGRESO es de una
    /// sesión anterior que murió (cierre forzado, corte de luz) — nadie va
    /// a seguir reportando su progreso, así que se marca como fallido en
    /// vez de quedar "en progreso" para siempre.
    pub fn recuperar_huerfanos(&self) -> Result<usize, String> {
        let conn = self.pool.get().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE trabajos SET estado = ?1, mensaje = 'Interrumpido por un cierre inesperado.'
             WHERE estado = ?2",
            params![EstadoJob::Fallido.codigo(), EstadoJob::EnProgreso.codigo()],
        )
        .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use r2d2_sqlite::SqliteConnectionManager;

    fn manager() -> JobManager<tauri::test::MockRuntime> {
        let manager_conn = SqliteConnectionManager::memory();
        let pool = Pool::new(manager_conn).unwrap();
        {
            let mut conn = pool.get().unwrap();
            crate::db::ejecutar_migraciones(&mut conn).unwrap();
        }
        let app = tauri::test::mock_app();
        JobManager::nuevo(pool, app.handle().clone())
    }

    #[test]
    fn crea_progresa_y_completa_un_trabajo() {
        let m = manager();
        let asa = m.crear("Importacion").unwrap();
        assert!(!asa.cancelado());
        asa.progreso(40, "40 de 100");
        asa.completar("listo");

        let trabajos = m.listar(10).unwrap();
        assert_eq!(trabajos.len(), 1);
        assert_eq!(trabajos[0].estado, EstadoJob::Completado);
        assert_eq!(trabajos[0].porcentaje, 100);
        assert!(
            !trabajos[0].cancelable,
            "un trabajo terminado no se puede cancelar"
        );
    }

    #[test]
    fn cancelacion_es_cooperativa() {
        let m = manager();
        let asa = m.crear("Reorganizacion").unwrap();
        assert!(m.solicitar_cancelacion(asa.id()));
        // La bandera sube, pero NADA se detiene hasta que el propio
        // trabajo la consulte y decida parar.
        assert!(asa.cancelado());
        asa.marcar_cancelado("detenido a mitad");

        let trabajos = m.listar(10).unwrap();
        assert_eq!(trabajos[0].estado, EstadoJob::Cancelado);
        // Pedir cancelar un id que ya no está (terminado y limpiado) no rompe nada.
        assert!(!m.solicitar_cancelacion(asa.id()));
    }

    #[test]
    fn huerfanos_se_marcan_fallidos_al_arrancar() {
        let m = manager();
        let asa = m.crear("Importacion").unwrap();
        asa.progreso(10, "a medias");
        // Simula que el proceso murió aquí: nadie llama completar/fallar.
        drop(asa);

        let n = m.recuperar_huerfanos().unwrap();
        assert_eq!(n, 1);
        let trabajos = m.listar(10).unwrap();
        assert_eq!(trabajos[0].estado, EstadoJob::Fallido);

        // Un segundo arranque no debe reencontrar nada nuevo que marcar: el
        // trabajo ya quedó FALLIDO, no EN_PROGRESO, así que el UPDATE no
        // afecta ninguna fila esta vez.
        assert_eq!(m.recuperar_huerfanos().unwrap(), 0);
    }

    #[test]
    fn fallo_conserva_progreso_y_estado_terminal_no_se_sobrescribe() {
        let m = manager();
        let asa = m.crear("Importacion").unwrap();
        asa.progreso(63, "en curso");
        asa.fallar("error de disco");
        // Una actualización tardía no debe resucitar un trabajo ya fallido.
        asa.progreso(80, "tardío");
        asa.completar("demasiado tarde");

        let trabajos = m.listar(10).unwrap();
        assert_eq!(trabajos[0].estado, EstadoJob::Fallido);
        assert_eq!(trabajos[0].porcentaje, 63);
        assert_eq!(trabajos[0].mensaje.as_deref(), Some("error de disco"));
    }

    #[test]
    fn mutex_envenenado_no_provoca_panico() {
        let m = manager();
        let asa = m.crear("Importacion").unwrap();
        let mutex = m.cancelaciones.clone();
        let _ = std::thread::spawn(move || {
            let _g = mutex.lock().unwrap();
            panic!("envenenamiento intencional");
        })
        .join();

        assert!(m.solicitar_cancelacion(asa.id()));
        assert!(asa.cancelado());
        let lista = m.listar(10).unwrap();
        assert_eq!(lista.len(), 1);
        assert!(lista[0].cancelable);
        asa.marcar_cancelado("cancelado tras poison");
        assert!(!m.solicitar_cancelacion(asa.id()));
    }

    #[test]
    fn error_sqlite_en_transicion_terminal_conserva_bandera() {
        let m = manager();
        let asa = m.crear("Exportacion").unwrap();
        // Fuerza un error SQLite al actualizar la fila en `trabajos`.
        m.pool
            .get()
            .unwrap()
            .execute_batch("DROP TABLE trabajos;")
            .unwrap();

        asa.completar("debería fallar al persistir");
        assert!(
            m.solicitar_cancelacion(asa.id()),
            "si SQLite falla, la bandera de cancelación no debe retirarse"
        );
    }
}
