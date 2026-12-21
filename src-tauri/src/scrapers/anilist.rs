use super::{MetadatosObra, ProveedorMetadatos};
use async_trait::async_trait;
use serde_json::{json, Value};

pub struct AniListProvider {
    client: reqwest::Client,
}

impl AniListProvider {
    pub fn new() -> Self {
        Self {
            client: super::cliente_http(),
        }
    }

    fn mapear_estado(estado_api: &str) -> String {
        match estado_api {
            "RELEASING" => "ONGOING",
            "FINISHED" => "COMPLETED",
            "HIATUS" => "HIATUS",
            "CANCELLED" => "CANCELLED",
            _ => "UNKNOWN",
        }
        .to_string()
    }
}

impl Default for AniListProvider {
    fn default() -> Self {
        Self::new()
    }
}

const QUERY: &str = r#"
query ($search: String) {
  Page(perPage: 5) {
    media(search: $search, type: MANGA) {
      id
      title { romaji english native }
      description(asHtml: false)
      status
      startDate { year }
      coverImage { large }
      staff(perPage: 3) { nodes { name { full } } }
    }
  }
}
"#;

#[async_trait]
impl ProveedorMetadatos for AniListProvider {
    async fn buscar(&self, titulo: &str) -> anyhow::Result<Vec<MetadatosObra>> {
        let body = json!({ "query": QUERY, "variables": { "search": titulo } });
        let resp: Value = self
            .client
            .post("https://graphql.anilist.co")
            .json(&body)
            .send()
            .await?
            .json()
            .await?;

        let mut resultados = Vec::new();
        for item in resp["data"]["Page"]["media"].as_array().unwrap_or(&vec![]) {
            let autores: Vec<String> = item["staff"]["nodes"]
                .as_array()
                .unwrap_or(&vec![])
                .iter()
                .filter_map(|n| n["name"]["full"].as_str().map(String::from))
                .collect();

            resultados.push(MetadatosObra {
                titulo: item["title"]["romaji"]
                    .as_str()
                    .unwrap_or(titulo)
                    .to_string(),
                titulo_original: item["title"]["native"].as_str().map(String::from),
                autores,
                sinopsis: item["description"].as_str().map(String::from),
                estado: Self::mapear_estado(item["status"].as_str().unwrap_or("")),
                fecha_inicio: item["startDate"]["year"].as_i64().map(|y| y.to_string()),
                portada_url: item["coverImage"]["large"].as_str().map(String::from),
                id_externo: item["id"].to_string(),
                proveedor: "ANILIST".to_string(),
            });
        }
        Ok(resultados)
    }

    fn nombre(&self) -> &'static str {
        "AniList"
    }
}
