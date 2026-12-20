Explica la lógica en código (Rust/Python) para renombrar y mover físicamente carpetas según plantillas usando esta base de datos.

La reorganización física de archivos requiere un flujo en tres fases: **saneamiento de nombres** (para evitar caracteres no válidos en el sistema operativo), **interpolación de plantillas** y **movimiento físico con actualización transaccional** de la base de datos.

### Implementación en Python

```python
import os
import re
import shutil
import sqlite3
from pathlib import Path


def sanitizar_nombre(texto: str) -> str:
  """Elimina caracteres ilegales en Windows, macOS y Linux."""
  if not texto:
    return ""
  # Reemplaza \ / : * ? " < > | por guiones bajos
  limpio = re.sub(r'[\\/:*?"<>|]', "_", texto)
  # Elimina puntos y espacios al final (incompatibles con Windows)
  return limpio.strip(". ")


def reorganizar_biblioteca(
    db_path: str, carpeta_base: str, plantilla: str
) -> None:
  """Reorganiza archivos físicamente según una plantilla.

  Ejemplo de plantilla: "{autor}/{obra}/Vol_{volumen} - {capitulo}
  {titulo}.{ext}"
  """
  conn = sqlite3.connect(db_path)
  cursor = conn.cursor()

  # 1. Obtener metadatos uniendo las tablas de la DB
  query = """
    SELECT
        arc.id AS archivo_id,
        arc.ruta_local,
        arc.numero_volumen,
        arc.numero_capitulo,
        arc.titulo_capitulo,
        arc.formato,
        o.titulo AS obra_titulo,
        COALESCE(a.nombre, 'Sin Autor') AS autor_nombre
    FROM archivos arc
    LEFT JOIN obras o ON arc.obra_id = o.id
    LEFT JOIN obras_autores oa ON o.id = oa.obra_id
    LEFT JOIN autores a ON oa.autor_id = a.id
    """

  cursor.execute(query)
  archivos = cursor.fetchall()
  path_base = Path(carpeta_base).resolve()

  for fila in archivos:
    (
        file_id,
        ruta_actual_str,
        vol,
        cap,
        titulo_cap,
        formato,
        obra_titulo,
        autor_nombre,
    ) = fila
    path_actual = Path(ruta_actual_str)

    # Verificar existencia física del archivo
    if not path_actual.exists():
      print(f"[SKIP] Archivo no encontrado en disco: {path_actual}")
      continue

    # 2. Formatear variables para la plantilla
    ext = (
        formato.lower()
        if formato
        else path_actual.suffix.lstrip(".").lower()
    )
    vol_str = f"{vol:02g}" if vol is not None else "01"
    cap_str = f"{cap:03g}" if cap is not None else "001"

    datos_plantilla = {
        "autor": sanitizar_nombre(autor_nombre),
        "obra": sanitizar_nombre(obra_titulo or "Sin Titulo"),
        "volumen": vol_str,
        "capitulo": cap_str,
        "titulo": sanitizar_nombre(titulo_cap or ""),
        "ext": ext,
    }

    # 3. Interpolar la plantilla y resolver la nueva ruta
    relativa_nueva = plantilla.format(**datos_plantilla)
    relativa_nueva = re.sub(
        r"_+", "_", relativa_nueva
    )  # Limpia subguiones dobles
    nueva_ruta = (path_base / relativa_nueva).resolve()

    # Si la ruta no cambia, se omite
    if path_actual == nueva_ruta:
      continue

    # 4. Crear carpetas de destino si no existen
    nueva_ruta.parent.mkdir(parents=True, exist_ok=True)

    # Evitar colisiones de nombres añadiendo un contador
    if nueva_ruta.exists():
      contador = 1
      stem = nueva_ruta.stem
      while nueva_ruta.exists():
        nueva_ruta = nueva_ruta.parent / f"{stem}_{contador}.{ext}"
        contador += 1

    # 5. Mover archivo físico y actualizar SQLite en una sola transacción
    try:
      carpeta_padre_antigua = path_actual.parent
      shutil.move(str(path_actual), str(nueva_ruta))

      cursor.execute(
          "UPDATE archivos SET ruta_local = ? WHERE id = ?",
          (str(nueva_ruta), file_id),
      )
      conn.commit()

      # Limpiar carpetas vacías dejadas atrás
      if (
          carpeta_padre_antigua != path_base
          and not any(carpeta_padre_antigua.iterdir())
      ):
        carpeta_padre_antigua.rmdir()

    except Exception as e:
      conn.rollback()
      print(f"[ERROR] No se pudo mover {path_actual}: {e}")

  conn.close()

```

---

**Consideraciones Clave de Arquitectura:**

* **Atomicidad:** Si la operación de movimiento en disco falla, la transacción de la base de datos se revierte (`conn.rollback()`), manteniendo la consistencia entre la base de datos y el disco duro.
* **Manejo de Colisiones:** Si dos archivos generan la misma ruta final (por ejemplo, dos capítulos con el mismo número sin título), el script apéndice un contador (`_1`, `_2`) antes de la extensión para evitar sobreescribir información.
* **Limpieza de Carpetas Vacías:** Al mover un archivo a una nueva jerarquía, el script remueve los directorios antiguos si quedaron totalmente vacíos.
