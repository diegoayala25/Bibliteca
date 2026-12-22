También que cuente con lectura de PDF, epubs, con voz y que pueda funcionar con o sin internet. He visto algunos donde se extraen el texto o en el mismo archivo lo leen, Pero ambos presentan problemas. Y también, al leerse, también se leen los signos. Si hay "*", dicen asterisco, comilla, comilla.

Es un problema muy común en los lectores con **Texto a Voz (TTS)**. Sucede porque la mayoría de aplicaciones envían el texto "crudo" (*raw*) al motor de síntesis de voz sin procesarlo previamente.

Cuando el motor de voz recibe un carácter como `*` o `""`, no sabe si es puntuación o un símbolo informativo, por lo que su comportamiento por defecto es **pronunciar el nombre del carácter** (*"asterisco"*, *"comilla, comilla"*). Además, la extracción simple de texto en PDFs suele arrastrar encabezados, números de página y saltos de línea a mitad de oración.

Para resolver esto y lograr un sistema **offline-first** de alta calidad, se debe implementar una **Arquitectura de Procesamiento de Voz en 3 Capas** en el backend de Rust:

---

### Arquitectura del Sistema TTS Inteligente

```text
 [ Archivo EPUB / PDF ]
           │
           ▼
  1. PARSER DE ESTRUCTURA  ──► Elimina encabezados, pies de página y marcas HTML
           │
           ▼
  2. SANITIZADOR Y FILTRO  ──► Elimina '*', '_', '""', notas [1] y normaliza pausas
           │
           ▼
  3. MOTOR TTS OFFLINE     ──► Piper TTS (Neural) / SAPI5 / AVFoundation

```

---

### 1. Motor TTS Offline (Funciona sin Internet)

Para que funcione **100% sin conexión** y con voces naturales en español (no la voz robótica de los años 90), la mejor opción técnica es **Piper TTS**:

* **Piper TTS (Recomendado):** Es un motor neural ultrarrápido y ligero basado en ONNX que corre localmente en Rust/C++. Posee modelos de voz en español muy naturales (ej. `es_ES-davefx-medium` o `es_MX-ald-medium`) de solo 30–50 MB.
* **Fallback Nativo del Sistema Operativo (`tts-rs`):** Si no hay un modelo cargado, Rust puede usar las APIs nativas del SO sin instalar nada adicional:
* *Windows:* SAPI5 / Windows.Media.SpeechSynthesis
* *macOS:* AVFoundation
* *Linux:* Speech Dispatcher



---

### 2. El Filtro Anti-Símbolos y Normalizador (En Rust)

Antes de enviar cualquier fragmento de texto al motor de voz, el backend de Rust lo pasa por una función de **Sanitización y Normalización Fonética**.

#### Reglas del Sanitizador:

1. **Símbolos de formato (Markdown/Anotaciones):** Los asteriscos de negritas (`**texto**`), cursivas (`*texto*`), o separadores de sección (`* * *`) se eliminan por completo.
2. **Comillas repetidas y signos ortográficos:** Las comillas dobles o secuencias como `""` o `''` se convierten en una breve pausa de silencio (coma) o se eliminan.
3. **Referencias y notas al pie:** Texto como `[1]`, `[nota 2]` o URLs se ignoran para no interrumpir la lectura.
4. **Normalización de puntuación:** Los signos de puntuación se reemplazan por comas o puntos espacio (`. `) para obligar al motor TTS a hacer **una pausa de respiración** en lugar de leer el signo.

#### Código en Rust: Implementación del Sanitizador

```rust
use regex::Regex;

pub struct SanitizadorTTS {
    regex_asteriscos: Regex,
    regex_comillas_repetidas: Regex,
    regex_corchetes_notas: Regex,
    regex_separadores_decorativos: Regex,
    regex_saltos_linea_huerfanos: Regex,
}

impl SanitizadorTTS {
    pub fn new() -> Self {
        Self {
            // Elimina asteriscos solitarios o de formato markdown: *palabra*, **palabra**
            regex_asteriscos: Regex::new(r"\*+").unwrap(),
            // Convierte comillas dobles o repetidas en espacios limpios
            regex_comillas_repetidas: Regex::new(r#"["'«»“”„]+"#).unwrap(),
            // Elimina notas al pie tipo [1], [12], [cita requerida]
            regex_corchetes_notas: Regex::new(r"\[\d+\]|\[nota\s*\d+\]").unwrap(),
            // Elimina líneas separadoras como * * *, ---, ===
            regex_separadores_decorativos: Regex::new(r"(\*\s*){3,}|(-\s*){3,}|(=\s*){3,}").unwrap(),
            // Une palabras cortadas por saltos de línea a mitad de párrafo (común en PDFs)
            regex_saltos_linea_huerfanos: Regex::new(r"(\w+)-\s*\n\s*(\w+)").unwrap(),
        }
    }

    pub fn limpiar_texto(&self, texto_raw: &str) -> String {
        // 1. Reconstruir palabras cortadas por guion en PDFs ("com- \n pletamente" -> "completamente")
        let mut texto = self.regex_saltos_linea_huerfanos.replace_all(texto_raw, "$1$2").to_string();

        // 2. Eliminar separadores decorativos (* * *)
        texto = self.regex_separadores_decorativos.replace_all(&texto, " ").to_string();

        // 3. Eliminar asteriscos (para evitar que diga "asterisco")
        texto = self.regex_asteriscos.replace_all(&texto, "").to_string();

        // 4. Eliminar comillas (las reemplaza por silencio/espacio)
        texto = self.regex_comillas_repetidas.replace_all(&texto, " ").to_string();

        // 5. Eliminar llamadas a notas al pie
        texto = self.regex_corchetes_notas.replace_all(&texto, "").to_string();

        // 6. Normalizar múltiples espacios a uno solo
        let regex_espacios = Regex::new(r"\s+").unwrap();
        texto = regex_espacios.replace_all(&texto, " ").to_string();

        texto.trim().to_string()
    }
}

```

---

### 3. Solución a los Problemas de Extracción (PDF vs EPUB)

Para evitar la "basura" de texto que mencionas al extraer de los archivos:

#### Para EPUB (Estructura HTML):

* **Problema:** Al extraer texto plano del HTML se mezclan etiquetas, código CSS o fragmentos ocultos.
* **Solución:** Extraer el texto recorriendo el árbol DOM (usando `scraper` o `html5ever` en Rust) extrayendo **únicamente los bloques de párrafo `<p>` y encabezados `<h1..h6>**`. Se descartan etiquetas `<script>`, `<style>`, `<aside>` y notas al pie `<footnote>`.

#### Para PDF (Maquetación Fija):

* **Problema:** Un PDF no tiene párrafos; tiene letras posicionadas en coordenadas $(X, Y)$. Al extraer texto simple, se mezclan los números de página, encabezados repetidos y columnas.
* **Solución en Rust (usando `pdfium` o `lopdf`):**
1. **Filtrar por Zona (Bounding Box):** Ignorar el $10\%$ superior de la página (encabezados) y el $10\%$ inferior (pies de página y números de página).
2. **Agrupación de Párrafos:** Detectar bloques de texto según la cercanía vertical de las líneas en lugar de leer stream ciego.



---

### 4. Experiencia de Usuario en el Frontend (Sincronización Lectura/Voz)

Para que la lectura sea fluida en la interfaz:

1. **División por Oraciones (Sentence Tokenization):** El backend de Rust divide el párrafo limpio en oraciones usando signos de puntuación (`.`, `?`, `!`).
2. **Resaltado en Tiempo Real (Karaoke Effect):** Mientras Rust envía el audio de una oración al reproductor de la UI, emite un evento con el índice de la oración actual. La UI ilumina esa línea en la pantalla.
3. **Controles de Lectura:**
* Selector de velocidad ($0.75x \dots 2.0x$).
* Tono y selección de voces (masculina / femenina / modelo neural local).
* Modo fuera de línea automático (si no hay red, conmuta transparentemente al motor Piper local).
