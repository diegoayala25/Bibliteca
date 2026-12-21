//! Storage Engine: punto único para operar sobre los archivos físicos de la
//! biblioteca (verificar, mover, enviar a papelera, relocalizar).
//!
//! Principios:
//! - La identidad de un archivo es su CONTENIDO (SHA-256), no su ruta: si el
//!   archivo se mueve o renombra fuera de la app se puede reencontrar.
//! - Nada destructivo es irreversible por defecto: borrar = mover a papelera.
//! - Nunca se sobrescribe un archivo existente.
//! - Primero se actualiza la base de datos y después el disco, de modo que
//!   un fallo deja archivos sin indexar (seguro), nunca registros que
//!   apunten a archivos perdidos.

pub mod integridad;
pub mod rango;

use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq, Clone, Copy, serde::Serialize)]
pub enum EstadoArchivo {
    Ok,
    Faltante,
    Modificado,
    NoEsArchivo,
}

/// Puerto de almacenamiento: permite sustituir el sistema de archivos real
/// por otro backend (o por un doble de pruebas) sin tocar la lógica.
pub trait StoragePort: Send + Sync {
    fn hash(&self, ruta: &Path) -> io::Result<String>;
    /// Comprueba existencia y, si se indica, tamaño esperado y/o hash.
    fn verificar(&self, ruta: &Path, tamano: Option<i64>, hash: Option<&str>) -> EstadoArchivo;
    /// Mueve sin sobrescribir (con copia+verificación si cruza discos).
    fn mover(&self, origen: &Path, destino: &Path) -> io::Result<()>;
    /// Mueve a la papelera con un nombre único y devuelve la ruta final.
    fn a_papelera(&self, ruta: &Path, papelera: &Path, etiqueta: &str) -> io::Result<PathBuf>;
}

#[derive(Default, Clone, Copy)]
pub struct FsStorage;

impl StoragePort for FsStorage {
    fn hash(&self, ruta: &Path) -> io::Result<String> {
        crate::importer::renamer::calcular_hash_archivo(ruta)
    }

    fn verificar(&self, ruta: &Path, tamano: Option<i64>, hash: Option<&str>) -> EstadoArchivo {
        // `symlink_metadata` (lstat): un enlace simbólico hacia un archivo
        // regular NO debe tratarse automáticamente como archivo válido.
        let Ok(meta) = std::fs::symlink_metadata(ruta) else {
            return EstadoArchivo::Faltante;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            return EstadoArchivo::NoEsArchivo;
        }
        if let Some(t) = tamano {
            if t >= 0 && meta.len() != t as u64 {
                return EstadoArchivo::Modificado;
            }
        }
        if let Some(h) = hash {
            match self.hash(ruta) {
                Ok(real) if real.eq_ignore_ascii_case(h) => {}
                Ok(_) => return EstadoArchivo::Modificado,
                Err(_) => return EstadoArchivo::Faltante,
            }
        }
        EstadoArchivo::Ok
    }

    fn mover(&self, origen: &Path, destino: &Path) -> io::Result<()> {
        if let Some(padre) = destino.parent() {
            std::fs::create_dir_all(padre)?;
        }
        // `symlink_metadata` (lstat) en vez de `exists()`: un enlace simbólico
        // colgante en el destino no debe tratarse como "no existe".
        if std::fs::symlink_metadata(destino).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("Ya existe \"{}\"", destino.display()),
            ));
        }
        // Nota de seguridad (TOCTOU): entre el chequeo de arriba y `rename`
        // queda una ventana que, de forma portable con `std`, no se puede
        // cerrar del todo (exigiría `renameat2(RENAME_NOREPLACE)` en Linux y
        // un equivalente distinto en Windows/macOS). Se acepta como riesgo
        // residual documentado: requiere que algo con acceso de escritura al
        // disco local gane esa carrera exacta.
        if let Err(e) = std::fs::rename(origen, destino) {
            // "cross-device link": origen y destino están en discos distintos.
            // Código nativo 18 (EXDEV) en Linux/macOS, 17 en Windows.
            if !matches!(e.raw_os_error(), Some(18) | Some(17)) {
                return Err(e);
            }
            // Aquí SÍ se cierra la ventana: el destino se reclama en modo
            // exclusivo (`create_new`) antes de escribir nada en él, así que
            // ninguna otra operación de la propia app puede tomar el mismo
            // nombre mientras se copia.
            let mut destino_file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(destino)
                .map_err(|e| {
                    io::Error::new(
                        e.kind(),
                        format!(
                            "No se pudo reservar el destino \"{}\": {e}",
                            destino.display()
                        ),
                    )
                })?;
            let mut origen_file = std::fs::File::open(origen)?;
            if let Err(e) = io::copy(&mut origen_file, &mut destino_file) {
                drop(destino_file);
                let _ = std::fs::remove_file(destino);
                return Err(e);
            }
            destino_file.sync_all()?;
            drop(destino_file);
            std::fs::remove_file(origen)?;
        }
        Ok(())
    }

    fn a_papelera(&self, ruta: &Path, papelera: &Path, etiqueta: &str) -> io::Result<PathBuf> {
        let nombre = ruta
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let destino = papelera.join(format!("{etiqueta}__{nombre}"));
        self.mover(ruta, &destino)?;
        Ok(destino)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifica_estados() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("a.pdf");
        std::fs::write(&f, b"hola").unwrap();
        let s = FsStorage;
        let h = s.hash(&f).unwrap();
        assert_eq!(s.verificar(&f, Some(4), Some(&h)), EstadoArchivo::Ok);
        assert_eq!(s.verificar(&f, Some(5), None), EstadoArchivo::Modificado);
        assert_eq!(s.verificar(&f, None, Some("00")), EstadoArchivo::Modificado);
        assert_eq!(
            s.verificar(&tmp.path().join("x"), None, None),
            EstadoArchivo::Faltante
        );
        assert_eq!(
            s.verificar(tmp.path(), None, None),
            EstadoArchivo::NoEsArchivo
        );
        #[cfg(unix)]
        {
            let enlace_valido = tmp.path().join("link_ok.pdf");
            std::os::unix::fs::symlink(&f, &enlace_valido).unwrap();
            assert_eq!(
                s.verificar(&enlace_valido, None, None),
                EstadoArchivo::NoEsArchivo,
                "un enlace simbólico hacia un archivo regular no es válido"
            );
            let enlace_colgante = tmp.path().join("link_roto.pdf");
            std::os::unix::fs::symlink(tmp.path().join("no_existe.pdf"), &enlace_colgante)
                .unwrap();
            assert_eq!(
                s.verificar(&enlace_colgante, None, None),
                EstadoArchivo::NoEsArchivo,
                "un enlace simbólico colgante debe rechazarse"
            );
        }
    }

    #[test]
    fn mover_no_sobrescribe() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("sub/b"));
        std::fs::write(&a, b"1").unwrap();
        FsStorage.mover(&a, &b).unwrap();
        assert!(!a.exists() && b.exists());
        std::fs::write(&a, b"2").unwrap();
        assert!(FsStorage.mover(&a, &b).is_err());
        assert_eq!(std::fs::read(&b).unwrap(), b"1");
    }
}
