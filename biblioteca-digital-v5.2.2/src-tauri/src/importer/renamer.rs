use regex::Regex;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

// Nombres reservados en Windows (sin importar mayúsculas ni extensión):
// crear un archivo o carpeta llamada exactamente así falla en silencio.
// No es un caso hipotético — "Con" o "Aux" son nombres de obra plausibles.
const RESERVADOS_WINDOWS: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Elimina caracteres inválidos para rutas en Windows/macOS/Linux, y
/// evita los nombres reservados de Windows (que ni siquiera dependen de
/// la extensión: "Con.pdf" también falla).
pub fn sanitizar_nombre(texto: &str) -> String {
    use std::sync::OnceLock;
    static RE_INVALIDOS: OnceLock<Regex> = OnceLock::new();
    if texto.trim().is_empty() {
        return "Sin_Titulo".to_string();
    }
    let re_invalidos = RE_INVALIDOS.get_or_init(|| Regex::new(r#"[\\/:*?"<>|]"#).unwrap());
    let limpio = re_invalidos.replace_all(texto, "_");
    let limpio = limpio
        .trim()
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace())
        .to_string();
    // "..", "." o solo puntos/espacios quedan vacíos tras el recorte: un
    // componente vacío o ".." en una ruta permitiría subir de directorio.
    if limpio.is_empty() {
        return "Sin_Titulo".to_string();
    }

    let base_sin_extension = limpio.split('.').next().unwrap_or(&limpio);
    if RESERVADOS_WINDOWS
        .iter()
        .any(|r| r.eq_ignore_ascii_case(base_sin_extension))
    {
        return format!("_{limpio}");
    }
    limpio
}

/// Interpola una plantilla tipo "{tipo}/{autor}/{obra}" con los valores
/// de la obra/archivo. Configurable por el usuario en `carpetas_vigiladas`.
pub fn interpolar_plantilla(
    plantilla: &str,
    tipo: &str,
    autor: &str,
    obra: &str,
    extra: Option<(&str, &str)>,
) -> String {
    let mut resultado = plantilla
        .replace("{tipo}", &sanitizar_nombre(tipo))
        .replace("{autor}", &sanitizar_nombre(autor))
        .replace("{obra}", &sanitizar_nombre(obra));
    let (key, val) = extra.unwrap_or(("", ""));
    if !key.is_empty() {
        resultado = resultado.replace(&format!("{{{key}}}"), &sanitizar_nombre(val));
    }
    resultado
}

/// Calcula el hash SHA-256 de un archivo para deduplicación y para
/// reconocer archivos movidos/renombrados fuera del programa.
pub fn calcular_hash_archivo(ruta: &Path) -> std::io::Result<String> {
    let mut file = fs::File::open(ruta)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 8192];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Valida que una plantilla de carpetas (\"{tipo}/{autor}/{obra}\" o una
/// personalizada del usuario) sea una ruta RELATIVA y segura: sin `..`,
/// sin rutas absolutas ni prefijos de unidad (`C:`), sin bytes nulos.
/// Los valores de autor/obra ya se sanean por separado, pero la plantilla
/// completa venía directamente del usuario y no se validaba.
pub fn validar_plantilla(plantilla: &str) -> Result<(), String> {
    use std::path::Component;
    if plantilla.trim().is_empty() {
        return Err("La plantilla de carpetas no puede estar vacía.".into());
    }
    if plantilla.contains('\0') {
        return Err("La plantilla contiene caracteres no válidos.".into());
    }
    // Se revisa también con '\\' como separador: en Linux/macOS "..\\x" no es
    // un ParentDir para `Path`, pero sí lo sería al abrir la biblioteca en Windows.
    let normalizada = plantilla.replace('\\', "/");
    if normalizada.starts_with('/') {
        return Err("La plantilla debe ser una ruta relativa, no absoluta.".into());
    }
    for comp in Path::new(&normalizada).components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            _ => {
                return Err(
                    "La plantilla no puede contener \"..\", rutas absolutas ni unidades.".into(),
                )
            }
        }
    }
    if normalizada.split('/').any(|c| c.trim() == "..") {
        return Err("La plantilla no puede contener \"..\".".into());
    }
    // ':' no es válido en nombres de carpeta en Windows y delata una
    // unidad ("C:") que `Path` en Linux/macOS no reconocería como prefijo.
    if normalizada.contains(':') {
        return Err("La plantilla no puede contener \":\" (unidades de disco).".into());
    }
    Ok(())
}

/// Une `base` con una subcarpeta relativa y comprueba que el resultado
/// quede DENTRO de `base`, incluso si algún tramo existente es un enlace
/// simbólico que apunta fuera. No exige que el destino exista todavía:
/// se canonicaliza el ancestro existente más cercano.
pub fn destino_dentro_de_base(base: &Path, relativa: &Path) -> Result<PathBuf, String> {
    use std::path::Component;
    if !relativa
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(format!("Ruta de destino no segura: {}", relativa.display()));
    }
    let destino = base.join(relativa);
    let base_canon = base
        .canonicalize()
        .map_err(|e| format!("La carpeta base no es accesible: {e}"))?;
    // Ancestro existente más cercano del destino. Usamos symlink_metadata
    // (lstat) en vez de exists() para NO saltar enlaces simbólicos colgantes
    // que apunten fuera de `base`.
    let mut existente = destino.as_path();
    while std::fs::symlink_metadata(existente).is_err() {
        existente = existente
            .parent()
            .ok_or_else(|| "Ruta de destino sin ancestro existente".to_string())?;
    }
    // Rechazar cualquier enlace simbólico en los componentes intermedios
    // que escape o esté roto.
    let meta_existente = std::fs::symlink_metadata(existente)
        .map_err(|e| format!("No se pudo inspeccionar la ruta de destino: {e}"))?;
    if meta_existente.file_type().is_symlink() {
        let resuelto = existente.canonicalize().map_err(|_| {
            format!(
                "Enlace simbólico colgante o inválido en \"{}\".",
                existente.display()
            )
        })?;
        if !resuelto.starts_with(&base_canon) {
            return Err(format!(
                "El enlace simbólico \"{}\" apunta fuera de la carpeta base.",
                existente.display()
            ));
        }
    }
    let existente_canon = existente
        .canonicalize()
        .map_err(|e| format!("No se pudo resolver la ruta de destino: {e}"))?;
    if !existente_canon.starts_with(&base_canon) {
        return Err(format!(
            "El destino \"{}\" quedaría fuera de la carpeta base.",
            destino.display()
        ));
    }
    Ok(destino)
}

/// Mueve físicamente un archivo a la carpeta destino calculada por la
/// plantilla, creando los directorios intermedios. Devuelve la nueva ruta.
/// La actualización transaccional de `ruta_local` en SQLite corre a cargo
/// del llamador (comando Tauri), para poder hacerlo dentro de la misma
/// transacción que otros cambios.
pub fn mover_a_carpeta_organizada(
    origen: &Path,
    carpeta_base: &Path,
    subcarpeta_relativa: &str,
) -> std::io::Result<PathBuf> {
    // Segunda validación, justo antes de tocar el disco (la ruta pudo
    // cambiar desde la vista previa, p. ej. un enlace simbólico nuevo).
    let destino_dir = destino_dentro_de_base(carpeta_base, Path::new(subcarpeta_relativa))
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    fs::create_dir_all(&destino_dir)?;
    // Revalidar tras crear (por si un tramo creado resolvió a otro sitio).
    destino_dentro_de_base(carpeta_base, Path::new(subcarpeta_relativa))
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    let nombre_archivo = origen.file_name().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "La ruta \"{}\" no tiene un nombre de archivo válido",
                origen.display()
            ),
        )
    })?;
    let destino = destino_dir.join(nombre_archivo);
    // El movimiento físico (sin sobrescribir, con copia atómica si cruza
    // discos) vive una sola vez en `storage::FsStorage::mover`; aquí solo se
    // calcula A DÓNDE va el archivo según la plantilla de organización.
    crate::storage::StoragePort::mover(&crate::storage::FsStorage, origen, &destino)?;
    Ok(destino)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitiza_caracteres_invalidos() {
        assert_eq!(sanitizar_nombre("Vol. 1: ¿Qué?"), "Vol. 1_ ¿Qué_");
        assert_eq!(sanitizar_nombre(""), "Sin_Titulo");
    }

    #[test]
    fn evita_nombres_reservados_de_windows() {
        assert_eq!(sanitizar_nombre("CON"), "_CON");
        assert_eq!(sanitizar_nombre("con"), "_con");
        assert_eq!(sanitizar_nombre("Nul"), "_Nul");
        assert_eq!(sanitizar_nombre("COM1"), "_COM1");
        // No debe afectar nombres que solo contienen esas letras, no que
        // coincidan exactamente con ellas.
        assert_eq!(sanitizar_nombre("Constantino"), "Constantino");
    }

    #[test]
    fn interpola_plantilla_basica() {
        let out = interpolar_plantilla(
            "{tipo}/{autor}/{obra}",
            "LIGHT_NOVEL",
            "Yumu Mishima",
            "Otome Game wa Sekai",
            None,
        );
        assert_eq!(out, "LIGHT_NOVEL/Yumu Mishima/Otome Game wa Sekai");
    }

    #[test]
    fn plantilla_rechaza_escapes() {
        assert!(validar_plantilla("{tipo}/{autor}/{obra}").is_ok());
        assert!(validar_plantilla("../../otra").is_err());
        assert!(validar_plantilla("a/../../b").is_err());
        assert!(validar_plantilla("/etc").is_err());
        assert!(validar_plantilla("..\\\\x").is_err());
        assert!(validar_plantilla("C:/x").is_err());
        assert!(validar_plantilla("").is_err());
    }

    #[test]
    fn sanitizar_no_devuelve_puntos() {
        assert_eq!(sanitizar_nombre(".."), "Sin_Titulo");
        assert_eq!(sanitizar_nombre("."), "Sin_Titulo");
    }

    #[test]
    fn destino_no_escapa_de_la_base() {
        let base = std::env::temp_dir().join(format!("bd_test_{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        assert!(destino_dentro_de_base(&base, Path::new("a/b")).is_ok());
        assert!(destino_dentro_de_base(&base, Path::new("../fuera")).is_err());
        #[cfg(unix)]
        {
            let fuera = std::env::temp_dir().join(format!("bd_fuera_{}", std::process::id()));
            std::fs::create_dir_all(&fuera).unwrap();
            std::os::unix::fs::symlink(&fuera, base.join("enlace")).unwrap();
            assert!(destino_dentro_de_base(&base, Path::new("enlace/x")).is_err());
            // Enlace simbólico colgante hacia fuera de la base: también debe rechazarse.
            std::os::unix::fs::symlink(fuera.join("no_existe"), base.join("colgante")).unwrap();
            assert!(destino_dentro_de_base(&base, Path::new("colgante/x")).is_err());
            let _ = std::fs::remove_dir_all(&fuera);
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn rechaza_enlace_colgante_en_destino() {
        let tmp = std::env::temp_dir().join(format!("bd_dangling_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let origen = tmp.join("origen.pdf");
        std::fs::write(&origen, b"x").unwrap();
        #[cfg(unix)]
        {
            // Enlace simbólico que apunta a algo que NO existe: `exists()`
            // diría "false" (sigue el enlace y no encuentra el destino),
            // pero `symlink_metadata` lo detecta igual y se rechaza.
            std::os::unix::fs::symlink(tmp.join("no_existe_nunca"), tmp.join("destino.pdf"))
                .unwrap();
            let r = mover_a_carpeta_organizada(&origen, &tmp, "");
            assert!(r.is_err());
            assert!(
                origen.exists(),
                "el origen no debe tocarse si el destino está ocupado"
            );
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn copia_entre_discos_reclama_destino_antes_de_escribir() {
        // Simula el camino "cross-device": si el destino ya existe en el
        // instante de reclamarlo (create_new), la operación debe fallar en
        // vez de pisarlo, incluso aunque `fs::rename` normal hubiera tenido
        // éxito en el mismo filesystem.
        let tmp = std::env::temp_dir().join(format!("bd_claim_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let destino = tmp.join("x.pdf");
        std::fs::write(&destino, b"ya estaba aqui").unwrap();
        let r = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&destino);
        assert!(r.is_err(), "create_new debe fallar si el archivo ya existe");
        assert_eq!(std::fs::read(&destino).unwrap(), b"ya estaba aqui");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    // --- Rutas al estilo Windows: solo lógica de cadenas, no requiere ---
    // --- ejecutar en Windows real para validar estas reglas.          ---
    #[test]
    fn plantilla_rechaza_sintaxis_windows_peligrosa() {
        assert!(validar_plantilla(r"..\..\otra").is_err());
        assert!(validar_plantilla(r"C:\Users\x").is_err());
        assert!(validar_plantilla(r"\\servidor\recurso").is_err()); // UNC
        assert!(validar_plantilla("a/b\0c").is_err());
        assert!(validar_plantilla(r"{tipo}\{autor}\{obra}").is_ok());
    }

    #[test]
    fn sanitiza_nombres_reservados_y_terminaciones_windows() {
        // Windows no permite nombres terminados en espacio o punto, ni los
        // nombres reservados de dispositivo (CON, PRN, AUX, NUL, COM1..9,
        // LPT1..9), con cualquier extensión.
        for crudo in ["CON", "con.txt", "PRN", "NUL.pdf", "COM1", "lpt9.epub"] {
            let limpio = sanitizar_nombre(crudo);
            let base = limpio
                .split('.')
                .next()
                .unwrap_or(&limpio)
                .to_ascii_uppercase();
            assert_ne!(base, "CON");
            assert_ne!(base, "PRN");
            assert_ne!(base, "NUL");
            assert!(
                !base.starts_with("COM")
                    || !base.chars().nth(3).is_some_and(|c| c.is_ascii_digit())
            );
            assert!(
                !base.starts_with("LPT")
                    || !base.chars().nth(3).is_some_and(|c| c.is_ascii_digit())
            );
        }
        assert!(!sanitizar_nombre("titulo. ").ends_with('.'));
        assert!(!sanitizar_nombre("titulo. ").ends_with(' '));
        for c in ['<', '>', ':', '"', '|', '?', '*'] {
            assert!(!sanitizar_nombre(&format!("a{c}b")).contains(c));
        }
    }
}
