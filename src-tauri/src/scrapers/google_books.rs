use super::{MetadatosObra, ProveedorMetadatos};
use async_trait::async_trait;
use serde_json::Value;

/// Google Books: buena cobertura para libros generales, no-ficción y
/// material académico publicado formalmente (a diferencia de MangaDex/
/// AniList, que están pensados para manga/novelas ligeras). No requiere
/// API key para búsquedas básicas.
pub struct GoogleBooksProvider {
    client: reqwest::Client,
}

impl GoogleBooksProvider {
    pub fn new() -> Self {
        Self {
            client: super::cliente_http(),
        }
    }
}

impl Default for GoogleBooksProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ProveedorMetadatos for GoogleBooksProvider {
    async fn buscar(&self, titulo: &str) -> anyhow::Result<Vec<MetadatosObra>> {
        let resp: Value = self
            .client
            .get("https://www.googleapis.com/books/v1/volumes")
            .query(&[("q", titulo), ("maxResults", "5")])
            .send()
            .await?
            .json()
            .await?;

        let mut resultados = Vec::new();
        for item in resp["items"].as_array().unwrap_or(&vec![]) {
            let info = &item["volumeInfo"];
            let titulo_libro = match info["title"].as_str() {
                Some(t) => t.to_string(),
                None => continue, // sin título no sirve como resultado
            };

            let autores: Vec<String> = info["authors"]
                .as_array()
                .unwrap_or(&vec![])
                .iter()
                .filter_map(|a| a.as_str().map(String::from))
                .collect();

            // Google Books no tiene noción de "en emisión/completo" (son
            // libros publicados, no series en curso), así que se marca
            // como UNKNOWN en vez de inventar un estado.
            resultados.push(MetadatosObra {
                titulo: titulo_libro,
                titulo_original: info["subtitle"].as_str().map(String::from),
                autores,
                sinopsis: info["description"].as_str().map(String::from),
                estado: "UNKNOWN".to_string(),
                fecha_inicio: info["publishedDate"].as_str().map(String::from),
                portada_url: info["imageLinks"]["thumbnail"].as_str().map(String::from),
                id_externo: item["id"].as_str().unwrap_or_default().to_string(),
                proveedor: "GOOGLE_BOOKS".to_string(),
            });
        }
        Ok(resultados)
    }

    fn nombre(&self) -> &'static str {
        "Google Books"
    }
}
