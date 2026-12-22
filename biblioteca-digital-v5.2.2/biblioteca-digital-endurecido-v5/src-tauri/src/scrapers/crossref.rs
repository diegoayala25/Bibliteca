use super::{MetadatosObra, ProveedorMetadatos};
use async_trait::async_trait;
use serde_json::Value;

/// CrossRef: base de datos de metadatos académicos (DOIs, papers, tesis,
/// libros publicados formalmente). Pensado para el tipo ACADEMIC_PDF —
/// MangaDex/AniList no tienen nada de esto, y Google Books/Open Library
/// cubren libros pero no suelen indexar papers individuales. No requiere
/// API key para búsquedas básicas.
pub struct CrossRefProvider {
    client: reqwest::Client,
}

impl CrossRefProvider {
    pub fn new() -> Self {
        Self {
            client: super::cliente_http(),
        }
    }
}

impl Default for CrossRefProvider {
    fn default() -> Self {
        Self::new()
    }
}

/// Los abstracts de CrossRef suelen venir envueltos en tags tipo JATS
/// (`<jats:p>...</jats:p>`); esto los deja como texto plano legible.
fn limpiar_tags_jats(texto: &str) -> String {
    let re = regex::Regex::new(r"<[^>]+>").unwrap();
    re.replace_all(texto, "").trim().to_string()
}

#[async_trait]
impl ProveedorMetadatos for CrossRefProvider {
    async fn buscar(&self, titulo: &str) -> anyhow::Result<Vec<MetadatosObra>> {
        let resp: Value = self
            .client
            .get("https://api.crossref.org/works")
            .query(&[("query.bibliographic", titulo), ("rows", "5")])
            // CrossRef pide identificarse en el User-Agent (con o sin mailto),
            // como buena práctica de su "polite pool" — no es obligatorio
            // pero reduce las chances de que limiten la tasa de pedidos.
            .header(
                "User-Agent",
                "BibliotecaDigital/1.0 (biblioteca personal offline-first)",
            )
            .send()
            .await?
            .json()
            .await?;

        let mut resultados = Vec::new();
        for item in resp["message"]["items"].as_array().unwrap_or(&vec![]) {
            let titulo_obra = match item["title"]
                .as_array()
                .and_then(|t| t.first())
                .and_then(|t| t.as_str())
            {
                Some(t) => t.to_string(),
                None => continue,
            };

            let autores: Vec<String> = item["author"]
                .as_array()
                .unwrap_or(&vec![])
                .iter()
                .filter_map(|a| {
                    let nombre = a["given"].as_str().unwrap_or("");
                    let apellido = a["family"].as_str().unwrap_or("");
                    let completo = format!("{nombre} {apellido}").trim().to_string();
                    if completo.is_empty() {
                        None
                    } else {
                        Some(completo)
                    }
                })
                .collect();

            let fecha_inicio = item["published"]["date-parts"][0][0]
                .as_i64()
                .map(|anio| anio.to_string());

            let doi = item["DOI"].as_str().unwrap_or_default().to_string();

            resultados.push(MetadatosObra {
                titulo: titulo_obra,
                titulo_original: None,
                autores,
                sinopsis: item["abstract"].as_str().map(limpiar_tags_jats),
                // Un paper publicado no "está en emisión": es una obra
                // cerrada, igual que un libro.
                estado: "COMPLETED".to_string(),
                fecha_inicio,
                portada_url: None, // CrossRef no expone portadas
                id_externo: doi,
                proveedor: "CROSSREF".to_string(),
            });
        }
        Ok(resultados)
    }

    fn nombre(&self) -> &'static str {
        "CrossRef"
    }
}
