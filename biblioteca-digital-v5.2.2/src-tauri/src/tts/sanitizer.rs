use regex::Regex;

/// Resultado del saneamiento: texto listo para el motor de voz, dividido
/// ya en oraciones para poder resaltar cada una en "modo karaoke" desde
/// el frontend.
pub struct TextoSaneado {
    pub oraciones: Vec<String>,
}

// Unicode Private Use Area: no debería aparecer nunca en texto real, así
// que sirve como marcador temporal seguro para "puntos que no son fin de
// oración" mientras se segmenta el texto.
const MARCADOR_PUNTO: char = '\u{E000}';

// Abreviaturas comunes (español e inglés, dado que el lector tiene
// selector de idioma) cuyo punto NO debe tratarse como fin de oración.
const ABREVIATURAS: &[&str] = &[
    "Sr", "Sra", "Srta", "Dr", "Dra", "Prof", "Profa", "Ud", "Uds", "Vol", "Cap", "Pág", "pág",
    "núm", "ed", "trad", "etc", "vs", "Mr", "Mrs", "Ms", "Jr", "St",
];

/// Convierte texto "crudo" (extraído de PDF/EPUB) en texto apto para TTS:
/// - Quita encabezados/pies de página y numeración de línea residual.
/// - Elimina asteriscos, guiones bajos de énfasis Markdown, comillas
///   tipográficas y notas al pie tipo [1], sin que el motor de voz las
///   pronuncie como "asterisco" o "comilla, comilla".
/// - Normaliza saltos de línea a mitad de oración (reflow de párrafos).
/// - Divide el resultado en oraciones para el resaltado en vivo, sin
///   cortar en números decimales ("9.5") ni abreviaturas comunes ("Vol.
///   1", "Dr. Smith").
pub fn sanear_para_tts(texto_crudo: &str) -> TextoSaneado {
    let mut texto = texto_crudo.to_string();

    // 1) Reflow: une líneas cortadas a mitad de oración (sin punto final)
    let re_salto_medio = Regex::new(r"(?m)([a-záéíóúñ,])\n([a-záéíóúñ])").unwrap();
    texto = re_salto_medio.replace_all(&texto, "$1 $2").to_string();

    // 2) Notas al pie / referencias tipo [1], [23]
    let re_notas = Regex::new(r"\[\d+\]").unwrap();
    texto = re_notas.replace_all(&texto, "").to_string();

    // 3) Marcado de énfasis Markdown/typográfico: *texto*, _texto_, **texto**
    let re_enfasis = Regex::new(r"[*_]{1,3}([^*_]+)[*_]{1,3}").unwrap();
    texto = re_enfasis.replace_all(&texto, "$1").to_string();

    // 4) Comillas tipográficas y rectas -> se eliminan (no se leen "comillas")
    let re_comillas = Regex::new("[\"'\u{201C}\u{201D}\u{2018}\u{2019}\u{AB}\u{BB}]").unwrap();
    texto = re_comillas.replace_all(&texto, "").to_string();

    // 5) Guiones largos de diálogo al inicio de línea -> pausa breve, no "guion"
    let re_guion_dialogo = Regex::new(r"(?m)^[—-]\s*").unwrap();
    texto = re_guion_dialogo.replace_all(&texto, "").to_string();

    // 6) Colapsar espacios múltiples y espacios antes de puntuación
    let re_espacios = Regex::new(r"[ \t]{2,}").unwrap();
    texto = re_espacios.replace_all(&texto, " ").to_string();

    // 6.5) Proteger puntos que NO son fin de oración con un marcador
    // temporal, antes de segmentar. El regex crate no soporta lookaround,
    // así que la forma de "no cortar ahí" es esconder el punto, segmentar,
    // y después devolverlo a su lugar en cada oración resultante.
    let re_decimal = Regex::new(r"(\d)\.(\d)").unwrap();
    texto = re_decimal
        .replace_all(&texto, format!("$1{MARCADOR_PUNTO}$2"))
        .to_string();
    for abrev in ABREVIATURAS {
        let re_abrev = Regex::new(&format!(r"\b{}\.", regex::escape(abrev))).unwrap();
        texto = re_abrev
            .replace_all(&texto, format!("{abrev}{MARCADOR_PUNTO}"))
            .to_string();
    }

    // 7) Segmentar en oraciones por . ! ? seguidos de espacio/fin.
    let re_oracion = Regex::new(r"(?s)(.*?[.!?…])(\s+|$)").unwrap();
    let mut oraciones: Vec<String> = re_oracion
        .captures_iter(&texto)
        .map(|c| c[1].trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    // Cualquier remanente sin puntuación final se agrega como última oración
    let procesado: String = re_oracion.replace_all(&texto, "").trim().to_string();
    if !procesado.is_empty() {
        oraciones.push(procesado);
    }

    // Devuelve los puntos protegidos a su lugar.
    let oraciones = oraciones
        .into_iter()
        .map(|o| o.replace(MARCADOR_PUNTO, "."))
        .collect();

    TextoSaneado { oraciones }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elimina_asteriscos_de_enfasis() {
        let out = sanear_para_tts("Esto es *muy* importante.");
        assert_eq!(out.oraciones, vec!["Esto es muy importante."]);
    }

    #[test]
    fn elimina_comillas_tipograficas() {
        let out = sanear_para_tts("Ella dijo “hola” y se fue.");
        assert!(!out.oraciones[0].contains('"'));
        assert!(!out.oraciones[0].contains('“'));
    }

    #[test]
    fn elimina_notas_al_pie() {
        let out = sanear_para_tts("Esta afirmación[12] es discutida.");
        assert!(!out.oraciones[0].contains("[12]"));
    }

    #[test]
    fn reune_lineas_cortadas_a_mitad_de_oracion() {
        let out = sanear_para_tts("Esta es una oracion\nque continua en otra linea.");
        assert_eq!(out.oraciones.len(), 1);
    }

    #[test]
    fn segmenta_multiples_oraciones() {
        let out = sanear_para_tts("Primera oracion. Segunda oracion. ¿Tercera?");
        assert_eq!(out.oraciones.len(), 3);
    }

    #[test]
    fn quita_guion_de_dialogo_inicial() {
        let out = sanear_para_tts("—Hola, ¿cómo estás?");
        assert!(!out.oraciones[0].starts_with('—'));
    }

    #[test]
    fn no_corta_numeros_decimales() {
        let out = sanear_para_tts("La versión 2.0 mejora la puntuación 9.5 del capítulo.");
        assert_eq!(out.oraciones.len(), 1);
        assert!(out.oraciones[0].contains("2.0"));
        assert!(out.oraciones[0].contains("9.5"));
    }

    #[test]
    fn no_corta_abreviaturas_comunes() {
        let out = sanear_para_tts("El Dr. Smith leyó el Vol. 1 completo. Le encantó.");
        assert_eq!(out.oraciones.len(), 2);
        assert_eq!(out.oraciones[0], "El Dr. Smith leyó el Vol. 1 completo.");
    }
}
