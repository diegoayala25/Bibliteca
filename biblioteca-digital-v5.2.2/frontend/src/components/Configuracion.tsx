import React, { useEffect, useState } from "react";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  X,
  FolderOpen,
  Wand2,
  Loader2,
  Download,
  Upload,
  ToggleLeft,
  ToggleRight,
  FolderTree,
  Send,
  ExternalLink,
  Volume2,
  Trash2,
  RefreshCw,
} from "lucide-react";
import { api, ChatsTelegram, InfoApp, InfoTelegram } from "../lib/tauri";
import { Reorganizar } from "./Reorganizar";
import { IntegridadPanel } from "./IntegridadPanel";

interface ConfiguracionProps {
  onCerrar: () => void;
  onCambiosAplicados: () => void;
}

export const Configuracion: React.FC<ConfiguracionProps> = ({ onCerrar, onCambiosAplicados }) => {
  const [info, setInfo] = useState<InfoApp | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [mensaje, setMensaje] = useState<string | null>(null);
  const [accionEnCurso, setAccionEnCurso] = useState<"exportar" | "importar" | string | null>(null);
  const [reorganizarAbierto, setReorganizarAbierto] = useState(false);
  const [telegram, setTelegram] = useState<InfoTelegram | null>(null);
  const [tokenInput, setTokenInput] = useState("");
  const [telegramCargando, setTelegramCargando] = useState(false);
  const [chatsTg, setChatsTg] = useState<ChatsTelegram | null>(null);
  const [telegramError, setTelegramError] = useState<string | null>(null);
  const [modeloPiper, setModeloPiper] = useState<string | null>(null);
  const [piperCargando, setPiperCargando] = useState(false);
  const [configSync, setConfigSync] = useState<{ carpeta: string | null; dispositivo_id: string } | null>(null);
  const [syncCargando, setSyncCargando] = useState(false);
  const [ultimoResultadoSync, setUltimoResultadoSync] = useState<string | null>(null);
  const [syncError, setSyncError] = useState<string | null>(null);

  const cargarTelegram = () => {
    api
      .telegramEstado()
      .then(setTelegram)
      .catch(() => setTelegram({ conectado: false, bot_username: null }));
  };

  useEffect(() => {
    cargarTelegram();
    api.obtenerModeloPiper().then(setModeloPiper).catch(() => {});
    api.obtenerConfigSync().then(setConfigSync).catch(() => {});
  }, []);

  const handleConectarTelegram = async () => {
    if (!tokenInput.trim()) return;
    setTelegramCargando(true);
    setTelegramError(null);
    try {
      const estado = await api.telegramConectar(tokenInput.trim());
      setTelegram(estado);
      setTokenInput("");
    } catch (e) {
      setTelegramError(`${e}`);
    } finally {
      setTelegramCargando(false);
    }
  };

  useEffect(() => {
    if (telegram?.conectado) api.telegramChatsInfo().then(setChatsTg).catch(() => setChatsTg(null));
  }, [telegram?.conectado]);

  const handleDesconectarTelegram = async () => {
    setTelegramCargando(true);
    setTelegramError(null);
    try {
      await api.telegramDesconectar();
      setTelegram({ conectado: false, bot_username: null });
    } catch (e) {
      setTelegramError(`${e}`);
    } finally {
      setTelegramCargando(false);
    }
  };

  const handleElegirModeloPiper = async () => {
    const ruta = await open({
      title: "Elegir modelo de voz Piper (.onnx)",
      multiple: false,
      filters: [{ name: "Modelo Piper", extensions: ["onnx"] }],
    });
    if (!ruta || Array.isArray(ruta)) return;
    setPiperCargando(true);
    try {
      await api.establecerModeloPiper(ruta);
      setModeloPiper(ruta);
    } catch (e) {
      setError(`No se pudo guardar el modelo: ${e}`);
    } finally {
      setPiperCargando(false);
    }
  };

  const handleQuitarModeloPiper = async () => {
    setPiperCargando(true);
    try {
      await api.establecerModeloPiper(null);
      setModeloPiper(null);
    } catch (e) {
      setError(`No se pudo quitar el modelo: ${e}`);
    } finally {
      setPiperCargando(false);
    }
  };

  const handleDescargarVozAutomatica = async () => {
    setPiperCargando(true);
    setError(null);
    try {
      const ruta = await api.descargarVozPiper();
      setModeloPiper(ruta);
    } catch (e) {
      setError(`No se pudo descargar la voz: ${e}`);
    } finally {
      setPiperCargando(false);
    }
  };

  const handleElegirCarpetaSync = async () => {
    const ruta = await open({ directory: true, multiple: false, title: "Elegir carpeta de sincronización (ej. una carpeta de Syncthing)" });
    if (!ruta || Array.isArray(ruta)) return;
    setSyncCargando(true);
    setSyncError(null);
    try {
      await api.configurarCarpetaSync(ruta);
      const config = await api.obtenerConfigSync();
      setConfigSync(config);
    } catch (e) {
      setSyncError(`No se pudo guardar la carpeta: ${e}`);
    } finally {
      setSyncCargando(false);
    }
  };

  const handleSincronizarAhora = async () => {
    setSyncCargando(true);
    setSyncError(null);
    try {
      const r = await api.sincronizarProgreso();
      setUltimoResultadoSync(
        r.dispositivos_leidos === 0
          ? "No se encontró progreso de otros dispositivos todavía en esa carpeta."
          : `${r.aplicadas} de ${r.entradas_vistas} cambios aplicados, de ${r.dispositivos_leidos} dispositivo(s).`,
      );
    } catch (e) {
      setSyncError(`${e}`);
    } finally {
      setSyncCargando(false);
    }
  };

  const cargarInfo = () => {
    api
      .obtenerInfoApp()
      .then(setInfo)
      .catch((e) => setError(`No se pudo cargar la configuración: ${e}`));
  };

  useEffect(() => {
    cargarInfo();
  }, []);

  const revelarCarpeta = (ruta: string) => {
    api.revelarEnExplorador(ruta).catch(() => {});
  };

  const handleToggleSync = async (ruta: string, activoActual: boolean) => {
    setAccionEnCurso(ruta);
    setError(null);
    try {
      await api.actualizarSyncCarpeta(ruta, !activoActual);
      cargarInfo();
    } catch (e) {
      setError(`No se pudo actualizar la carpeta: ${e}`);
    } finally {
      setAccionEnCurso(null);
    }
  };

  const handleToggleReorganizar = async (ruta: string, activoActual: boolean) => {
    const clave = `reorg:${ruta}`;
    setAccionEnCurso(clave);
    setError(null);
    try {
      await api.actualizarReorganizarAutomatico(ruta, !activoActual);
      cargarInfo();
    } catch (e) {
      setError(`No se pudo actualizar la reorganización automática: ${e}`);
    } finally {
      setAccionEnCurso(null);
    }
  };

  const handleExportar = async () => {
    setError(null);
    setMensaje(null);
    const destino = await save({
      title: "Guardar respaldo de la biblioteca",
      defaultPath: "biblioteca-digital.zip",
      filters: [{ name: "Archivo ZIP", extensions: ["zip"] }],
    });
    if (!destino) return;
    setAccionEnCurso("exportar");
    try {
      // null = exportar toda la biblioteca (no una selección de archivos).
      await api.exportarBiblioteca(null, destino);
      setMensaje(`Respaldo guardado en: ${destino}`);
    } catch (e) {
      setError(`No se pudo exportar la biblioteca: ${e}`);
    } finally {
      setAccionEnCurso(null);
    }
  };

  const handleImportar = async () => {
    setError(null);
    setMensaje(null);
    const zipOrigen = await open({
      title: "Elegir respaldo (.zip) a importar",
      multiple: false,
      filters: [{ name: "Archivo ZIP", extensions: ["zip"] }],
    });
    if (!zipOrigen || Array.isArray(zipOrigen)) return;

    const carpetaDestino = await open({
      title: "Elegir carpeta donde extraer los archivos importados",
      directory: true,
      multiple: false,
    });
    if (!carpetaDestino || Array.isArray(carpetaDestino)) return;

    setAccionEnCurso("importar");
    try {
      const resultado = await api.importarBiblioteca(zipOrigen, carpetaDestino);
      setMensaje(
        `Importación completa: ${resultado.archivos_nuevos} archivo(s) nuevo(s), ${resultado.archivos_actualizados} actualizado(s).`
      );
      cargarInfo();
      onCambiosAplicados();
    } catch (e) {
      setError(`No se pudo importar el respaldo: ${e}`);
    } finally {
      setAccionEnCurso(null);
    }
  };

  return (
    <div className="lector-overlay" onClick={onCerrar}>
      <div className="config-modal" onClick={(e) => e.stopPropagation()}>
        <div className="lector-header">
          <strong>Configuración</strong>
          <button className="icon-btn" title="Cerrar" aria-label="Cerrar configuración" onClick={onCerrar}>
            <X size={18} />
          </button>
        </div>

        <div className="config-contenido">
          {error && <p className="panel-vacio inspector-error">{error}</p>}
          {mensaje && <p className="panel-vacio config-mensaje-ok">{mensaje}</p>}

          {!info && !error && (
            <div className="lector-estado">
              <Loader2 size={20} className="girando" />
            </div>
          )}

          {info && (
            <>
              <section className="panel-seccion">
                <h4 className="panel-subtitulo">General</h4>
                <dl className="inspector-datos">
                  <div>
                    <dt>Versión</dt>
                    <dd>{info.version}</dd>
                  </div>
                  <div>
                    <dt>Base de datos</dt>
                    <dd className="config-ruta" title={info.ruta_base_datos}>
                      {info.ruta_base_datos}
                    </dd>
                  </div>
                </dl>
              </section>

              <section className="panel-seccion">
                <h4 className="panel-subtitulo">Formatos indexados</h4>
                <p className="panel-vacio">{info.extensiones_soportadas.join(", ").toUpperCase()}</p>
              </section>

              <section className="panel-seccion">
                <h4 className="panel-subtitulo">Organización de archivos</h4>
                <p className="panel-vacio config-ayuda">
                  Mueve todos los archivos indexados a carpetas ordenadas por tipo/autor/obra, según una plantilla
                  que vos elegís. Con vista previa antes de tocar nada en el disco.
                </p>
                <button className="btn btn-secundario" onClick={() => setReorganizarAbierto(true)}>
                  <FolderTree size={15} />
                  Reorganizar por plantilla
                </button>
              </section>

              <section className="panel-seccion">
                <h4 className="panel-subtitulo">Respaldo de la biblioteca</h4>
                <p className="panel-vacio config-ayuda">
                  Exporta toda tu biblioteca (metadatos + archivos) a un único .zip para moverla a otro equipo o
                  guardarla como respaldo. Al importar, los archivos que ya tengas se actualizan en vez de
                  duplicarse.
                </p>
                <div className="config-acciones-respaldo">
                  <button className="btn btn-secundario" onClick={handleExportar} disabled={accionEnCurso !== null}>
                    {accionEnCurso === "exportar" ? <Loader2 size={15} className="girando" /> : <Download size={15} />}
                    Exportar biblioteca
                  </button>
                  <button className="btn btn-secundario" onClick={handleImportar} disabled={accionEnCurso !== null}>
                    {accionEnCurso === "importar" ? <Loader2 size={15} className="girando" /> : <Upload size={15} />}
                    Importar respaldo
                  </button>
                </div>
              </section>

              <section className="panel-seccion">
                <h4 className="panel-subtitulo">Carpetas vigiladas ({info.carpetas_vigiladas.length})</h4>
                {info.carpetas_vigiladas.length === 0 ? (
                  <p className="panel-vacio">
                    Todavía no añadiste ninguna carpeta completa (solo archivos sueltos, si los hay).
                  </p>
                ) : (
                  <>
                    <p className="panel-vacio config-ayuda">
                      La sincronización controla si esta carpeta participa de futuros reindexados/reorganizaciones
                      automáticas. Desactivarla no borra nada ni deja de mostrar lo ya indexado. La reorganización
                      automática (segundo interruptor) mueve los archivos nuevos que aparezcan ahí a la carpeta
                      Tipo/Autor/Obra correspondiente apenas se detectan — solo afecta a ESA carpeta, nunca al resto
                      de la biblioteca.
                    </p>
                    <ul className="lista-simple">
                      {info.carpetas_vigiladas.map((c) => (
                        <li key={c.ruta_absoluta} className="fila-archivo">
                          <button className="fila-vista" onClick={() => revelarCarpeta(c.ruta_absoluta)}>
                            <FolderOpen size={14} />
                            <span className="fila-archivo-nombre" title={c.ruta_absoluta}>
                              {c.ruta_absoluta}
                            </span>
                          </button>
                          <button
                            className="icon-btn"
                            title={c.reorganizar_automatico ? "Reorganización automática activada" : "Reorganización automática desactivada"}
                            aria-label="Alternar reorganización automática de esta carpeta"
                            onClick={() => handleToggleReorganizar(c.ruta_absoluta, c.reorganizar_automatico)}
                            disabled={accionEnCurso !== null}
                          >
                            {accionEnCurso === `reorg:${c.ruta_absoluta}` ? (
                              <Loader2 size={16} className="girando" />
                            ) : c.reorganizar_automatico ? (
                              <Wand2 size={18} className="config-toggle-on" />
                            ) : (
                              <Wand2 size={18} />
                            )}
                          </button>
                          <button
                            className="icon-btn"
                            title={c.sync_activo ? "Sincronización activada" : "Sincronización desactivada"}
                            aria-label="Alternar sincronización de esta carpeta"
                            onClick={() => handleToggleSync(c.ruta_absoluta, c.sync_activo)}
                            disabled={accionEnCurso !== null}
                          >
                            {accionEnCurso === c.ruta_absoluta ? (
                              <Loader2 size={16} className="girando" />
                            ) : c.sync_activo ? (
                              <ToggleRight size={18} className="config-toggle-on" />
                            ) : (
                              <ToggleLeft size={18} />
                            )}
                          </button>
                        </li>
                      ))}
                    </ul>
                  </>
                )}
              </section>

              <section className="panel-seccion">
                <h4 className="panel-subtitulo">Motor de voz (lectura en voz alta)</h4>
                <p className="panel-vacio config-ayuda">
                  Por defecto la app usa el mejor motor que encuentre instalado en tu sistema: Piper (si
                  configurás un modelo acá abajo) tiene prioridad en Windows, macOS y Linux. Sin Piper, en Linux
                  cae a pico2wave → speech-dispatcher → espeak; en macOS usa la voz de sistema (<code>say</code>);
                  en Windows, la voz de sistema (System.Speech). Si estás en Linux y la voz te suena muy robótica,{" "}
                  <code>sudo apt install libttspico-utils</code> instala pico2wave, que suena bastante mejor que
                  espeak sin necesitar ninguna configuración extra.
                </p>
                <p className="panel-vacio config-ayuda">
                  Para la mejor calidad posible (voz neuronal, no robótica): instalá el binario{" "}
                  <button
                    className="config-link"
                    onClick={() => api.abrirEnlaceExterno("https://github.com/OHF-Voice/piper1-gpl").catch(() => {})}
                  >
                    Piper <ExternalLink size={11} />
                  </button>{" "}
                  (<code>pip install piper-tts</code> es la forma más simple) y después descargá el modelo de voz
                  en español con un clic, sin tener que ir a buscar el archivo a mano:
                </p>
                {modeloPiper ? (
                  <div className="fila-archivo">
                    <span className="fila-vista fila-vista-activa">
                      <Volume2 size={14} />
                      <span className="fila-archivo-nombre" title={modeloPiper}>
                        {modeloPiper}
                      </span>
                    </span>
                    <button
                      className="icon-btn icon-btn-peligro"
                      title="Quitar modelo Piper"
                      aria-label="Quitar modelo Piper"
                      onClick={handleQuitarModeloPiper}
                      disabled={piperCargando}
                    >
                      {piperCargando ? <Loader2 size={14} className="girando" /> : <Trash2 size={14} />}
                    </button>
                  </div>
                ) : (
                  <div className="config-acciones-respaldo">
                    <button className="btn btn-secundario" onClick={handleDescargarVozAutomatica} disabled={piperCargando}>
                      {piperCargando ? <Loader2 size={15} className="girando" /> : <Download size={15} />}
                      Descargar voz en español (~60MB)
                    </button>
                    <button className="btn btn-secundario" onClick={handleElegirModeloPiper} disabled={piperCargando}>
                      <Volume2 size={15} />
                      Elegir un .onnx propio
                    </button>
                  </div>
                )}
              </section>

              <IntegridadPanel onCambio={onCambiosAplicados} />

              <section className="panel-seccion">
                <h4 className="panel-subtitulo">Telegram</h4>
                <p className="panel-vacio config-ayuda">
                  Conectá tu propio bot de Telegram para que los libros que te compartan caigan solos en la
                  biblioteca. No es tu cuenta personal la que se conecta — es un bot tuyo, así que solo recibe lo
                  que vos le reenvíes directamente o lo que se publique en un grupo/canal donde lo agregues.
                  Cuando el mensaje trae descripción (frecuente cuando comparten libros con datos del autor), se
                  guarda como sinopsis inicial de la obra para que la revises.
                </p>

                {telegram?.conectado ? (
                  <>
                    <p className="panel-vacio config-mensaje-ok">
                      Conectado como <strong>@{telegram.bot_username}</strong>. Reenviale un PDF/EPUB/CBZ/CBR/MOBI/
                      AZW3 por chat privado y aparece solo en tu biblioteca.
                    </p>
                    <div className="panel-vacio">
                      <strong>Chats autorizados</strong>
                      {chatsTg && chatsTg.autorizados.length === 0 && (
                        <p>Ninguno: por seguridad el bot ignora todo hasta que autorices tu chat.</p>
                      )}
                      {chatsTg?.autorizados.map((id) => (
                        <p key={id}>
                          {id}{" "}
                          <button className="btn btn-secundario" onClick={() => api.telegramRevocarChat(id).then(setChatsTg)}>
                            Revocar
                          </button>
                        </p>
                      ))}
                      {chatsTg?.ultimo_rechazado != null && !chatsTg.autorizados.includes(chatsTg.ultimo_rechazado) && (
                        <p>
                          Un chat ({chatsTg.ultimo_rechazado}) intentó enviar archivos. Si es el tuyo:{" "}
                          <button
                            className="btn btn-secundario"
                            onClick={() => api.telegramAutorizarChat(chatsTg.ultimo_rechazado as number).then(setChatsTg)}
                          >
                            Autorizar
                          </button>
                        </p>
                      )}
                    </div>
                    <button
                      className="btn btn-secundario"
                      onClick={handleDesconectarTelegram}
                      disabled={telegramCargando}
                    >
                      {telegramCargando ? <Loader2 size={15} className="girando" /> : <Send size={15} />}
                      Desconectar
                    </button>
                  </>
                ) : (
                  <>
                    <ol className="config-pasos-telegram">
                      <li>
                        Hablale a{" "}
                        <button
                          className="config-link"
                          onClick={() => api.abrirEnlaceExterno("https://t.me/BotFather").catch(() => {})}
                        >
                          @BotFather <ExternalLink size={11} />
                        </button>{" "}
                        y mandale <code>/newbot</code> para crear uno gratis (30 segundos, sin costo).
                      </li>
                      <li>Copiá el token que te da (algo como 123456789:AA...) y pegalo acá abajo.</li>
                    </ol>
                    <div className="config-form-telegram">
                      <input
                        type="password"
                        placeholder="Token del bot"
                        value={tokenInput}
                        onChange={(e) => setTokenInput(e.target.value)}
                        disabled={telegramCargando}
                      />
                      <button
                        className="btn btn-secundario"
                        onClick={handleConectarTelegram}
                        disabled={telegramCargando || !tokenInput.trim()}
                      >
                        {telegramCargando ? <Loader2 size={15} className="girando" /> : <Send size={15} />}
                        Conectar
                      </button>
                    </div>
                    {telegramError && <p className="panel-vacio inspector-error">{telegramError}</p>}
                  </>
                )}
              </section>

              <section className="panel-seccion">
                <h4 className="panel-subtitulo">Sincronizar progreso entre dispositivos</h4>
                <p className="panel-vacio config-ayuda">
                  Esto sincroniza SOLO el progreso de lectura (qué leíste, en qué página quedaste), no los
                  archivos en sí — para eso hace falta algo como Syncthing apuntando a la misma carpeta que
                  elijas acá abajo, en cada dispositivo. Cada dispositivo escribe un archivo chiquito propio
                  (identificado como <code>{configSync?.dispositivo_id ?? "…"}</code> en este) y lee los de los
                  demás; si dos dispositivos marcaron progreso distinto para el mismo archivo, gana el cambio más
                  reciente.
                </p>
                <div className="config-form-telegram">
                  <input type="text" readOnly value={configSync?.carpeta ?? "(sin configurar)"} />
                  <button className="btn btn-secundario" onClick={handleElegirCarpetaSync} disabled={syncCargando}>
                    {syncCargando ? <Loader2 size={15} className="girando" /> : <FolderOpen size={15} />}
                    Elegir carpeta
                  </button>
                </div>
                {configSync?.carpeta && (
                  <button
                    className="btn btn-secundario"
                    style={{ marginTop: 8 }}
                    onClick={handleSincronizarAhora}
                    disabled={syncCargando}
                  >
                    {syncCargando ? <Loader2 size={15} className="girando" /> : <RefreshCw size={15} />}
                    Sincronizar ahora
                  </button>
                )}
                {ultimoResultadoSync && <p className="panel-vacio config-mensaje-ok">{ultimoResultadoSync}</p>}
                {syncError && <p className="panel-vacio inspector-error">{syncError}</p>}
              </section>
            </>
          )}
        </div>
      </div>

      {reorganizarAbierto && (
        <Reorganizar
          onCerrar={() => setReorganizarAbierto(false)}
          onAplicado={() => {
            cargarInfo();
            onCambiosAplicados();
          }}
        />
      )}
    </div>
  );
};

export default Configuracion;
