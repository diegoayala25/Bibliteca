Explica la estructura de componentes en React/Vue y la comunicación mediante eventos con el backend de Tauri/Rust.

La arquitectura de una aplicación **Tauri + React/Vue** separa claramente las responsabilidades: **Rust** gestiona el rendimiento, la base de datos (SQLite), el acceso al sistema de archivos y las tareas en segundo plano (File Watcher, scrapers), mientras que **React / Vue** se encarga exclusivamente de la interfaz gráfica y la experiencia de usuario.

---

### 1. Patrones de Comunicación IPC en Tauri

Existen dos mecanismos principales para conectar la UI con Rust:

| Patrón IPC | Método Tauri | Dirección | Caso de Uso en la Biblioteca |
| --- | --- | --- | --- |
| **Request / Response** | `invoke('comando', { args })` | UI ➔ Rust (Devuelve `Promise`) | Buscar libros, guardar progreso de lectura, actualizar metadatos manuales. |
| **Event Stream (Pub/Sub)** | `emit('evento', payload)` / `listen()` | Rust ➔ UI (Unidireccional / Async) | **File Watcher** detecta un nuevo archivo en disco, avance del scraper masivo (1/100 libros), estado de sincronización. |

---

### 2. Estructura de Componentes en el Frontend (React / TypeScript)

Para mantener una arquitectura modular y limpia, la estructura del proyecto se organiza separando la capa de presentación de los wrappers de Tauri:

```text
src/
├── assets/                  # CSS global, temas, iconos
├── components/              # Componentes visuales
│   ├── layout/              # Header, Sidebar, InspectorPanel, StatusBar
│   ├── library/             # BookGrid, BookCard, BookList, FileTree
│   ├── reader/              # EpubReader, PdfReader, ReaderToolbar
│   └── common/              # SearchInput, FilterBadge, Modal
├── hooks/                   # Custom Hooks para Tauri
│   ├── useTauriEvent.ts     # Hook genérico para escuchar eventos de Rust
│   ├── useFileWatcher.ts    # Reacción a archivos añadidos/eliminados
│   └── useLibraryStore.ts   # Estado global (Zustand / Pinia)
├── services/                # Wrappers fuertemente tipados para `invoke`
│   └── tauriCommands.ts     # Funciones TS que llaman a los comandos de Rust
└── types/                   # Interfaces TS sincronizadas con las Structs de Rust
    └── library.ts           # Interface Libro, Archivo, Metadatos

```

---

### 3. Implementación del Backend en Rust (`src-tauri/src/main.rs`)

Rust expone comandos mediante el atributo `#[tauri::command]` y emite eventos globales usando el `AppHandle`.

```rust
use tauri::{AppHandle, Emitter, State};
use serde::{Serialize, Deserialize};

// DTO compatible con TypeScript
#[derive(Serialize, Deserialize, Clone)]
pub struct LibroDTO {
    pub id: i64,
    pub titulo: String,
    pub autor: String,
    pub progreso_pagina: i32,
    pub total_paginas: i32,
}

// 1. COMANDO REQUEST/RESPONSE (invoke)
#[tauri::command]
async fn buscar_libros(query: String, db: State<'_, DatabaseConnection>) -> Result<Vec<LibroDTO>, String> {
    db.ejecutar_busqueda(&query)
      .map_err(|e| e.to_string())
}

// 2. TAREA EN SEGUNDO PLANO QUE EMITE EVENTOS (File Watcher)
pub fn iniciar_file_watcher(app_handle: AppHandle, ruta_monitoreada: String) {
    std::thread::spawn(move || {
        // Simulación de detección de nuevo archivo por notify-rs
        loop {
            std::thread::sleep(std::time::Duration::from_secs(10));

            let nuevo_libro = LibroDTO {
                id: 99,
                titulo: "Nuevo Manga Detectado.cbz".into(),
                autor: "Desconocido".into(),
                progreso_pagina: 0,
                total_paginas: 180,
            };

            // Emite un evento asíncrono hacia el Frontend
            app_handle.emit("libro-detectado-en-disco", nuevo_libro).unwrap();
        }
    });
}

```

---

### 4. Capa de Integración en el Frontend

#### A. Wrapper Tipado de Comandos (`services/tauriCommands.ts`)

Evita escribir llamadas `invoke` dispersas por el código y proporciona tipado estricto.

```typescript
import { invoke } from '@tauri-apps/api/core';
import { LibroDTO } from '../types/library';

export const api = {
  buscarLibros: async (query: string): Promise<LibroDTO[]> => {
    return await invoke<LibroDTO[]>('buscar_libros', { query });
  },

  actualizarProgreso: async (id: number, pagina: number): Promise<void> => {
    return await invoke<void>('actualizar_progreso', { id, pagina });
  }
};

```

#### B. Custom Hook Genérico para Eventos (`hooks/useTauriEvent.ts`)

Escucha eventos globales emitidos por Rust y los limpia automáticamente cuando el componente se desmonta.

```typescript
import { useEffect } from 'react';
import { listen, Event } from '@tauri-apps/api/event';

export function useTauriEvent<T>(eventName: string, handler: (payload: T) => void) {
  useEffect(() => {
    // Suscribirse al evento de Tauri
    const unlistenPromise = listen<T>(eventName, (event: Event<T>) => {
      handler(event.payload);
    });

    // Limpieza al desmontar el componente (evita fugas de memoria)
    return () => {
      unlistenPromise.then((unlisten) => unlisten());
    };
  }, [eventName, handler]);
}

```

---

### 5. Componente Principal Integrado (`LibraryView.tsx`)

Demuestra la combinación de búsqueda vía `invoke` y recepción de eventos en vivo desde Rust.

```tsx
import React, { useState, useEffect } from 'react';
import { api } from '../services/tauriCommands';
import { useTauriEvent } from '../hooks/useTauriEvent';
import { LibroDTO } from '../types/library';

export const LibraryView: React.FC = () => {
  const [libros, setLibros] = useState<LibroDTO[]>([]);
  const [busqueda, setBusqueda] = useState('');
  const [notificacion, setNotificacion] = useState<string | null>(null);

  // 1. Carga inicial / Búsqueda (Request-Response)
  useEffect(() => {
    api.buscarLibros(busqueda).then(setLibros);
  }, [busqueda]);

  // 2. Escuchar en tiempo real cuando el File Watcher de Rust detecte un nuevo libro
  useTauriEvent<LibroDTO>('libro-detectado-en-disco', (nuevoLibro) => {
    setLibros((prev) => [nuevoLibro, ...prev]);
    setNotificacion(`¡Nuevo archivo indexado!: ${nuevoLibro.titulo}`);

    setTimeout(() => setNotificacion(null), 4000);
  });

  return (
    <div className="library-container">
      {notificacion && <div className="toast-banner">{notificacion}</div>}

      <input
        type="text"
        placeholder="Buscar por autor, título..."
        value={busqueda}
        onChange={(e) => setBusqueda(e.target.value)}
      />

      <div className="grid-books">
        {libros.map((libro) => (
          <div key={libro.id} className="book-card">
            <h4>{libro.titulo}</h4>
            <p>{libro.autor}</p>
            <span>Progreso: {libro.progreso_pagina} / {libro.total_paginas}</span>
          </div>
        ))}
      </div>
    </div>
  );
};

```

---

### Diagrama de Flujo de Datos

```text
[ Interfaz React / Vue ]
        │
        │─── 1. invoke('buscar_libros') ──────────────┐
        │                                              ▼
        │                                   [ Comando en Rust ]
        │                                              │
        │                                              ▼
        │                                   [ Consulta SQLite ]
        │                                              │
        │◄── 2. Retorna Promise<LibroDTO[]> ───────────┘
        │
        │
        │◄── 3. listen('libro-detectado-en-disco') ───┐
        │                                              │
                                            [ File Watcher (Thread) ]
                                            (Detecta archivo .epub)

```
