use std::io::Read;
use std::path::{Path, PathBuf};

/// Una página de cómic ya lista para el frontend: nombre de archivo
/// original (para ordenar/depurar) y contenido de la imagen en base64.
#[derive(Debug, serde::Serialize)]
pub struct PaginaComic {
    pub nombre: String,
    pub datos_b64: String,
}

const EXTENSIONES_IMAGEN: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "bmp", "avif"];

fn es_imagen(nombre: &str) -> bool {
    Path::new(nombre)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| EXTENSIONES_IMAGEN.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false)
}

/// Orden natural/alfanumérico: compara tramos de dígitos como números y
/// el resto como texto, para que "2.jpg" quede antes que "10.jpg" (un
/// `.sort()` lexicográfico plano los pondría al revés: "1, 10, 11, 2,
/// 20..." — el orden típico de escaneos de manga sin ceros a la
/// izquierda).
fn comparar_natural(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    let mut ca = a.chars().peekable();
    let mut cb = b.chars().peekable();

    loop {
        match (ca.peek().copied(), cb.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(xa), Some(xb)) if xa.is_ascii_digit() && xb.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(&d) = ca.peek() {
                    if d.is_ascii_digit() {
                        na.push(d);
                        ca.next();
                    } else {
                        break;
                    }
                }
                let mut nb = String::new();
                while let Some(&d) = cb.peek() {
                    if d.is_ascii_digit() {
                        nb.push(d);
                        cb.next();
                    } else {
                        break;
                    }
                }
                // Comparar por longitud (sin ceros a la izquierda) y después
                // lexicográficamente: evita depender de parsear a u64 (que
                // desbordaría con números absurdamente largos) y sigue dando
                // el orden numérico correcto.
                let na_trim = na.trim_start_matches('0');
                let nb_trim = nb.trim_start_matches('0');
                let cmp = na_trim
                    .len()
                    .cmp(&nb_trim.len())
                    .then_with(|| na_trim.cmp(nb_trim));
                if cmp != Ordering::Equal {
                    return cmp;
                }
                // Numéricamente iguales (incluye "01" vs "1"): seguir
                // comparando el resto de la cadena en vez de cortar acá.
            }
            (Some(xa), Some(xb)) => {
                let cmp = xa.cmp(&xb);
                if cmp != Ordering::Equal {
                    return cmp;
                }
                ca.next();
                cb.next();
            }
        }
    }
}

/// Extrae las páginas de un CBZ (que no es más que un ZIP con imágenes
/// adentro), en orden alfabético/natural — así es como casi todos los
/// escaneos de manga numeran sus páginas (001.jpg, 002.jpg, ...).
pub fn extraer_paginas_cbz(ruta: &Path) -> anyhow::Result<Vec<PaginaComic>> {
    use base64::Engine;

    let archivo = std::fs::File::open(ruta)?;
    let mut zip = zip::ZipArchive::new(archivo)?;

    let mut nombres: Vec<String> = (0..zip.len())
        .filter_map(|i| zip.by_index(i).ok().map(|f| f.name().to_string()))
        .filter(|n| es_imagen(n))
        .collect();
    nombres.sort_by(|a, b| comparar_natural(a, b));

    let mut paginas = Vec::with_capacity(nombres.len());
    for nombre in nombres {
        let entrada = zip.by_name(&nombre)?;
        if entrada.size() > MAX_BYTES_PAGINA {
            anyhow::bail!("La imagen \"{nombre}\" es demasiado grande.");
        }
        let mut buf = Vec::new();
        entrada.take(MAX_BYTES_PAGINA + 1).read_to_end(&mut buf)?;
        if buf.len() as u64 > MAX_BYTES_PAGINA {
            anyhow::bail!("La imagen \"{nombre}\" es demasiado grande.");
        }
        paginas.push(PaginaComic {
            nombre,
            datos_b64: base64::engine::general_purpose::STANDARD.encode(buf),
        });
    }
    Ok(paginas)
}

/// Nombres de las páginas (ordenados) de un CBZ, sin leer ninguna imagen.
pub fn listar_paginas_cbz(ruta: &Path) -> anyhow::Result<Vec<String>> {
    let zip = zip::ZipArchive::new(std::fs::File::open(ruta)?)?;
    let mut nombres: Vec<String> = zip
        .file_names()
        .filter(|n| es_imagen(n))
        .map(String::from)
        .collect();
    nombres.sort_by(|a, b| comparar_natural(a, b));
    Ok(nombres)
}

/// Límite por imagen al leer una sola página (una imagen de más de esto en
/// un cómic es casi seguro un archivo hostil o corrupto).
const MAX_BYTES_PAGINA: u64 = 64 * 1024 * 1024;

/// Lee UNA página de un CBZ por nombre (acceso aleatorio al zip): memoria
/// proporcional a una imagen, no al cómic entero.
pub fn leer_pagina_cbz(ruta: &Path, nombre: &str) -> anyhow::Result<PaginaComic> {
    use base64::Engine;
    let mut zip = zip::ZipArchive::new(std::fs::File::open(ruta)?)?;
    let entrada = zip.by_name(nombre)?;
    if entrada.size() > MAX_BYTES_PAGINA {
        anyhow::bail!("La imagen \"{nombre}\" es demasiado grande.");
    }
    let mut buf = Vec::new();
    entrada.take(MAX_BYTES_PAGINA + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_BYTES_PAGINA {
        anyhow::bail!("La imagen \"{nombre}\" es demasiado grande.");
    }
    Ok(PaginaComic {
        nombre: nombre.to_string(),
        datos_b64: base64::engine::general_purpose::STANDARD.encode(buf),
    })
}

/// CBR es un archivo RAR, no ZIP. No existe una crate Rust pura y bien
/// mantenida para leer RAR sin depender de una librería del sistema, así
/// que en vez de embeber algo fragil (o un binding a una lib con licencia
/// no libre) se reutilizan las herramientas de línea de comandos que el
/// usuario ya podría tener instaladas (`unrar` o `7z`). Si ninguna está
/// disponible, se devuelve un error explicando por qué, para que el
/// frontend ofrezca "abrir con la aplicación externa" en su lugar.
pub fn extraer_paginas_cbr(ruta: &Path) -> anyhow::Result<Vec<PaginaComic>> {
    // Bastantes archivos ".cbr" en circulación están en realidad
    // comprimidos como ZIP (mal etiquetados): probar esto primero es
    // gratis y evita depender de herramientas externas cuando no hace falta.
    if let Ok(paginas) = extraer_paginas_cbz(ruta) {
        if !paginas.is_empty() {
            return Ok(paginas);
        }
    }

    extraer_con_herramienta_externa(ruta)
}

fn extraer_con_herramienta_externa(ruta: &Path) -> anyhow::Result<Vec<PaginaComic>> {
    let tmp = tempfile::tempdir()?;
    let destino = format!("{}", tmp.path().display());

    // En Linux casi siempre alcanza con el PATH (unrar/p7zip suelen
    // instalarse ahí). En Windows y macOS ninguno de los dos viene
    // preinstalado, y aunque el usuario los instale, el instalador no
    // siempre los agrega al PATH — así que además de los nombres "pelados"
    // se prueban las rutas típicas de instalación de cada sistema.
    let candidatos_extra: Vec<&str> = if cfg!(target_os = "windows") {
        vec![
            r"C:\Program Files\7-Zip\7z.exe",
            r"C:\Program Files (x86)\7-Zip\7z.exe",
            r"C:\Program Files\WinRAR\UnRAR.exe",
            r"C:\Program Files (x86)\WinRAR\UnRAR.exe",
        ]
    } else if cfg!(target_os = "macos") {
        vec![
            "/opt/homebrew/bin/unar", // Homebrew en Apple Silicon
            "/usr/local/bin/unar",    // Homebrew en Intel
            "/opt/homebrew/bin/7z",
            "/usr/local/bin/7z",
        ]
    } else {
        vec![]
    };

    let nombre_base = |bin: &str| -> String {
        Path::new(bin)
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };

    let intentos: Vec<&str> = ["unrar", "7z", "unar"]
        .into_iter()
        .chain(candidatos_extra.iter().copied())
        .collect();

    let mut extraido = false;
    for bin in &intentos {
        let mut cmd = std::process::Command::new(bin);
        let base = nombre_base(bin);
        if base == "7z" {
            cmd.arg("x").arg("-y").arg(format!("-o{destino}")).arg(ruta);
        } else if base == "unrar" {
            cmd.args(["x", "-inul", "-y"]).arg(ruta).arg(&destino);
        } else {
            // `unar` (macOS/Homebrew): sintaxis distinta a unrar/7z.
            cmd.args(["-o"]).arg(&destino).arg(ruta);
        }
        match cmd.output() {
            Ok(out) if out.status.success() => {
                extraido = true;
                break;
            }
            _ => continue,
        }
    }

    if !extraido {
        let instrucciones = if cfg!(target_os = "windows") {
            "Instalá 7-Zip (7-zip.org) o WinRAR."
        } else if cfg!(target_os = "macos") {
            "Instalá con Homebrew: brew install unar  (o: brew install p7zip)."
        } else {
            "Instalá unrar o p7zip: Debian/Ubuntu \"sudo apt install unrar p7zip-full\", Fedora \"sudo dnf \
             install unrar p7zip\", Arch \"sudo pacman -S unrar p7zip\", openSUSE \"sudo zypper install \
             unrar p7zip\"."
        };
        anyhow::bail!(
            "Este CBR necesita una herramienta externa para leerse (no existe una librería RAR \
             embebida en la app, por licencia). {instrucciones} O abrí el archivo con tu lector \
             de cómics habitual mientras tanto."
        );
    }

    let mut rutas: Vec<PathBuf> = walkdir::WalkDir::new(tmp.path())
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(|e| EXTENSIONES_IMAGEN.contains(&e.to_lowercase().as_str()))
                .unwrap_or(false)
        })
        .collect();
    rutas.sort_by(|a, b| {
        let na = a
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let nb = b
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        comparar_natural(&na, &nb)
    });

    use base64::Engine;
    let mut paginas = Vec::with_capacity(rutas.len());
    for r in rutas {
        let bytes = std::fs::read(&r)?;
        paginas.push(PaginaComic {
            nombre: r
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            datos_b64: base64::engine::general_purpose::STANDARD.encode(bytes),
        });
    }
    // `tmp` se borra solo al salir de scope (Drop de TempDir).
    Ok(paginas)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordena_numeros_sin_ceros_a_la_izquierda_numericamente() {
        let mut nombres = vec!["10.jpg", "2.jpg", "1.jpg", "20.jpg", "11.jpg"];
        nombres.sort_by(|a, b| comparar_natural(a, b));
        assert_eq!(
            nombres,
            vec!["1.jpg", "2.jpg", "10.jpg", "11.jpg", "20.jpg"]
        );
    }

    #[test]
    fn respeta_orden_alfabetico_con_ceros_a_la_izquierda() {
        // Escaneos "bien" numerados (con padding) ya funcionaban antes;
        // confirma que el fix no los rompe.
        let mut nombres = vec!["003.jpg", "001.jpg", "002.jpg", "010.jpg"];
        nombres.sort_by(|a, b| comparar_natural(a, b));
        assert_eq!(nombres, vec!["001.jpg", "002.jpg", "003.jpg", "010.jpg"]);
    }

    #[test]
    fn maneja_prefijos_de_texto_antes_del_numero() {
        let mut nombres = vec!["pagina10.jpg", "pagina2.jpg", "pagina1.jpg"];
        nombres.sort_by(|a, b| comparar_natural(a, b));
        assert_eq!(nombres, vec!["pagina1.jpg", "pagina2.jpg", "pagina10.jpg"]);
    }
}

#[cfg(test)]
mod tests_bajo_demanda {
    use super::*;
    use std::io::Write;

    #[test]
    fn lista_y_lee_una_pagina_sin_cargar_las_demas() {
        let tmp = tempfile::tempdir().unwrap();
        let ruta = tmp.path().join("c.cbz");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&ruta).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for n in ["10.jpg", "2.jpg", "1.jpg", "nota.txt"] {
            z.start_file(n, o).unwrap();
            z.write_all(n.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        let nombres = listar_paginas_cbz(&ruta).unwrap();
        assert_eq!(nombres, vec!["1.jpg", "2.jpg", "10.jpg"]);
        let p = leer_pagina_cbz(&ruta, "2.jpg").unwrap();
        assert_eq!(p.nombre, "2.jpg");
        assert!(leer_pagina_cbz(&ruta, "no_existe.jpg").is_err());
    }
}
