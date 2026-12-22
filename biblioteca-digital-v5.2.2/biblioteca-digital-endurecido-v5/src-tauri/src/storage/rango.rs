//! Lectura parcial de archivos ("por bloques"): sirve un rango de bytes sin
//! cargar el archivo entero en memoria. Usado por el lector de PDF a través
//! de `PDFDataRangeTransport` (pdf.js), para no volcar documentos grandes
//! completos en la WebView.
//!
//! Esta función es deliberadamente "tonta" (no comprueba permisos ni
//! pertenencia a la biblioteca): esa comprobación vive en el comando Tauri
//! que la llama (`verificar_archivo_registrado`), igual que el resto de
//! comandos de lectura.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Tope por petición de rango: una página de PDF razonable cabe en esto de
/// sobra; más que eso indicaría un patrón de uso anómalo (o un intento de
/// usar este comando para volcar el archivo entero en trozos grandes).
pub const MAX_BYTES_RANGO: i64 = 2 * 1024 * 1024;

/// Lee hasta `longitud` bytes de `ruta` a partir de `inicio`, recortando al
/// tamaño real del archivo. Si `inicio` cae en o después del final, devuelve
/// un vector vacío (no es un error: pdf.js puede pedir rangos así al
/// estimar dónde está el final del archivo).
pub fn leer_rango(ruta: &Path, inicio: i64, longitud: i64) -> Result<Vec<u8>, String> {
    if inicio < 0 || longitud <= 0 {
        return Err("Rango de lectura inválido.".into());
    }
    if longitud > MAX_BYTES_RANGO {
        return Err(format!(
            "Máximo {} KB por lectura de rango.",
            MAX_BYTES_RANGO / 1024
        ));
    }
    let mut f = std::fs::File::open(ruta)
        .map_err(|e| format!("No se pudo abrir \"{}\": {e}", ruta.display()))?;
    let meta = f.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("La ruta no corresponde a un archivo regular.".into());
    }
    let tam = meta.len() as i64;
    if inicio >= tam {
        return Ok(Vec::new());
    }
    let efectiva = longitud.min(tam - inicio) as usize;
    f.seek(SeekFrom::Start(inicio as u64))
        .map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; efectiva];
    f.read_exact(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

/// Tamaño total del archivo, sin leer su contenido.
pub fn tamano(ruta: &Path) -> Result<i64, String> {
    let meta = std::fs::metadata(ruta).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("La ruta no corresponde a un archivo regular.".into());
    }
    Ok(meta.len() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_rango_exacto_y_recorta_al_final() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("a.bin");
        let contenido: Vec<u8> = (0u16..256).map(|n| n as u8).collect();
        std::fs::write(&f, &contenido).unwrap();

        assert_eq!(leer_rango(&f, 10, 5).unwrap(), vec![10, 11, 12, 13, 14]);
        // pide más de lo que queda: se recorta al final real del archivo.
        assert_eq!(
            leer_rango(&f, 250, 100).unwrap(),
            contenido[250..256].to_vec()
        );
        // justo en el límite o más allá: vacío, no error.
        assert_eq!(leer_rango(&f, 256, 10).unwrap(), Vec::<u8>::new());
        assert_eq!(leer_rango(&f, 10_000, 10).unwrap(), Vec::<u8>::new());

        assert!(leer_rango(&f, -1, 10).is_err());
        assert!(leer_rango(&f, 0, 0).is_err());
        assert!(leer_rango(&f, 0, -5).is_err());
        assert!(leer_rango(&f, 0, MAX_BYTES_RANGO + 1).is_err());
        assert!(
            leer_rango(tmp.path(), 0, 10).is_err(),
            "un directorio no es un archivo regular"
        );
        assert!(leer_rango(&tmp.path().join("no_existe"), 0, 10).is_err());

        assert_eq!(tamano(&f).unwrap(), 256);
        assert!(tamano(tmp.path()).is_err());
    }
}
