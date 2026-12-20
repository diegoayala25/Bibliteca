pub mod anilist;
pub mod crossref;
pub mod google_books;
pub mod jikan;
pub mod mangadex;
pub mod open_library;

use async_trait::async_trait;
use std::time::Duration;

/// Cliente HTTP común de los proveedores, con timeouts: antes cada uno usaba
/// `reqwest::Client::new()` (sin límite), y como `buscar_en_todos` espera a
/// TODOS con `join_all`, una API colgada bloqueaba la búsqueda entera.
pub fn cliente_http() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .user_agent(concat!("BibliotecaDigital/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

use serde::{Deserialize, Serialize};

/// Metadatos normalizados devueltos por cualquier proveedor externo,
/// independientemente de la forma del JSON que exponga su API.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetadatosObra {
    pub titulo: String,
    pub titulo_original: Option<String>,
    pub autores: Vec<String>,
    pub sinopsis: Option<String>,
    pub estado: String, // ONGOING | HIATUS | COMPLETED | CANCELLED | UNKNOWN
    pub fecha_inicio: Option<String>,
    pub portada_url: Option<String>,
    pub id_externo: String,
    pub proveedor: String,
}

/// Patrón Strategy: cada proveedor (MangaDex, AniList, CrossRef, Google
/// Books, NovelUpdates...) implementa esta interfaz común. El comando
/// Tauri que orquesta la búsqueda automática solo conoce este trait.
#[async_trait]
pub trait ProveedorMetadatos {
    async fn buscar(&self, titulo: &str) -> anyhow::Result<Vec<MetadatosObra>>;
    fn nombre(&self) -> &'static str;
}

/// Ejecuta la búsqueda contra todos los proveedores disponibles en
/// paralelo (modo automático) y agrega los resultados. Si el usuario no
/// tiene conexión, cada proveedor simplemente devuelve error y se ignora
/// (modo offline-first: el resto de la app sigue funcionando).
///
/// El título ya debe venir limpio de tags/separadores de nombre de
/// archivo (ver `escaneo::limpiar_titulo_busqueda`, aplicada por el único
/// llamador de esta función) — antes esta función volvía a limpiarlo acá
/// adentro con un regex distinto y más simple, trabajo repetido sobre un
/// string que ya venía procesado.
pub async fn buscar_en_todos(
    proveedores: &[Box<dyn ProveedorMetadatos + Send + Sync>],
    titulo: &str,
) -> (Vec<MetadatosObra>, Vec<String>) {
    let futuros = proveedores.iter().map(|proveedor| async {
        // Tope global por proveedor, además del timeout HTTP.
        match tokio::time::timeout(Duration::from_secs(12), proveedor.buscar(titulo)).await {
            Ok(Ok(r)) => (r, None),
            Ok(Err(e)) => {
                eprintln!("[scrapers] Proveedor {} falló: {e}", proveedor.nombre());
                (Vec::new(), Some(format!("{}: {e}", proveedor.nombre())))
            }
            Err(_) => {
                eprintln!(
                    "[scrapers] Proveedor {} agotó el tiempo de espera",
                    proveedor.nombre()
                );
                (
                    Vec::new(),
                    Some(format!("{}: tiempo de espera agotado", proveedor.nombre())),
                )
            }
        }
    });
    let mut resultados = Vec::new();
    let mut errores = Vec::new();
    for (r, e) in futures::future::join_all(futuros).await {
        resultados.extend(r);
        errores.extend(e);
    }
    (resultados, errores)
}
