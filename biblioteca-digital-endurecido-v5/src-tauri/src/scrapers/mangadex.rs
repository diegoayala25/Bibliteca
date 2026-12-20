use super::{MetadatosObra, ProveedorMetadatos};
use async_trait::async_trait;
use serde_json::Value;

pub struct MangaDexProvider {
    client: reqwest::Client,
}

impl MangaDexProvider {
    pub fn new() -> Self {
        Self {
            client: super::cliente_http(),
        }
    }

    fn mapear_estado(estado_api: &str) -> String {
        match estado_api {
            "ongoing" => "ONGOING",
            "completed" => "COMPLETED",
            "hiatus" => "HIATUS",
            "cancelled" => "CANCELLED",
            _ => "UNKNOWN",
        }
        .to_string()
    }
}

impl Default for MangaDexProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ProveedorMetadatos for MangaDexProvider {
    async fn buscar(&self, titulo: &str) -> anyhow::Result<Vec<MetadatosObra>> {
        let url = "https://api.mangadex.org/manga";
        let resp: Value = self
            .client
            .get(url)
            .query(&[
                ("title", titulo),
                ("includes[]", "author"),
                ("includes[]", "cover_art"),
                ("limit", "5"),
            ])
            .send()
            .await?
            .json()
            .await?;

        let mut resultados = Vec::new();
        for item in resp["data"].as_array().unwrap_or(&vec![]) {
            let attrs = &item["attributes"];
            let titulo_api = attrs["title"]["en"]
                .as_str()
                .or_else(|| attrs["title"]["ja"].as_str())
                .unwrap_or(titulo)
                .to_string();

            let autores: Vec<String> = item["relationships"]
                .as_array()
                .unwrap_or(&vec![])
                .iter()
                .filter(|r| r["type"] == "author")
                .filter_map(|r| r["attributes"]["name"].as_str().map(String::from))
                .collect();

            resultados.push(MetadatosObra {
                titulo: titulo_api,
                titulo_original: attrs["title"]["ja"].as_str().map(String::from),
                autores,
                sinopsis: attrs["description"]["en"].as_str().map(String::from),
                estado: Self::mapear_estado(attrs["status"].as_str().unwrap_or("")),
                fecha_inicio: attrs["year"].as_i64().map(|y| y.to_string()),
                portada_url: None, // requiere una segunda llamada a /cover/{id}
                id_externo: item["id"].as_str().unwrap_or_default().to_string(),
                proveedor: "MANGADEX".to_string(),
            });
        }
        Ok(resultados)
    }

    fn nombre(&self) -> &'static str {
        "MangaDex"
    }
}
