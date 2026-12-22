use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Handle del proceso de voz actualmente en curso (si hay uno). Vive en
/// `AppState` para que `detener_tts_nativo` pueda matarlo desde una
/// invocación distinta mientras `hablar_tts_nativo` todavía lo está
/// esperando.
pub struct EstadoTts {
    proceso_actual: Mutex<Option<Child>>,
}

impl EstadoTts {
    pub fn new() -> Self {
        Self {
            proceso_actual: Mutex::new(None),
        }
    }
}

impl Default for EstadoTts {
    fn default() -> Self {
        Self::new()
    }
}

// Ninguna oración individual debería tardar más que esto en hablarse; si
// pasa, es que el proceso del motor de voz quedó colgado (p. ej. el
// backend de audio no responde) y hay que cortarlo por las suyas — antes
// no había ningún límite, así que una locución trabada dejaba el botón de
// "Detener" sin efecto (bloqueado esperando el mismo lock) y el lector
// completamente inutilizable hasta reiniciar la app.
const TIMEOUT_LOCUCION: Duration = Duration::from_secs(45);
const TIMEOUT_GENERAR_AUDIO: Duration = Duration::from_secs(20);

/// Verifica (sin hablar nada) si hay algún motor de voz utilizable en
/// este sistema. En Linux esto es opcional (ninguno viene garantizado
/// preinstalado); en macOS y Windows los motores son parte del sistema
/// operativo, así que siempre están disponibles.
pub fn nativo_disponible() -> bool {
    #[cfg(target_os = "linux")]
    {
        ["spd-say", "espeak-ng", "espeak", "pico2wave", "piper"]
            .iter()
            .any(|b| existe_binario(b))
    }
    #[cfg(target_os = "macos")]
    {
        true // `say` viene incluido de fábrica en macOS.
    }
    #[cfg(target_os = "windows")]
    {
        true // PowerShell + System.Speech vienen incluidos de fábrica en Windows.
    }
}

// Antes esto solo existía en Linux, porque el chequeo de Piper (la única
// voz neuronal soportada) vivía exclusivamente dentro del bloque
// `#[cfg(target_os = "linux")]` de `planificar`. Ahora Piper se ofrece en
// cualquier sistema operativo (ver `planificar`), así que esta función
// también tiene que estarlo.
fn existe_binario(bin: &str) -> bool {
    Command::new(bin)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
}

fn ruta_wav_temporal() -> PathBuf {
    // Un solo archivo por proceso de la app: nunca hay más de una
    // locución sonando a la vez (cada `hablar()` empieza matando la
    // anterior), así que no hace falta un nombre único por llamada.
    std::env::temp_dir().join(format!("biblioteca_digital_tts_{}.wav", std::process::id()))
}

/// Plan de ejecución para pronunciar un texto. Los motores "directos"
/// (spd-say/espeak/say/PowerShell) hablan solos por los parlantes. Los
/// motores "por archivo" (pico2wave, Piper) generan un .wav primero y
/// necesitan un reproductor de audio aparte para que se escuche algo.
enum Plan {
    Directo {
        comando: Command,
        texto_stdin: Option<String>,
    },
    PorArchivo {
        generar: Command,
        texto_stdin: Option<String>,
        wav: PathBuf,
    },
}

/// Arma el plan de ejecución para pronunciar `texto` a la `velocidad`
/// pedida (1.0 = normal, igual que el `rate` de la Web Speech API) en el
/// `idioma` indicado (`"es"` o `"en"`). Prioriza calidad de voz de mayor
/// a menor: Piper (neuronal, si el usuario configuró un modelo) >
/// pico2wave (mejor que espeak, formantes más suaves) > spd-say > espeak.
/// espeak/espeak-ng suenan notoriamente robóticos por diseño — es la
/// síntesis por formantes más básica que existe — así que se dejan como
/// último recurso, no como opción por defecto.
fn planificar(
    texto: &str,
    velocidad: f32,
    idioma: &str,
    modelo_piper: Option<&str>,
) -> Result<Plan, String> {
    // Piper (síntesis neuronal, la opción "más natural" que ofrece la
    // app) tiene prioridad sobre CUALQUIER motor del sistema operativo,
    // en cualquier plataforma. Antes este chequeo vivía solo dentro del
    // bloque de Linux, así que un usuario de macOS o Windows que
    // descargaba una voz de Piper (con "Descargar voz neuronal") la
    // tenía guardada en la base de datos pero la app seguía usando
    // `say`/System.Speech igual, sin que hubiera forma de notarlo desde
    // la UI. `piper` es un binario multiplataforma (Linux/macOS/
    // Windows), así que no hay motivo técnico para restringir esto a
    // Linux — solo hacía falta que `existe_binario` dejara de estar
    // marcada como exclusiva de Linux (ver arriba).
    if let Some(modelo) = modelo_piper.filter(|m| !m.trim().is_empty()) {
        if existe_binario("piper") && std::path::Path::new(modelo).is_file() {
            let mut c = Command::new("piper");
            c.args(["--model", modelo, "--output_file"]);
            c.arg(ruta_wav_temporal());
            // Piper no toma el texto como argumento: lo espera por stdin.
            return Ok(Plan::PorArchivo {
                generar: c,
                texto_stdin: Some(texto.to_string()),
                wav: ruta_wav_temporal(),
            });
        }
    }

    #[cfg(target_os = "linux")]
    {
        if existe_binario("pico2wave") {
            let locale = if idioma == "en" { "en-US" } else { "es-ES" };
            let mut c = Command::new("pico2wave");
            c.args(["-l", locale, "-w"]);
            c.arg(ruta_wav_temporal());
            c.arg(texto);
            // pico2wave no tiene control de velocidad propio; se ajusta al
            // reproducir el .wav resultante (ver `comando_reproductor`).
            return Ok(Plan::PorArchivo {
                generar: c,
                texto_stdin: None,
                wav: ruta_wav_temporal(),
            });
        }

        if existe_binario("spd-say") {
            let mut c = Command::new("spd-say");
            // spd-say usa un rango de -100 a 100 para la velocidad relativa.
            let r = (((velocidad - 1.0) * 100.0).clamp(-100.0, 100.0)) as i32;
            let idioma_spd = if idioma == "en" { "en" } else { "es" };
            c.args(["--wait", "-r", &r.to_string(), "-l", idioma_spd, texto]);
            return Ok(Plan::Directo {
                comando: c,
                texto_stdin: None,
            });
        }

        for bin in ["espeak-ng", "espeak"] {
            if existe_binario(bin) {
                let mut c = Command::new(bin);
                // ~175 palabras/min es la velocidad "normal" por defecto de espeak.
                let wpm = ((175.0 * velocidad).round().clamp(80.0, 400.0)) as i32;
                let voz = if idioma == "en" { "en" } else { "es" };
                c.args(["-v", voz, "-s", &wpm.to_string(), texto]);
                return Ok(Plan::Directo {
                    comando: c,
                    texto_stdin: None,
                });
            }
        }

        Err(
            "No se encontró un motor de voz instalado. Para una voz notablemente menos robótica \
             (pico2wave): Debian/Ubuntu \"sudo apt install libttspico-utils\", Fedora \"sudo dnf install \
             svox-pico\" (puede requerir el repo RPM Fusion), Arch \"yay -S svox-pico-tts\" (AUR). \
             Como mínimo funcional (espeak-ng): Debian/Ubuntu \"sudo apt install espeak-ng\", Fedora \"sudo \
             dnf install espeak-ng\", Arch \"sudo pacman -S espeak-ng\", openSUSE \"sudo zypper install \
             espeak-ng\"."
                .into(),
        )
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (idioma, modelo_piper);
        let mut c = Command::new("say");
        // ~200 palabras/min es la velocidad "normal" por defecto de `say`.
        let rate = ((200.0 * velocidad).round().clamp(90.0, 400.0)) as i32;
        c.args(["-r", &rate.to_string(), texto]);
        Ok(Plan::Directo {
            comando: c,
            texto_stdin: None,
        })
    }
    #[cfg(target_os = "windows")]
    {
        let _ = (idioma, modelo_piper);
        // System.Speech usa un rango de -10 a 10 para el Rate.
        let rate = (((velocidad - 1.0) * 10.0).clamp(-10.0, 10.0)) as i32;
        // El texto NUNCA se interpola dentro del script: viaja por stdin y
        // el script lo lee de ahí. Así el script en sí queda 100% estático
        // (sin datos del usuario en su sintaxis), eliminando de raíz
        // cualquier posibilidad de "romper" el comando con texto malicioso
        // — no depende de que un escapado manual de comillas esté perfecto
        // en todos los casos borde. Además va codificado en Base64
        // UTF-16LE (-EncodedCommand), que blinda contra cualquier quirk de
        // parseo de línea de comandos de Windows aparte.
        let script = format!(
            "$OutputEncoding = [Console]::InputEncoding = [Text.Encoding]::UTF8; \
             $texto = [Console]::In.ReadToEnd(); \
             Add-Type -AssemblyName System.Speech; \
             $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
             $s.Rate = {rate}; \
             $s.Speak($texto)"
        );
        let script_utf16le: Vec<u8> = script
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        let script_b64 =
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, script_utf16le);

        let mut c = Command::new("powershell");
        c.args([
            "-NoProfile",
            "-NonInteractive",
            "-EncodedCommand",
            &script_b64,
        ]);
        Ok(Plan::Directo {
            comando: c,
            texto_stdin: Some(texto.to_string()),
        })
    }
}

#[cfg(target_os = "linux")]
fn comando_reproductor(wav: &std::path::Path, velocidad: f32) -> Result<Command, String> {
    // paplay (PulseAudio/PipeWire) es lo más común hoy; aplay (ALSA puro)
    // como alternativa en sistemas más minimalistas.
    if existe_binario("paplay") {
        let mut c = Command::new("paplay");
        c.arg(wav);
        return Ok(c);
    }
    if existe_binario("aplay") {
        let mut c = Command::new("aplay");
        c.args(["-q"]).arg(wav);
        return Ok(c);
    }
    if existe_binario("ffplay") {
        // El único de los tres que soporta cambiar la velocidad de
        // reproducción directamente (filtro atempo), útil porque
        // pico2wave/Piper no tienen su propio control de velocidad.
        let mut c = Command::new("ffplay");
        c.args(["-nodisp", "-autoexit", "-loglevel", "quiet", "-af"]);
        c.arg(format!("atempo={}", velocidad.clamp(0.5, 2.0)));
        c.arg(wav);
        return Ok(c);
    }
    Err("Se generó el audio pero no se encontró un reproductor (paplay/aplay/ffplay) para escucharlo.".into())
}

// Antes esta función (y por lo tanto la reproducción del .wav generado
// por Piper/pico2wave) solo existía para Linux: en cualquier otro
// sistema operativo, el `Plan::PorArchivo` de Piper terminaba
// silenciosamente sin sonar nada (ver el `#[cfg(not(target_os =
// "linux"))] let resultado = Ok(())` que había en `hablar`). Como ahora
// Piper se ofrece en macOS y Windows también, hace falta poder
// reproducir el .wav ahí.
#[cfg(target_os = "macos")]
fn comando_reproductor(wav: &std::path::Path, velocidad: f32) -> Result<Command, String> {
    // `afplay` viene instalado de fábrica en macOS y, a diferencia de
    // `say`, sí acepta `-r` para ajustar la velocidad de reproducción —
    // así Piper puede respetar el control de velocidad del lector igual
    // que en Linux.
    let mut c = Command::new("afplay");
    c.args(["-r", &velocidad.clamp(0.5, 2.0).to_string()]);
    c.arg(wav);
    Ok(c)
}

#[cfg(target_os = "windows")]
fn comando_reproductor(wav: &std::path::Path, velocidad: f32) -> Result<Command, String> {
    // Windows no trae de fábrica un reproductor de línea de comandos con
    // control de velocidad (a diferencia de afplay/ffplay). Se reproduce
    // a velocidad normal vía PowerShell + System.Media.SoundPlayer, que
    // sí viene incluido siempre — no hace falta instalar nada aparte.
    // La ruta del .wav es generada por la propia app (carpeta temporal +
    // PID), nunca texto del usuario, así que interpolarla en el script
    // tras escapar comillas simples es seguro.
    let _ = velocidad; // SoundPlayer no soporta cambiar la velocidad de reproducción
    let ruta_escapada = wav.to_string_lossy().replace('\'', "''");
    let script = format!("(New-Object Media.SoundPlayer '{ruta_escapada}').PlaySync()");
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    Ok(c)
}

/// Ejecuta un comando (opcionalmente escribiéndole `texto_stdin`),
/// registra el proceso para que `detener()` pueda matarlo, y bloquea
/// sondeando `try_wait()` hasta que termine solo, lo maten, o se pase
/// `limite` de tiempo (salvavidas ante un proceso colgado).
fn ejecutar_y_esperar(
    estado: &EstadoTts,
    mut cmd: Command,
    texto_stdin: Option<String>,
    limite: Duration,
) -> Result<(), String> {
    if texto_stdin.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut hijo = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("No se pudo iniciar el proceso de voz: {e}"))?;

    if let Some(texto) = texto_stdin {
        if let Some(mut stdin) = hijo.stdin.take() {
            // Si falla la escritura (p. ej. el proceso ya murió) no es
            // fatal: el `try_wait` de abajo lo va a detectar igual.
            let _ = stdin.write_all(texto.as_bytes());
            // `stdin` se dropea acá, cerrando el pipe — así el proceso
            // (Piper) sabe que ya no va a llegar más texto y arranca.
        }
    }

    *estado.proceso_actual.lock().unwrap() = Some(hijo);

    let inicio = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(80));
        {
            let mut guard = estado.proceso_actual.lock().unwrap();
            match guard.as_mut() {
                None => return Ok(()), // lo mató `detener` en otro hilo: no es un error
                Some(hijo) => match hijo.try_wait() {
                    Ok(Some(_)) => {
                        *guard = None;
                        return Ok(());
                    }
                    Ok(None) => {} // sigue en curso, sigue esperando
                    Err(_) => {
                        *guard = None;
                        return Ok(());
                    }
                },
            }
        }
        if inicio.elapsed() > limite {
            detener(estado);
            return Err(
                "El motor de voz no respondió a tiempo y se cortó por seguridad (¿el audio del sistema está \
                 ocupado o sin salida configurada?)."
                    .into(),
            );
        }
    }
}

/// Pronuncia `texto` y bloquea hasta que termine de hablar (o hasta que
/// `detener` lo mate, o hasta que se cumpla el timeout de seguridad).
pub fn hablar(
    estado: &EstadoTts,
    texto: &str,
    velocidad: f32,
    idioma: &str,
    modelo_piper: Option<&str>,
) -> Result<(), String> {
    detener(estado);

    match planificar(texto, velocidad, idioma, modelo_piper)? {
        Plan::Directo {
            comando,
            texto_stdin,
        } => ejecutar_y_esperar(estado, comando, texto_stdin, TIMEOUT_LOCUCION),
        Plan::PorArchivo {
            generar,
            texto_stdin,
            wav,
        } => {
            ejecutar_y_esperar(estado, generar, texto_stdin, TIMEOUT_GENERAR_AUDIO)?;

            // `comando_reproductor` ahora existe en las tres plataformas
            // (antes este bloque asumía que `PorArchivo` solo podía darse
            // en Linux, lo cual dejó de ser cierto al habilitar Piper en
            // macOS/Windows).
            let resultado = match comando_reproductor(&wav, velocidad) {
                Ok(reproductor) => ejecutar_y_esperar(estado, reproductor, None, TIMEOUT_LOCUCION),
                Err(e) => Err(e),
            };

            let _ = std::fs::remove_file(&wav); // limpia el temporal siempre, haya ido bien o mal
            resultado
        }
    }
}

/// Corta la locución en curso, si hay alguna.
pub fn detener(estado: &EstadoTts) {
    if let Some(mut hijo) = estado.proceso_actual.lock().unwrap().take() {
        let _ = hijo.kill();
        let _ = hijo.wait();
    }
}
