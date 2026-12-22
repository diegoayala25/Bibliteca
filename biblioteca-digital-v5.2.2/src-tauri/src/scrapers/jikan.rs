use super::{MetadatosObra, ProveedorMetadatos};
use async_trait::async_trait;
use serde_json::Value;

/// Jikan: API pública (sin key) que expone los datos de MyAnimeList. Es
/// una comunidad y catálogo distintos a AniList/MangaDex — a veces
/// encuentra coincidencias que las otras dos no tienen, o con mejor
/// sinopsis/fecha, así que vale la pena consultarlas todas y dejar que
/// el usuario elija.
pub struct JikanProvider {
    client: reqwest::Client,
}

impl JikanProvider {
    pub fn new() -> Self {
        Self {
            client: super::cliente_http(),
        }
    }

    fn mapear_estado(estado_api: &str) -> String {
        match estado_api {
            "Publishing" => "ONGOING",
            "Finished" => "COMPLETED",
            "On Hiatus" => "HIATUS",
            "Discontinued" => "CANCELLED",
            _ => "UNKNOWN",
        }
        .to_string()
    }
}

impl Default for JikanProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ProveedorMetadatos for JikanProvider {
    async fn buscar(&self, titulo: &str) -> anyhow::Result<Vec<MetadatosObra>> {
        let resp: Value = self
            .client
            .get("https://api.jikan.moe/v4/manga")
            .query(&[("q", titulo), ("limit", "5")])
            .send()
            .await?
            .json()
            .await?;

        let mut resultados = Vec::new();
        for item in resp["data"].as_array().unwrap_or(&vec![]) {
            let titulo_obra = match item["title"].as_str() {
                Some(t) => t.to_string(),
                None => continue,
            };

            let autores: Vec<String> = item["authors"]
                .as_array()
                .unwrap_or(&vec![])
                .iter()
                .filter_map(|a| a["name"].as_str().map(String::from))
                .collect();

            resultados.push(MetadatosObra {
                titulo: titulo_obra,
                titulo_original: item["title_japanese"].as_str().map(String::from),
                autores,
                sinopsis: item["synopsis"].as_str().map(String::from),
                estado: Self::mapear_estado(item["status"].as_str().unwrap_or("")),
                fecha_inicio: item["published"]["from"]
                    .as_str()
                    .and_then(|f| f.get(0..4))
                    .map(String::from),
                portada_url: item["images"]["jpg"]["large_image_url"]
                    .as_str()
                    .map(String::from),
                id_externo: item["mal_id"].to_string(),
                proveedor: "JIKAN".to_string(),
            });
        }
        Ok(resultados)
    }

    fn nombre(&self) -> &'static str {
        "Jikan (MyAnimeList)"
    }
}
