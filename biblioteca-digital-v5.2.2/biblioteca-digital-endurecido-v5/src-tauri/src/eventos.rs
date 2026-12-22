//! Catálogo único de eventos internos que la app emite hacia el frontend.
//!
//! Antes cada módulo (`watcher`, `telegram`, ahora `jobs`) llamaba
//! `app_handle.emit("algun-string", payload)` por su cuenta: el nombre y la
//! forma del payload de cada evento solo existían, de hecho, en el sitio
//! donde se emitía. Este módulo es el único lugar que declara qué eventos
//! existen en la app y qué llevan; emitir uno nuevo en código futuro debería
//! pasar por aquí (añadir una variante) en vez de llamar a `emit` a mano con
//! una cadena suelta.
//!
//! Los nombres de los eventos ya existentes (`watcher-*`, `telegram-*`) se
//! conservan EXACTAMENTE igual que antes de este módulo: el frontend ya los
//! escucha por ese nombre y no hace falta tocarlo.

use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};

#[derive(Clone, Serialize)]
pub struct PayloadArchivoRenombrado {
    pub ruta_anterior: String,
    pub ruta_nueva: String,
}

#[derive(Clone, Serialize)]
pub struct PayloadArchivoEliminado {
    pub ruta: String,
}

#[derive(Clone, Serialize)]
pub struct PayloadReorganizacionAutomatica {
    pub carpeta: String,
    pub movidos: i64,
    pub errores: Vec<String>,
}

#[derive(Clone, Serialize)]
pub struct PayloadTrabajoActualizado {
    pub id: i64,
    pub tipo: String,
    pub estado: String,
    pub porcentaje: i64,
    pub mensaje: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct PayloadArchivosNuevosIndexados {
    pub carpeta: String,
    pub archivos_nuevos: i64,
    pub obras_creadas: i64,
}

#[derive(Clone, Serialize)]
pub struct PayloadTelegramArchivoRecibido {
    pub nombre: String,
    pub archivos_nuevos: i64,
}

#[derive(Clone, Serialize)]
pub struct PayloadPapelera {
    pub ruta: String,
}

/// Todo evento que la app puede emitir hacia el frontend vive como una
/// variante de este enum. `nombre()` es la cadena que `listen(...)` espera
/// del lado de React; se mantiene estable aunque cambie la forma del
/// payload de una variante.
pub enum EventoDominio {
    ArchivoRenombrado(PayloadArchivoRenombrado),
    ArchivoEliminado(PayloadArchivoEliminado),
    ArchivosNuevosIndexados(PayloadArchivosNuevosIndexados),
    ReorganizacionAutomatica(PayloadReorganizacionAutomatica),
    TelegramArchivoRecibido(PayloadTelegramArchivoRecibido),
    TrabajoActualizado(PayloadTrabajoActualizado),
    ArchivoEnviadoAPapelera(PayloadPapelera),
    ArchivoRestauradoDePapelera(PayloadPapelera),
}

impl EventoDominio {
    pub fn nombre(&self) -> &'static str {
        match self {
            Self::ArchivoRenombrado(_) => "watcher-archivo-renombrado",
            Self::ArchivoEliminado(_) => "watcher-archivo-eliminado",
            Self::ArchivosNuevosIndexados(_) => "watcher-archivos-nuevos",
            Self::ReorganizacionAutomatica(_) => "watcher-reorganizacion-automatica",
            Self::TelegramArchivoRecibido(_) => "telegram-archivo-recibido",
            Self::TrabajoActualizado(_) => "trabajo-actualizado",
            Self::ArchivoEnviadoAPapelera(_) => "archivo-enviado-a-papelera",
            Self::ArchivoRestauradoDePapelera(_) => "archivo-restaurado-de-papelera",
        }
    }

    /// Emite el evento; un fallo de emisión (ventana cerrada, etc.) se
    /// ignora deliberadamente, igual que hacían los `emit` sueltos de antes.
    /// Genérico sobre el runtime de Tauri para poder probarse con
    /// `tauri::test::MockRuntime`; en la app real `R` siempre es `Wry`.
    pub fn emitir<R: Runtime>(&self, app: &AppHandle<R>) {
        let nombre = self.nombre();
        let _ = match self {
            Self::ArchivoRenombrado(p) => app.emit(nombre, p),
            Self::ArchivoEliminado(p) => app.emit(nombre, p),
            Self::ArchivosNuevosIndexados(p) => app.emit(nombre, p),
            Self::ReorganizacionAutomatica(p) => app.emit(nombre, p),
            Self::TelegramArchivoRecibido(p) => app.emit(nombre, p),
            Self::TrabajoActualizado(p) => app.emit(nombre, p),
            Self::ArchivoEnviadoAPapelera(p) => app.emit(nombre, p),
            Self::ArchivoRestauradoDePapelera(p) => app.emit(nombre, p),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres_de_eventos_existentes_no_cambian() {
        // Congela los nombres que el frontend ya escucha: si algo renombra
        // una variante por error, este test lo marca antes de que rompa
        // silenciosamente un `listen(...)` en React.
        assert_eq!(
            EventoDominio::ArchivoRenombrado(PayloadArchivoRenombrado {
                ruta_anterior: String::new(),
                ruta_nueva: String::new(),
            })
            .nombre(),
            "watcher-archivo-renombrado"
        );
        assert_eq!(
            EventoDominio::ArchivoEliminado(PayloadArchivoEliminado {
                ruta: String::new()
            })
            .nombre(),
            "watcher-archivo-eliminado"
        );
        assert_eq!(
            EventoDominio::ArchivosNuevosIndexados(PayloadArchivosNuevosIndexados {
                carpeta: String::new(),
                archivos_nuevos: 0,
                obras_creadas: 0,
            })
            .nombre(),
            "watcher-archivos-nuevos"
        );
        assert_eq!(
            EventoDominio::ReorganizacionAutomatica(PayloadReorganizacionAutomatica {
                carpeta: String::new(),
                movidos: 0,
                errores: vec![],
            })
            .nombre(),
            "watcher-reorganizacion-automatica"
        );
        assert_eq!(
            EventoDominio::TelegramArchivoRecibido(PayloadTelegramArchivoRecibido {
                nombre: String::new(),
                archivos_nuevos: 0,
            })
            .nombre(),
            "telegram-archivo-recibido"
        );
    }
}
