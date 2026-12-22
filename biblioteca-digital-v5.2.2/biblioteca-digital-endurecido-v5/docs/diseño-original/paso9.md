Muestra la lógica en código para leer un ZIP generado con este formato e importar los libros y metadatos en la base de datos.

Esta es la lógica completa en Python para importar un archivo `.zip` (generado por el exportador previo), descomprimir los archivos en el disco y **sincronizar los metadatos en la base de datos SQLite**, resolviendo duplicados de autores y obras de forma transaccional.

### Código del Importador (`zip_importer.py`)

```python
import json
import os
import sqlite3
import zipfile
from pathlib import Path


def _es_ruta_segura(base_dir: Path, target_path: Path) -> bool:
  """Previene ataques de descompresión 'Zip Slip' (Path Traversal)."""
  try:
    return target_path.resolve().is_relative_to(base_dir.resolve())
  except AttributeError:
    # Compatibilidad con Python < 3.9
    return str(target_path.resolve()).startswith(str(base_dir.resolve()))


def importar_biblioteca_desde_zip(
    zip_input_path: str, db_path: str, carpeta_destino: str
) -> dict:
  """Lee un ZIP con metadata.json e importa las obras, autores, archivos y estado de lectura.

  :param zip_input_path: Ruta al archivo .zip a importar.
  :param db_path: Ruta a la base de datos SQLite objetivo.
  :param carpeta_destino: Carpetas en disco donde se extraerán los archivos.
  """
  zip_path = Path(zip_input_path)
  dest_base = Path(carpeta_destino).resolve()

  if not zip_path.exists():
    return {
        "status": "error",
        "message": f"El archivo ZIP {zip_input_path} no existe.",
    }

  # 1. Abrir ZIP y leer metadata.json
  with zipfile.ZipFile(zip_path, "r") as zipf:
    if "metadata.json" not in zipf.namelist():
      return {
          "status": "error",
          "message": (
              "El archivo ZIP no contiene un manifesto 'metadata.json' válido."
          ),
      }

    with zipf.open("metadata.json") as f:
      metadata = json.loads(f.read().decode("utf-8"))

    conn = sqlite3.connect(db_path)
    conn.execute("PRAGMA foreign_keys = ON;")
    cursor = conn.cursor()

    mapa_autores_ids = {}  # { old_id_zip: new_id_db }
    mapa_obras_ids = {}  # { old_id_zip: new_id_db }

    try:
      # 2. Procesar Autores (Evita duplicados por nombre)
      autores_json = metadata.get("autores", {})
      for old_autor_id_str, data_autor in autores_json.items():
        nombre = data_autor.get("nombre")
        if not nombre:
          continue

        cursor.execute("SELECT id FROM autores WHERE nombre = ?", (nombre,))
        row = cursor.fetchone()

        if row:
          new_autor_id = row[0]
        else:
          cursor.execute(
              "INSERT INTO autores (nombre) VALUES (?)", (nombre,)
          )
          new_autor_id = cursor.lastrowid

        mapa_autores_ids[int(old_autor_id_str)] = new_autor_id

      # 3. Procesar Obras (Evita duplicados por título)
      obras_json = metadata.get("obras", {})
      for old_obra_id_str, data_obra in obras_json.items():
        titulo = data_obra.get("titulo")
        tipo = data_obra.get("tipo", "OTHER")

        cursor.execute(
            "SELECT id FROM obras WHERE titulo = ? AND tipo = ?", (titulo, tipo)
        )
        row = cursor.fetchone()

        if row:
          new_obra_id = row[0]
        else:
          cursor.execute(
              """
                        INSERT INTO obras (titulo, tipo, estado, sinopsis)
                        VALUES (?, ?, ?, ?)
                    """,
              (
                  titulo,
                  tipo,
                  data_obra.get("estado", "UNKNOWN"),
                  data_obra.get("sinopsis"),
              ),
          )
          new_obra_id = cursor.lastrowid

        mapa_obras_ids[int(old_obra_id_str)] = new_obra_id

      # 4. Extraer Archivos Físicos y Vincular Registros
      archivos_importados = 0
      archivos_omitiendo_duplicados = 0

      for arc in metadata.get("archivos", []):
        ruta_zip_interna = arc.get("ruta_zip")
        if not ruta_zip_interna or ruta_zip_interna not in zipf.namelist():
          continue

        # Determinar ruta final de extracción en disco
        target_file_path = dest_base / ruta_zip_interna

        if not _es_ruta_segura(dest_base, target_file_path):
          print(f"[SECURITY] Ruta no segura detectada en ZIP: {target_file_path}")
          continue

        target_file_path.parent.mkdir(parents=True, exist_ok=True)

        # Extraer el archivo si no existe localmente
        if not target_file_path.exists():
          zipf.extract(ruta_zip_interna, path=dest_base)

        # Mapear las claves foráneas
        old_obra_id = arc.get("obra_id")
        new_obra_id = mapa_obras_ids.get(old_obra_id) if old_obra_id else None

        old_autor_id = arc.get("autor_id")
        new_autor_id = (
            mapa_autores_ids.get(old_autor_id) if old_autor_id else None
        )

        # Re-vincular Obra con Autor si ambos existen
        if new_obra_id and new_autor_id:
          cursor.execute(
              """
                        INSERT OR IGNORE INTO obras_autores (obra_id, autor_id, rol)
                        VALUES (?, ?, 'AUTOR')
                    """,
              (new_obra_id, new_autor_id),
          )

        # Verificar si el archivo ya existe por Hash SHA256 o por Ruta Local
        hash_file = arc.get("hash_sha256")
        cursor.execute(
            """
                    SELECT id FROM archivos
                    WHERE hash_sha256 = ? OR ruta_local = ?
                """,
            (hash_file, str(target_file_path)),
        )

        file_row = cursor.fetchone()

        if file_row:
          # Si el archivo ya existe, se actualiza el progreso si el del ZIP es mayor
          cursor.execute(
              """
                        UPDATE archivos SET
                            progreso_pagina = MAX(progreso_pagina, ?),
                            estado_lectura = CASE
                                WHEN ? = 'TERMINADO' THEN 'TERMINADO'
                                ELSE estado_lectura
                            END
                        WHERE id = ?
                    """,
              (
                  arc.get("progreso_pagina", 0),
                  arc.get("estado_lectura"),
                  file_row[0],
              ),
          )
          archivos_omitiendo_duplicados += 1
        else:
          # Insertar nuevo archivo
          tamano_bytes = (
              target_file_path.stat().st_size
              if target_file_path.exists()
              else 0
          )

          cursor.execute(
              """
                        INSERT INTO archivos (
                            obra_id, titulo_capitulo, numero_volumen, numero_capitulo,
                            ruta_local, formato, tamano_bytes, hash_sha256,
                            fecha_publicacion, estado_lectura, progreso_pagina, total_paginas
                        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                    """,
              (
                  new_obra_id,
                  arc.get("titulo_capitulo"),
                  arc.get("numero_volumen"),
                  arc.get("numero_capitulo"),
                  str(target_file_path),
                  arc.get("formato", "OTHER"),
                  tamano_bytes,
                  hash_file,
                  arc.get("fecha_publicacion"),
                  arc.get("estado_lectura", "NO_LEIDO"),
                  arc.get("progreso_pagina", 0),
                  arc.get("total_paginas", 0),
              ),
          )
          archivos_importados += 1

      conn.commit()

      return {
          "status": "ok",
          "archivos_nuevos_importados": archivos_importados,
          "archivos_existentes_actualizados": archivos_omitiendo_duplicados,
          "autores_mapeados": len(mapa_autores_ids),
          "obras_mapeadas": len(mapa_obras_ids),
      }

    except Exception as e:
      conn.rollback()
      return {"status": "error", "message": f"Error procesando la importación: {e}"}
    finally:
      conn.close()

```

---

### Aspectos Destacados de esta Implementación

1. **Seguridad Integrada (Path Traversal Protection):** La función `_es_ruta_segura` valida que ningún archivo malicioso dentro del ZIP intente escribirse fuera de la carpeta de destino mediante rutas relativas como `../../`.
2. **Desduplicación Inteligente:**
* **Autores y Obras:** Si un autor o serie ya existe en la base de datos (coincidencia de nombre/título), el script no los duplica; reasigna las claves foráneas hacia los IDs existentes.
* **Archivos:** Si el archivo ya estaba registrado (identificado por su hash SHA256 o ruta física), sincroniza el estado conservando el mayor progreso de lectura alcanzado.


3. **Mantenimiento Transaccional (`conn.rollback()`):** Si ocurre un error a mitad de la descompresión o la inserción de datos SQL, la base de datos revierte los cambios para evitar dejar datos corruptos o incompletos.
