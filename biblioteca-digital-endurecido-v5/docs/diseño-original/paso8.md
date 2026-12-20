Muestra un ejemplo de arquitectura en código (Python o TypeScript) para extraer metadatos de APIs como MangaDex, AniList o CrossRef.

Esta arquitectura modular utiliza el **patrón Strategy (Estrategia)** en **Python** con peticiones asíncronas (`httpx`).

Permite consultar diferentes fuentes (MangaDex para manga, AniList para Light Novels/Manga, y CrossRef para PDFs académicos) devolviendo un **modelo de datos unificado y normalizado** listo para guardarse en SQLite.

---

### 1. Modelo Unificado y Clase Base (`base_fetcher.py`)

```python
from abc import ABC, abstractmethod
from dataclasses import dataclass, field
from typing import List, Optional


@dataclass
class AutorMetadata:
  nombre: str
  rol: str = "AUTOR"  # AUTOR, ILUSTRADOR, EDITOR


@dataclass
class ObraMetadata:
  titulo: str
  titulo_original: Optional[str] = None
  tipo: str = (
      "OTHER"  # 'MANGA', 'LIGHT_NOVEL', 'WEB_NOVEL', 'ACADEMIC_PDF', 'BOOK'
  )
  estado: str = "UNKNOWN"  # 'ONGOING', 'HIATUS', 'COMPLETED', 'CANCELLED'
  sinopsis: Optional[str] = None
  fecha_inicio: Optional[str] = None  # YYYY-MM-DD
  portada_url: Optional[str] = None
  autores: List[AutorMetadata] = field(default_factory=list)
  proveedor: str = ""  # 'ANILIST', 'MANGADEX', 'CROSSREF'
  id_externo: str = ""
  raw_json: dict = field(default_factory=dict)


class BaseMetadataFetcher(ABC):

  @abstractmethod
  async def buscar(self, query: str, limit: int = 5) -> List[ObraMetadata]:
    """Busca obras por título o término clave."""
    pass

```

---

### 2. Implementación de Adaptadores por API

#### A. AniList Fetcher (GraphQL API - Ideal para Light Novels y Manga)

```python
import httpx


class AniListFetcher(BaseMetadataFetcher):
  ANILIST_URL = "https://graphql.anilist.co"

  QUERY_BUSQUEDA = """
    query ($search: String, $perPage: Int) {
      Page(page: 1, perPage: $perPage) {
        media(search: $search, type: MANGA) {
          id
          title { romaji english native }
          format
          status
          description
          startDate { year month day }
          coverImage { extraLarge }
          staff {
            edges {
              role
              node { name { full } }
            }
          }
        }
      }
    }
    """

  async def buscar(self, query: str, limit: int = 5) -> List[ObraMetadata]:
    variables = {"search": query, "perPage": limit}
    async with httpx.AsyncClient() as client:
      res = await client.post(
          self.ANILIST_URL,
          json={"query": self.QUERY_BUSQUEDA, "variables": variables},
      )
      if res.status_code != 200:
        return []

      data = res.json().get("data", {}).get("Page", {}).get("media", [])
      resultados = []

      for item in data:
        # Mapear Estado
        estado_map = {
            "FINISHED": "COMPLETED",
            "RELEASING": "ONGOING",
            "HIATUS": "HIATUS",
            "CANCELLED": "CANCELLED",
        }
        estado = estado_map.get(item.get("status"), "UNKNOWN")

        # Mapear Tipo
        formato = item.get("format")
        tipo = "LIGHT_NOVEL" if formato == "NOVEL" else "MANGA"

        # Formatear Fecha
        f = item.get("startDate", {})
        fecha = (
            f"{f.get('year')}-{f.get('month'):02d}-{f.get('day'):02d}"
            if f.get("year")
            else None
        )

        # Autores e Ilustradores
        autores = []
        for edge in item.get("staff", {}).get("edges", []):
          role = edge.get("role", "").upper()
          nombre = edge.get("node", {}).get("name", {}).get("full")
          if "STORY" in role or "ART" in role or "ORIGINAL" in role:
            rol = "ILUSTRADOR" if "ART" in role else "AUTOR"
            autores.append(AutorMetadata(nombre=nombre, rol=rol))

        resultados.append(
            ObraMetadata(
                titulo=(
                    item["title"].get("romaji") or item["title"].get("english")
                ),
                titulo_original=item["title"].get("native"),
                tipo=tipo,
                estado=estado,
                sinopsis=item.get("description"),
                fecha_inicio=fecha,
                portada_url=item.get("coverImage", {}).get("extraLarge"),
                autores=autores,
                proveedor="ANILIST",
                id_externo=str(item["id"]),
                raw_json=item,
            )
        )
      return resultados

```

#### B. CrossRef Fetcher (REST API - Ideal para PDFs Académicos / DOIs)

```python
class CrossRefFetcher(BaseMetadataFetcher):
  CROSSREF_URL = "https://api.crossref.org/works"

  async def buscar(self, query: str, limit: int = 5) -> List[ObraMetadata]:
    params = {
        "query": query,
        "rows": limit,
        "select": "DOI,title,author,published-print,abstract,publisher",
    }
    headers = {"User-Agent": "MiOrganizadorBiblioteca/1.0 (mailto:soporte@miorganizador.com)"}

    async with httpx.AsyncClient() as client:
      res = await client.get(
          self.CROSSREF_URL, params=params, headers=headers
      )
      if res.status_code != 200:
        return []

      items = res.json().get("message", {}).get("items", [])
      resultados = []

      for item in items:
        titulos = item.get("title", [])
        titulo = titulos[0] if titulos else "Sin Título"

        # Mapear Autores
        autores = []
        for a in item.get("author", []):
          nombre_completo = f"{a.get('given', '')} {a.get('family', '')}".strip()
          if nombre_completo:
            autores.append(
                AutorMetadata(nombre=nombre_completo, rol="AUTOR")
            )

        # Mapear Fecha
        parts = (
            item.get("published-print", {})
            .get("date-parts", [[]])[0]
        )
        fecha = "-".join(f"{p:02d}" for p in parts) if parts else None

        resultados.append(
            ObraMetadata(
                titulo=titulo,
                tipo="ACADEMIC_PDF",
                estado="COMPLETED",
                sinopsis=item.get("abstract"),
                fecha_inicio=fecha,
                autores=autores,
                proveedor="CROSSREF",
                id_externo=item.get("DOI"),
                raw_json=item,
            )
        )
      return resultados

```

---

### 3. Orquestador de Búsqueda Multiproveedor (`metadata_service.py`)

El orquestador permite realizar búsquedas en paralelo entre múltiples APIs según el tipo de archivo seleccionado por el usuario:

```python
import asyncio
import json
import sqlite3


class MetadataService:

  def __init__(self):
    self.fetchers = {
        "ANILIST": AniListFetcher(),
        "CROSSREF": CrossRefFetcher(),
    }

  async def buscar_en_todos(
      self, query: str, tipo_hint: str = None
  ) -> List[ObraMetadata]:
    """Busca concurrentemente en las APIs relevantes según el tipo sugerido."""
    tareas = []

    if tipo_hint == "ACADEMIC_PDF":
      tareas.append(self.fetchers["CROSSREF"].buscar(query))
    elif tipo_hint in ["MANGA", "LIGHT_NOVEL", "WEB_NOVEL"]:
      tareas.append(self.fetchers["ANILIST"].buscar(query))
    else:
      # Si no se conoce el tipo, consulta todas en paralelo
      for fetcher in self.fetchers.values():
        tareas.append(fetcher.buscar(query))

    resultados_nest = await asyncio.gather(*tareas)
    # Aplanar lista de listas
    return [item for sublist in resultados_nest for item in sublist]

  def guardar_metadata_en_db(self, db_path: str, obra: ObraMetadata) -> int:
    """Guarda o actualiza la obra y sus autores en SQLite dentro de una transacción."""
    conn = sqlite3.connect(db_path)
    cursor = conn.cursor()

    try:
      # 1. Insertar o actualizar la Obra
      cursor.execute(
          """
                INSERT INTO obras (titulo, titulo_original, tipo, estado, sinopsis, fecha_inicio, portada_path)
                VALUES (?, ?, ?, ?, ?, ?, ?)
            """,
          (
              obra.titulo,
              obra.titulo_original,
              obra.tipo,
              obra.estado,
              obra.sinopsis,
              obra.fecha_inicio,
              obra.portada_url,
          ),
      )
      obra_id = cursor.lastrowid

      # 2. Guardar Autores y Vinculación
      for autor in obra.autores:
        cursor.execute(
            """
                    INSERT INTO autores (nombre) VALUES (?)
                    ON CONFLICT(nombre) DO UPDATE SET id=id
                """,
            (autor.nombre,),
        )

        cursor.execute(
            "SELECT id FROM autores WHERE nombre = ?", (autor.nombre,)
        )
        autor_id = cursor.fetchone()[0]

        cursor.execute(
            """
                    INSERT OR REPLACE INTO obras_autores (obra_id, autor_id, rol)
                    VALUES (?, ?, ?)
                """,
            (obra_id, autor_id, autor.rol),
        )

      # 3. Guardar respuesta RAW de la API
      cursor.execute(
          """
                INSERT OR REPLACE INTO metadatos_externos (obra_id, proveedor, id_externo, datos_json)
                VALUES (?, ?, ?, ?)
            """,
          (obra_id, obra.proveedor, obra.id_externo, json.dumps(obra.raw_json)),
      )

      conn.commit()
      return obra_id
    except Exception as e:
      conn.rollback()
      raise e
    finally:
      conn.close()

```
