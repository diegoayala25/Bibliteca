Explica cómo implementar la búsqueda e importación de metadatos automática en Rust desde fuentes externas (MangaDex/AniList).

La implementación de un buscador automático de metadatos en **Rust** para **MangaDex** y **AniList** se basa en un patrón de diseño **Estrategia (Strategy Pattern)** con ejecución asíncrona mediante `reqwest` y `tokio`.

---

### 1. Dependencias Necesarias (`Cargo.toml`)

Agrega las siguientes bibliotecas a tu archivo `Cargo.toml`:

```toml
[dependencies]
reqwest = { version = "0.12", features = ["json"] }
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"
async-trait = "0.1"
tokio = { version = "1.38", features = ["full"] }
tauri = "2.0"

```

---

### 2. Modelo de Datos Unificado (DTO)

Dado que AniList y MangaDex devuelven estructuras JSON totalmente distintas, se define una estructura unificada (`MetadatosUnificados`) que el Frontend (React/Vue) consumirá de manera homogénea:

```rust
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct MetadatosUnificados {
    pub id_externo: String,
    pub fuente: String, // "AniList" o "MangaDex"
    pub titulo_principal: String,
    pub titulos_alternativos: Vec<String>,
    pub autores: Vec<String>,
    pub sinopsis: String,
    pub url_portada: Option<String>,
    pub estado_emision: String, // "FINALIZADO", "EN_EMISION", "CANCELADO"
    pub generos: Vec<String>,
    pub anio_inicio: Option<i32>,
}

```

---

### 3. Implementación del Cliente GraphQL: **AniList**

AniList requiere una petición `POST` enviando una consulta GraphQL en el cuerpo JSON.

```rust
use reqwest::Client;
use serde_json::json;
use crate::models::MetadatosUnificados;

pub struct AniListClient {
    client: Client,
}

impl AniListClient {
    pub fn new() -> Self {
        Self { client: Client::new() }
    }

    pub async fn buscar(&self, query_busqueda: &str) -> Result<Vec<MetadatosUnificados>, String> {
        let graphql_query = r#"
            query ($search: String) {
              Page(perPage: 5) {
                media(search: $search, type: MANGA) {
                  id
                  title { romaji english native }
                  description
                  status
                  startDate { year }
                  coverImage { extraLarge }
                  genres
                  staff(sort: RELEVANCE) {
                    nodes { name { full } }
                  }
                }
              }
            }
        "#;

        let body = json!({
            "query": graphql_query,
            "variables": { "search": query_busqueda }
        });

        let response = self.client
            .post("https://graphql.anilist.co")
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Error en petición HTTP AniList: {}", e))?;

        let val: serde_json::Value = response.json().await.map_err(|e| e.to_string())?;

        let mut resultados = Vec::new();

        if let Some(medias) = val["data"]["Page"]["media"].as_array() {
            for m in medias {
                let titulo = m["title"]["english"]
                    .as_str()
                    .or_else(|| m["title"]["romaji"].as_str())
                    .unwrap_or("Sin Título")
                    .to_string();

                let autores = m["staff"]["nodes"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                           .filter_map(|n| n["name"]["full"].as_str().map(|s| s.to_string()))
                           .collect()
                    })
                    .unwrap_or_default();

                let generos = m["genres"]
                    .as_array()
                    .map(|arr| arr.iter().filter_map(|g| g.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default();

                // Limpiar etiquetas HTML básicas de la descripción de AniList
                let sinopsis_raw = m["description"].as_str().unwrap_or("").to_string();
                let sinopsis_limpia = sinopsis_raw.replace("<br>", "\n").replace("<i>", "").replace("</i>", "");

                resultados.push(MetadatosUnificados {
                    id_externo: m["id"].to_string(),
                    fuente: "AniList".to_string(),
                    titulo_principal: titulo,
                    titulos_alternativos: vec![m["title"]["native"].as_str().unwrap_or("").to_string()],
                    autores,
                    sinopsis: sinopsis_limpia,
                    url_portada: m["coverImage"]["extraLarge"].as_str().map(|s| s.to_string()),
                    estado_emision: m["status"].as_str().unwrap_or("DESCONOCIDO").to_string(),
                    generos,
                    anio_inicio: m["startDate"]["year"].as_i64().map(|y| y as i32),
                });
            }
        }

        Ok(resultados)
    }
}

```

---

### 4. Implementación del Cliente REST: **MangaDex**

MangaDex requiere llamadas `GET` con parámetros de inclusión (`includes[]=author&includes[]=cover_art`) para resolver entidades vinculadas.

```rust
use reqwest::Client;
use crate::models::MetadatosUnificados;

pub struct MangaDexClient {
    client: Client,
}

impl MangaDexClient {
    pub fn new() -> Self {
        Self { client: Client::new() }
    }

    pub async fn buscar(&self, query_busqueda: &str) -> Result<Vec<MetadatosUnificados>, String> {
        let url = format!(
            "https://api.mangadex.org/manga?title={}&limit=5&includes[]=author&includes[]=cover_art",
            urlencoding::encode(query_busqueda)
        );

        let response = self.client
            .get(&url)
            .header("User-Agent", "MangaLibraryOrganizer/1.0")
            .send()
            .await
            .map_err(|e| format!("Error en petición MangaDex: {}", e))?;

        let val: serde_json::Value = response.json().await.map_err(|e| e.to_string())?;
        let mut resultados = Vec::new();

        if let Some(mangas) = val["data"].as_array() {
            for m in mangas {
                let manga_id = m["id"].as_str().unwrap_or("");
                let attr = &m["attributes"];

                // Título principal
                let titulo = attr["title"]["en"]
                    .as_str()
                    .or_else(|| attr["title"]["ja-ro"].as_str())
                    .or_else(|| attr["title"]["ja"].as_str())
                    .unwrap_or("Sin Título")
                    .to_string();

                // Sinopsis en español o inglés
                let sinopsis = attr["description"]["es"]
                    .as_str()
                    .or_else(|| attr["description"]["en"].as_str())
                    .unwrap_or("Sin descripción disponible.")
                    .to_string();

                // Resolver Autores y Portada desde la lista 'relationships'
                let mut autores = Vec::new();
                let mut fileName_portada = None;

                if let Some(relationships) = m["relationships"].as_array() {
                    for rel in relationships {
                        match rel["type"].as_str() {
                            Some("author") => {
                                if let Some(nombre) = rel["attributes"]["name"].as_str() {
                                    autores.push(nombre.to_string());
                                }
                            }
                            Some("cover_art") => {
                                fileName_portada = rel["attributes"]["fileName"].as_str().map(|s| s.to_string());
                            }
                            _ => {}
                        }
                    }
                }

                // Construir URL pública de portada de MangaDex
                let url_portada = fileName_portada.map(|f| {
                    format!("https://uploads.mangadex.org/covers/{}/{}", manga_id, f)
                });

                resultados.push(MetadatosUnificados {
                    id_externo: manga_id.to_string(),
                    fuente: "MangaDex".to_string(),
                    titulo_principal: titulo,
                    titulos_alternativos: vec![],
                    autores,
                    sinopsis,
                    url_portada,
                    estado_emision: attr["status"].as_str().unwrap_or("").to_string().to_uppercase(),
                    generos: vec![],
                    anio_inicio: attr["year"].as_i64().map(|y| y as i32),
                });
            }
        }

        Ok(resultados)
    }
}

```

---

### 5. Motor Agregador Concurrente y Comando Tauri

Para obtener los resultados lo más rápido posible, Rust ejecuta **ambas búsquedas en paralelo** usando `tokio::join!`.

```rust
use tauri::command;
use crate::models::MetadatosUnificados;
use crate::scrapers::{AniListClient, MangaDexClient};

#[command]
pub async fn buscar_metadatos_externos(query: String) -> Result<Vec<MetadatosUnificados>, String> {
    let anilist = AniListClient::new();
    let mangadex = MangaDexClient::new();

    // Ejecución simultánea asíncrona
    let (res_anilist, res_mangadex) = tokio::join!(
        anilist.buscar(&query),
        mangadex.buscar(&query)
    );

    let mut lista_combinada = Vec::new();

    if let Ok(mut items) = res_anilist {
        lista_combinada.append(&mut items);
    }

    if let Ok(mut items) = res_mangadex {
        lista_combinada.append(&mut items);
    }

    if lista_combinada.is_empty() {
        return Err("No se encontraron resultados en ninguna plataforma.".into());
    }

    Ok(lista_combinada)
}

```

---

### 6. Descarga y Almacenamiento Local de la Portada

Para evitar la dependencia de URLs de internet en el futuro, cuando el usuario selecciona un metadato en la UI, Rust descarga la imagen de la portada y la guarda en la carpeta local de la biblioteca:

```rust
#[command]
pub async fn aplicar_metadato_y_descargar_portada(
    obra_id: i64,
    url_portada: Option<String>,
    app_dir: String
) -> Result<String, String> {
    if let Some(url) = url_portada {
        let client = reqwest::Client::new();
        let bytes = client.get(&url)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .bytes()
            .await
            .map_err(|e| e.to_string())?;

        // Guardar portada localmente en formato .jpg/.png
        let ruta_portada_local = format!("{}/covers/obra_{}.jpg", app_dir, obra_id);
        tokio::fs::write(&ruta_portada_local, &bytes)
            .await
            .map_err(|e| e.to_string())?;

        // Aquí se actualiza el registro en la base de datos SQLite con la ruta local
        return Ok(ruta_portada_local);
    }

    Ok("".to_string())
}

```
