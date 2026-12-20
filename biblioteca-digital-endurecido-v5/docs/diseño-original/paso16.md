Muestra un ejemplo de componente en React/Vue para controlar la lectura por voz con barra de velocidad, play/pausa y resaltado de oraciones.

Este componente en **React + TypeScript** se conecta con el backend mediante eventos en tiempo real. Recibe el índice de la oración que se está reproduciendo en ese instante para aplicar el efecto de **resaltado tipo karaoke**, y permite controlar el estado de lectura (Play/Pausa/Detener) y la velocidad de síntesis.

---

### 1. Componente React (`TTSPlayer.tsx`)

```tsx
import React, { useState, useEffect } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import './TTSPlayer.css';

interface TTSPlayerProps {
  archivoId: number;
  // Párrafo u oraciones procesadas desde el backend
  oraciones: string[];
}

export const TTSPlayer: React.FC<TTSPlayerProps> = ({ archivoId, oraciones }) => {
  const [reproduciendo, setReproduciendo] = useState<boolean>(false);
  const [oracionActual, setOracionActual] = useState<number>(0);
  const [velocidad, setVelocidad] = useState<number>(1.0);

  // 1. Escuchar el progreso de lectura emitido desde Rust (en tiempo real)
  useEffect(() => {
    const unlistenPromise = listen<{ indiceOracion: number }>('tts-progreso', (event) => {
      setOracionActual(event.payload.indiceOracion);
    });

    // Evento de fin de lectura
    const unlistenFinPromise = listen('tts-finalizado', () => {
      setReproduciendo(false);
      setOracionActual(0);
    });

    return () => {
      unlistenPromise.then((unlisten) => unlisten());
      unlistenFinPromise.then((unlisten) => unlisten());
    };
  }, []);

  // 2. Controladores de Reproducción Vía Comandos Tauri (IPC)
  const toggleReproduccion = async () => {
    if (reproduciendo) {
      await invoke('tts_pausar');
      setReproduciendo(false);
    } else {
      await invoke('tts_reproducir', {
        archivoId,
        oraciones,
        oracionInicio: oracionActual,
        velocidad
      });
      setReproduciendo(true);
    }
  };

  const cambiarVelocidad = async (nuevaVelocidad: number) => {
    setVelocidad(nuevaVelocidad);
    if (reproduciendo) {
      await invoke('tts_cambiar_velocidad', { velocidad: nuevaVelocidad });
    }
  };

  const cambiarOracionManual = async (nuevoIndice: number) => {
    if (nuevoIndice >= 0 && nuevoIndice < oraciones.length) {
      setOracionActual(nuevoIndice);
      if (reproduciendo) {
        await invoke('tts_saltar_a_oracion', { indice: nuevoIndice });
      }
    }
  };

  return (
    <div className="tts-reader-container">
      {/* A. VISOR DE TEXTO CON RESALTADO TIPO KARAOKE */}
      <div className="text-display-box">
        {oraciones.map((oracion, idx) => (
          <span
            key={idx}
            className={`sentence-item ${idx === oracionActual ? 'active-highlight' : ''}`}
            onClick={() => cambiarOracionManual(idx)}
            title="Haz clic para leer desde aquí"
          >
            {oracion}{' '}
          </span>
        ))}
      </div>

      {/* B. BARRA FLOTANTE DE CONTROLES TTS */}
      <div className="tts-controls-bar">
        {/* Botones de Navegación de Oración */}
        <button
          className="btn-control"
          onClick={() => cambiarOracionManual(oracionActual - 1)}
          disabled={oracionActual <= 0}
        >
          ⏮
        </button>

        {/* Botón Principal Play / Pausa */}
        <button className="btn-control btn-play" onClick={toggleReproduccion}>
          {reproduciendo ? '⏸️ Pausa' : '▶️ Leer'}
        </button>

        <button
          className="btn-control"
          onClick={() => cambiarOracionManual(oracionActual + 1)}
          disabled={oracionActual >= oraciones.length - 1}
        >
          ⏭
        </button>

        {/* Indicador de Estado */}
        <span className="progress-label">
          Oración {oracionActual + 1} de {oraciones.length}
        </span>

        {/* Control Deslizante de Velocidad (0.5x a 2.0x) */}
        <div className="speed-picker">
          <label htmlFor="speed-range">⚡ {velocidad.toFixed(2)}x</label>
          <input
            id="speed-range"
            type="range"
            min="0.5"
            max="2.0"
            step="0.25"
            value={velocidad}
            onChange={(e) => cambiarVelocidad(parseFloat(e.target.value))}
          />
        </div>
      </div>
    </div>
  );
};

```

---

### 2. Estilos CSS (`TTSPlayer.css`)

```css
.tts-reader-container {
  display: flex;
  flex-direction: column;
  height: 100%;
  position: relative;
  background-color: #121212;
  color: #e0e0e0;
}

/* Área de Texto con Auto-Scroll */
.text-display-box {
  flex: 1;
  padding: 30px;
  font-size: 1.25rem;
  line-height: 1.8;
  overflow-y: auto;
  user-select: text;
}

/* Estilo base de cada oración */
.sentence-item {
  cursor: pointer;
  padding: 2px 4px;
  border-radius: 4px;
  transition: background-color 0.2s ease, color 0.2s ease;
}

.sentence-item:hover {
  background-color: rgba(255, 255, 255, 0.1);
}

/* Resaltado Activo (Efecto Karaoke) */
.sentence-item.active-highlight {
  background-color: #facc15; /* Amarillo brillante */
  color: #000000;            /* Texto negro para alto contraste */
  font-weight: 600;
  box-shadow: 0 0 10px rgba(250, 204, 21, 0.4);
}

/* Barra Flotante de Control Inferior */
.tts-controls-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 15px;
  padding: 12px 24px;
  background-color: #1e1e2e;
  border-top: 1px solid #313244;
  box-shadow: 0 -4px 20px rgba(0, 0, 0, 0.5);
}

.btn-control {
  background: #313244;
  border: none;
  color: #ffffff;
  padding: 8px 14px;
  border-radius: 6px;
  cursor: pointer;
  font-size: 1rem;
}

.btn-control:disabled {
  opacity: 0.4;
  cursor: not-allowed;
}

.btn-play {
  background: #89b4fa;
  color: #11111b;
  font-weight: bold;
  padding: 10px 20px;
}

.progress-label {
  font-size: 0.9rem;
  color: #a6adc8;
}

.speed-picker {
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: 0.9rem;
}

.speed-picker input[type="range"] {
  accent-color: #89b4fa;
  cursor: pointer;
}

```

---

### 3. Integración con el Backend de Rust

Cuando se presiona **"Leer"**, el frontend invoca `tts_reproducir`. El backend en Rust realiza la síntesis en un hilo secundario y emite periódicamente el evento `tts-progreso`:

```rust
// Ejemplo en Rust enviando la posición en tiempo real
use tauri::Emitter;

pub fn stream_lectura_tts(app_handle: tauri::AppHandle, oraciones: Vec<String>, velocidad: f32) {
    std::thread::spawn(move || {
        for (index, oracion) in oraciones.iter().enumerate() {
            // 1. Notificar al Frontend qué oración se está leyendo
            let _ = app_handle.emit("tts-progreso", serde_json::json!({ "indiceOracion": index }));

            // 2. Ejecutar la síntesis con Piper o SAPI5 para esta oración
            sintetizar_y_reproducir_audio(oracion, velocidad);
        }

        // Notificar que la lectura ha terminado
        let _ = app_handle.emit("tts-finalizado", ());
    });
}

```
