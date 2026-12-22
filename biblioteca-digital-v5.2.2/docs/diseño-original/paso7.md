Muestra la lógica en código para empaquetar la biblioteca o una selección de libros en un archivo ZIP estructurado junto a un archivo metadata.json.

Esta es la implementación en Python para empaquetar la biblioteca digital (completa o una selección específica de libros) dentro de un archivo `.zip` comprimido, incluyendo un manifest `metadata.json` para garantizar la portabilidad e importación futura en otra instancia del programa.

### Código del Exportador (`zip_exporter.py`)

```python
from datetime import datetime, timezone
import json
import os
import re
import sqlite3
import zipfile
from pathlib import Path


def sanitizar_nombre(texto: str) -> str:
  """Elimina caracteres inválidos para rutas de archivo."""
  if not texto:
    return "Sin_Nombre"
  return re.sub(r'[\\/:*?"<>|]', "_", texto).strip(". ")


def exportar_biblioteca_a_zip(
    db_path: str, zip_output_path: str, archivo_ids: list[int] = None
) -> dict:
  """Empaqueta los archivos y genera un metadata.json dentro del ZIP.

  :param db_path: Ruta a la base de datos SQLite.
  :param zip_output_path: Ruta de destino para el archivo .zip generado.
  :param archivo_ids: Lista de IDs de la tabla 'archivos' a exportar. Si es
  None, exporta toda la biblioteca.
  """
  conn = sqlite3.connect(db_path)
  conn.row_factory = sqlite3.Row  # Permite acceder a columnas por nombre
  cursor = conn.cursor()

  # 1. Filtrar los archivos a exportar
  if archivo_ids:
    placeholders = ",".join("?" for _ in archivo_ids)
    where_clause = f"WHERE arc.id IN ({placeholders})"
    params = archivo_ids
  else:
    where_clause = ""
    params = []

  query = f"""
    SELECT
        arc.id AS archivo_id,
        arc.ruta_local,
        arc.titulo_capitulo,
        arc.numero_volumen,
        arc.numero_capitulo,
        arc.formato,
        arc.fecha_publicacion,
        arc.estado_lectura,
        arc.progreso_pagina,
        arc.total_paginas,
        arc.hash_sha256,
        o.id AS obra_id,
        o.titulo AS obra_titulo,
        o.tipo AS obra_tipo,
        o.estado AS obra_estado,
        o.sinopsis AS obra_sinopsis,
        a.id AS autor_id,
        a.nombre AS autor_nombre
    FROM archivos arc
    LEFT JOIN obras o ON arc.obra_id = o.id
    LEFT JOIN obras_autores oa ON o.id = oa.obra_id
    LEFT JOIN autores a ON oa.autor_id = a.id
    {where_clause}
    """

  cursor.execute(query, params)
  filas = cursor.fetchall()

  if not filas:
    conn.close()
    return {"status": "error", "message": "No se encontraron registros."}

  # 2. Estructurar el diccionario de metadatos para metadata.json
  metadata = {
      "version_formato": "1.0",
      "exportado_en": datetime.now(timezone.utc).isoformat(),
      "total_archivos": len(filas),
      "obras": {},
      "autores": {},
      "archivos": [],
  }

  archivos_a_procesar = []

  for f in filas:
    # Agregar Autor si existe
    if f["autor_id"] and f["autor_id"] not in metadata["autores"]:
      metadata["autores"][f["autor_id"]] = {"nombre": f["autor_nombre"]}

    # Agregar Obra si existe
    if f["obra_id"] and f["obra_id"] not in metadata["obras"]:
      metadata["obras"][f["obra_id"]] = {
          "titulo": f["obra_titulo"],
          "tipo": f["obra_tipo"],
          "estado": f["obra_estado"],
          "sinopsis": f["obra_sinopsis"],
      }

    # Definir la estructura interna dentro del archivo ZIP
    autor_folder = sanitizar_nombre(f["autor_nombre"] or "Sin Autor")
    obra_folder = sanitizar_nombre(f["obra_titulo"] or "Sin Obra")
    path_origen = Path(f["ruta_local"])

    # Generar ruta interna dentro del ZIP: Autor/Obra/NombreArchivo.ext
    nombre_archivo_zip = path_origen.name
    ruta_interna_zip = f"{autor_folder}/{obra_folder}/{nombre_archivo_zip}"

    # Metadatos individuales por archivo (preserva progreso de lectura)
    metadata["archivos"].append({
        "id": f["archivo_id"],
        "obra_id": f["obra_id"],
        "autor_id": f["autor_id"],
        "titulo_capitulo": f["titulo_capitulo"],
        "numero_volumen": f["numero_volumen"],
        "numero_capitulo": f["numero_capitulo"],
        "formato": f["formato"],
        "fecha_publicacion": f["fecha_publicacion"],
        "estado_lectura": f["estado_lectura"],
        "progreso_pagina": f["progreso_pagina"],
        "total_paginas": f["total_paginas"],
        "hash_sha256": f["hash_sha256"],
        "ruta_zip": ruta_interna_zip,
    })

    archivos_a_procesar.append(
        {"origen": path_origen, "destino_zip": ruta_interna_zip}
    )

  conn.close()

  # 3. Empaquetar todo en el archivo ZIP
  comprimidos = 0
  omitidos = 0

  with zipfile.ZipFile(
      zip_output_path, "w", compression=zipfile.ZIP_DEFLATED
  ) as zipf:
    # Escribir el manifiesto JSON en la raíz del ZIP
    metadata_bytes = json.dumps(
        metadata, indent=2, ensure_ascii=False
    ).encode("utf-8")
    zipf.writestr("metadata.json", metadata_bytes)

    # Añadir cada archivo físico
    for item in archivos_a_procesar:
      p_origen = item["origen"]
      if p_origen.exists() and p_origen.is_file():
        zipf.write(p_origen, arcname=item["destino_zip"])
        comprimidos += 1
      else:
        print(f"[WARN] Archivo omitido (no encontrado): {p_origen}")
        omitidos += 1

  return {
      "status": "ok",
      "zip_path": zip_output_path,
      "archivos_comprimidos": comprimidos,
      "archivos_omitidos": omitidos,
  }

```

---

### Estructura Interna del Archivo ZIP Generado

Al abrir el archivo `.zip`, el usuario o el software cliente encontrará la siguiente disposición:

```text
biblioteca_exportada.zip
├── metadata.json
├── Gege Akutami/
│   └── Jujutsu Kaisen/
│       ├── Vol_01.cbz
│       └── Vol_02.cbz
└── Rifujin na Magonote/
    └── Mushoku Tensei/
        └── Vol_01 - Capitulo_01.epub

```

### Ejemplo del Manifiesto `metadata.json`

```json
{
  "version_formato": "1.0",
  "exportado_en": "2026-08-22T06:17:00.000Z",
  "total_archivos": 1,
  "autores": {
    "1": { "nombre": "Rifujin na Magonote" }
  },
  "obras": {
    "10": {
      "titulo": "Mushoku Tensei",
      "tipo": "LIGHT_NOVEL",
      "estado": "COMPLETED",
      "sinopsis": "Un hombre de 34 años renace en un mundo de fantasía..."
    }
  },
  "archivos": [
    {
      "id": 105,
      "obra_id": 10,
      "autor_id": 1,
      "titulo_capitulo": "Infancia",
      "numero_volumen": 1,
      "numero_capitulo": 1,
      "formato": "EPUB",
      "estado_lectura": "LEYENDO",
      "progreso_pagina": 45,
      "total_paginas": 280,
      "hash_sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
      "ruta_zip": "Rifujin na Magonote/Mushoku Tensei/Vol_01 - Capitulo_01.epub"
    }
  ]
}

```
