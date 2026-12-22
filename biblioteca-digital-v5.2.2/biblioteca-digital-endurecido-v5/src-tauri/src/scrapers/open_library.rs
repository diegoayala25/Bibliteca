use super::{MetadatosObra, ProveedorMetadatos};
use async_trait::async_trait;
use serde_json::Value;

/// Open Library (archive.org): otra fuente de libros generales, con buena
/// cobertura de obras más antiguas/clásicas que a veces Google Books no
/// tiene bien indexadas. Tampoco requiere API key.
pub struct OpenLibraryProvider {
    client: reqwest::Client,
}

impl OpenLibraryProvider {
    pub fn new() -> Self {
        Self {
            client: super::cliente_http(),
        }
    }
}

impl Default for OpenLibraryProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ProveedorMetadatos for OpenLibraryProvider {
    async fn buscar(&self, titulo: &str) -> anyhow::Result<Vec<MetadatosObra>> {
        let resp: Value = self
            .client
            .get("https://openlibrary.org/search.json")
            .query(&[("q", titulo), ("limit", "5")])
            .send()
            .await?
            .json()
            .await?;

        let mut resultados = Vec::new();
        for doc in resp["docs"].as_array().unwrap_or(&vec![]) {
            let titulo_libro = match doc["title"].as_str() {
                Some(t) => t.to_string(),
                None => continue,
            };

            let autores: Vec<String> = doc["author_name"]
                .as_array()
                .unwrap_or(&vec![])
                .iter()
                .filter_map(|a| a.as_str().map(String::from))
                .collect();

            let id_externo = doc["key"].as_str().unwrap_or_default().to_string();
            // La portada de Open Library se arma a partir del cover_i
            // (id numérico de imagen), no viene como URL directa en la
            // respuesta de búsqueda.
            let portada_url = doc["cover_i"]
                .as_i64()
                .map(|id| format!("https://covers.openlibrary.org/b/id/{id}-L.jpg"));

            resultados.push(MetadatosObra {
                titulo: titulo_libro,
                titulo_original: None,
                autores,
                sinopsis: None, // search.json no trae sinopsis; requeriría una segunda llamada por obra
                estado: "UNKNOWN".to_string(),
                fecha_inicio: doc["first_publish_year"].as_i64().map(|y| y.to_string()),
                portada_url,
                id_externo,
                proveedor: "OPEN_LIBRARY".to_string(),
            });
        }
        Ok(resultados)
    }

    fn nombre(&self) -> &'static str {
        "Open Library"
    }
}
