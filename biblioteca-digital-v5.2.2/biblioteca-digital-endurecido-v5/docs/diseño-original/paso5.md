Explica cómo implementar un sistema de monitoreo en segundo plano (File Watcher) con Python o Rust para detectar cuando el usuario añade o elimina archivos de sus carpetas.

El sistema de monitoreo en tiempo real (*File Watcher*) utiliza eventos del sistema operativo (inotify en Linux, FSEvents en macOS, ReadDirectoryChangesW en Windows) para detectar cambios en el disco sin saturar la CPU con escaneos periódicos.

En Python, la librería standard para esto es `watchdog`.

---

### Implementación del Monitoreador de Archivos

Este módulo captura creaciones, eliminaciones y renombres de archivos, manejando el problema común de los **archivos parcialmente escritos** (por ejemplo, cuando un navegador o cliente Torrent está descargando un PDF).

```python
import os
import sqlite3
import time
from pathlib import Path
from watchdog.events import FileSystemEventHandler
from watchdog.observers import Observer


class BibliotecaWatcherHandler(FileSystemEventHandler):

  def __init__(self, db_path: str, extensiones_validas=None):
    self.db_path = db_path
    self.extensiones = extensiones_validas or {
        '.pdf',
        '.epub',
        '.cbz',
        '.cbr',
        '.mobi',
        '.azw3',
    }

  def _obtener_conexion(self):
    return sqlite3.connect(self.db_path)

  def _es_archivo_valido(self, ruta: str) -> bool:
    path = Path(ruta)
    return path.suffix.lower() in self.extensiones and not path.name.startswith(
        '.'
    )

  def _esperar_escritura_completa(
      self, ruta: str, timeout: int = 10, intervalo: float = 0.5
  ) -> bool:
    """Evita procesar archivos mientras se están copiando o descargando.

    Espera a que el tamaño del archivo se estabilice.
    """
    tamano_previo = -1
    inicio = time.time()

    while time.time() - inicio < timeout:
      try:
        tamano_actual = os.path.getsize(ruta)
        if tamano_actual == tamano_previo and tamano_actual > 0:
          return True
        tamano_previo = tamano_actual
      except FileNotFoundError:
        return False
      time.sleep(intervalo)
    return False

  def on_created(self, event):
    """Detecta cuando el usuario añade un nuevo libro o PDF."""
    if event.is_directory or not self._es_archivo_valido(event.src_path):
      return

    ruta = event.src_path
    if not self._esperar_escritura_completa(ruta):
      return

    formato = Path(ruta).suffix.lstrip('.').upper()
    tamano = os.path.getsize(ruta)

    conn = self._obtener_conexion()
    cursor = conn.cursor()

    # Se inserta el archivo huérfano (sin obra asignada aún)
    cursor.execute(
        """
        INSERT INTO archivos (ruta_local, formato, tamano_bytes, estado_lectura)
        VALUES (?, ?, ?, 'NO_LEIDO')
        ON CONFLICT(ruta_local) DO NOTHING
    """,
        (ruta, formato, tamano),
    )

    conn.commit()
    conn.close()
    print(f'[WATCHER] Archivo detectado e indexado: {ruta}')

  def on_deleted(self, event):
    """Detecta cuando el usuario borra un archivo desde el explorador."""
    if event.is_directory or not self._es_archivo_valido(event.src_path):
      return

    conn = self._obtener_conexion()
    cursor = conn.cursor()

    # Elimina la referencia física en la base de datos
    cursor.execute(
        'DELETE FROM archivos WHERE ruta_local = ?', (event.src_path,)
    )

    conn.commit()
    conn.close()
    print(f'[WATCHER] Archivo removido de la base de datos: {event.src_path}')

  def on_moved(self, event):
    """Detecta si el usuario renombra o mueve un archivo dentro del disco.

    Mantiene el historial de lectura intacto actualizando solo la ruta.
    """
    if event.is_directory:
      return

    conn = self._obtener_conexion()
    cursor = conn.cursor()

    cursor.execute(
        'UPDATE archivos SET ruta_local = ? WHERE ruta_local = ?',
        (event.dest_path, event.src_path),
    )

    conn.commit()
    conn.close()
    print(
        f'[WATCHER] Ruta actualizada: {event.src_path} -> {event.dest_path}'
    )


# ============================================================================
# INICIALIZACIÓN DEL SERVICIO EN SEGUNDO PLANO
# ============================================================================
def iniciar_monitoreo(carpeta_a_observar: str, db_path: str):
  event_handler = BibliotecaWatcherHandler(db_path)
  observer = Observer()
  observer.schedule(event_handler, path=carpeta_a_observar, recursive=True)

  observer.start()
  print(f'Monitoreando cambios en: {carpeta_a_observar}')

  try:
    while True:
      time.sleep(1)
  except KeyboardInterrupt:
    observer.stop()
  observer.join()

```

---

### Puntos Clave de la Arquitectura

1. **`on_moved` preserva metadatos:** Si el usuario renombra o mueve un capítulo manualmente desde Windows Explorer o Finder, la base de datos solo actualiza la columna `ruta_local`. De este modo **no se pierde el estado de lectura ni el progreso en páginas**.
2. **`_esperar_escritura_completa`:** Es crítico para archivos grandes (como un PDF de 200MB o un manga en `.cbz`). Evita que el software intente extraer metadatos o calcular hashes de un archivo corrupto que aún no ha terminado de escribirse.
3. **Escaneo Recursivo (`recursive=True`):** Detecta cambios dentro de cualquier subcarpeta de la biblioteca digital automáticamente.
