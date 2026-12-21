//! Cifrado en reposo de secretos (token de Telegram) con AES-256-GCM.
//!
//! La clave vive en un archivo `secret.key` (permisos 0600 en Unix) dentro
//! del directorio de datos de la app, SEPARADO de la base SQLite. Protege
//! contra copiar o respaldar solo el `.db`; no protege contra malware con
//! acceso de lectura a todo el directorio del usuario (para eso haría falta
//! el almacén de credenciales del sistema operativo).

use aes_gcm::aead::{Aead, KeyInit, OsRng};
use aes_gcm::{AeadCore, Aes256Gcm, Key, Nonce};
use base64::Engine;
use std::path::Path;

const PREFIJO: &str = "enc1:";

pub struct Secretos {
    cifrador: Aes256Gcm,
}

impl Secretos {
    /// Carga la clave de `dir/secret.key` o la crea de forma exclusiva y
    /// atómica si aún no existe. Si el archivo existe pero está corrupto
    /// (tamaño distinto de 32 bytes) o no se puede leer (permisos/IO), NO lo
    /// sobrescribe silenciosamente: devuelve un error para evitar perder el
    /// acceso a los secretos ya cifrados.
    pub fn cargar_o_crear(dir: &Path) -> anyhow::Result<Self> {
        let ruta = dir.join("secret.key");
        match std::fs::symlink_metadata(&ruta) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_file() {
                    anyhow::bail!(
                        "La ruta de la clave ({}) no es un archivo regular (se rechazan enlaces simbólicos).",
                        ruta.display()
                    );
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if meta.permissions().mode() & 0o077 != 0 {
                        let permisos = std::fs::Permissions::from_mode(0o600);
                        std::fs::set_permissions(&ruta, permisos).map_err(|e| {
                            anyhow::anyhow!(
                                "La clave ({}) tiene permisos inseguros y no se pudieron restringir a 0600: {e}",
                                ruta.display()
                            )
                        })?;
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                anyhow::bail!(
                    "No se pudo inspeccionar la clave de cifrado ({}): {e}",
                    ruta.display()
                );
            }
        }
        let bytes: Vec<u8> = match std::fs::read(&ruta) {
            Ok(b) if b.len() == 32 => b,
            Ok(b) => {
                anyhow::bail!(
                    "La clave de cifrado ({}) está corrupta (se esperaban 32 bytes, hay {}). No se sobrescribe automáticamente para no perder secretos existentes.",
                    ruta.display(),
                    b.len()
                );
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let clave = Aes256Gcm::generate_key(OsRng);
                let creacion = {
                    let mut opts = std::fs::OpenOptions::new();
                    opts.write(true).create_new(true);
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::OpenOptionsExt;
                        opts.mode(0o600);
                    }
                    opts.open(&ruta)
                };
                match creacion {
                    Ok(mut f) => {
                        use std::io::Write;
                        f.write_all(&clave)?;
                        f.sync_all()?;
                        clave.to_vec()
                    }
                    // Carrera entre dos instancias arrancando a la vez: la otra
                    // ya creó la clave de forma exclusiva, así que se carga.
                    Err(e2) if e2.kind() == std::io::ErrorKind::AlreadyExists => {
                        let b = std::fs::read(&ruta)?;
                        if b.len() != 32 {
                            anyhow::bail!(
                                "La clave de cifrado ({}) recién creada tiene tamaño inválido ({} bytes).",
                                ruta.display(),
                                b.len()
                            );
                        }
                        b
                    }
                    Err(e2) => return Err(e2.into()),
                }
            }
            Err(e) => {
                anyhow::bail!(
                    "No se pudo leer la clave de cifrado ({}): {e}. No se regenera automáticamente.",
                    ruta.display()
                );
            }
        };
        Ok(Self {
            cifrador: Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&bytes)),
        })
    }

    pub fn cifrar(&self, texto: &str) -> anyhow::Result<String> {
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ct = self
            .cifrador
            .encrypt(&nonce, texto.as_bytes())
            .map_err(|e| anyhow::anyhow!("no se pudo cifrar: {e}"))?;
        let mut todo = nonce.to_vec();
        todo.extend(ct);
        Ok(format!(
            "{PREFIJO}{}",
            base64::engine::general_purpose::STANDARD.encode(todo)
        ))
    }

    /// Devuelve `(texto, era_texto_plano)`. Valores sin prefijo son legado
    /// (guardados antes de existir el cifrado) y se devuelven tal cual.
    pub fn descifrar(&self, valor: &str) -> Option<(String, bool)> {
        let Some(b64) = valor.strip_prefix(PREFIJO) else {
            return Some((valor.to_string(), true));
        };
        let datos = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
        if datos.len() < 13 {
            return None;
        }
        let (nonce, ct) = datos.split_at(12);
        let claro = self.cifrador.decrypt(Nonce::from_slice(nonce), ct).ok()?;
        Some((String::from_utf8(claro).ok()?, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cifra_descifra_y_detecta_legado() {
        let tmp = tempfile::tempdir().unwrap();
        let s = Secretos::cargar_o_crear(tmp.path()).unwrap();
        let c = s.cifrar("123:ABC-token").unwrap();
        assert!(c.starts_with("enc1:") && !c.contains("ABC"));
        assert_eq!(s.descifrar(&c), Some(("123:ABC-token".into(), false)));
        assert_eq!(s.descifrar("123:plano"), Some(("123:plano".into(), true)));
        // misma clave tras reabrir
        let s2 = Secretos::cargar_o_crear(tmp.path()).unwrap();
        assert_eq!(s2.descifrar(&c).unwrap().0, "123:ABC-token");
        // clave distinta no descifra
        let otro = tempfile::tempdir().unwrap();
        assert_eq!(
            Secretos::cargar_o_crear(otro.path()).unwrap().descifrar(&c),
            None
        );
    }

    #[test]
    fn clave_corrupta_no_se_sobrescribe() {
        let tmp = tempfile::tempdir().unwrap();
        let ruta = tmp.path().join("secret.key");
        std::fs::write(&ruta, b"corrupta").unwrap();
        let res = Secretos::cargar_o_crear(tmp.path());
        assert!(res.is_err(), "una clave corrupta debe devolver error");
        assert_eq!(
            std::fs::read(&ruta).unwrap(),
            b"corrupta",
            "no debe sobrescribirse silenciosamente"
        );
    }

    #[cfg(unix)]
    #[test]
    fn rechaza_enlace_simbolico_y_endurece_permisos() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real.key");
        std::fs::write(&real, [7u8; 32]).unwrap();
        let enlace = tmp.path().join("secret.key");
        std::os::unix::fs::symlink(&real, &enlace).unwrap();
        assert!(Secretos::cargar_o_crear(tmp.path()).is_err());

        std::fs::remove_file(&enlace).unwrap();
        std::fs::rename(&real, &enlace).unwrap();
        std::fs::set_permissions(&enlace, std::fs::Permissions::from_mode(0o644)).unwrap();
        let _ = Secretos::cargar_o_crear(tmp.path()).unwrap();
        let mode = std::fs::symlink_metadata(&enlace)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "debe quedar restringida a 0600");
    }
}
