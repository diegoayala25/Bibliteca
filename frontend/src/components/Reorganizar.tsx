import React, { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderOpen, Loader2, X, ArrowRight, AlertTriangle } from "lucide-react";
import { api, CambioPlanificado, ResultadoReorganizacion } from "../lib/tauri";

interface ReorganizarProps {
  onCerrar: () => void;
  onAplicado: () => void;
}

const PLANTILLAS_SUGERIDAS = [
  { etiqueta: "Tipo / Autor / Obra", valor: "{tipo}/{autor}/{obra}" },
  { etiqueta: "Autor / Obra", valor: "{autor}/{obra}" },
  { etiqueta: "Tipo / Obra", valor: "{tipo}/{obra}" },
];

const MAX_FILAS_MOSTRADAS = 200;

export const Reorganizar: React.FC<ReorganizarProps> = ({ onCerrar, onAplicado }) => {
  const [carpetaBase, setCarpetaBase] = useState<string | null>(null);
  const [plantilla, setPlantilla] = useState("{tipo}/{autor}/{obra}");
  const [cambios, setCambios] = useState<CambioPlanificado[] | null>(null);
  const [cargando, setCargando] = useState(false);
  const [aplicando, setAplicando] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [resultado, setResultado] = useState<ResultadoReorganizacion | null>(null);

  const elegirCarpeta = async () => {
    const carpeta = await open({ title: "Elegir carpeta destino", directory: true, multiple: false });
    if (carpeta && !Array.isArray(carpeta)) {
      setCarpetaBase(carpeta);
      setCambios(null);
      setResultado(null);
    }
  };

  const handlePrevisualizar = async () => {
    if (!carpetaBase || !plantilla.trim()) return;
    setError(null);
    setResultado(null);
    setCargando(true);
    try {
      const cambiosCalculados = await api.previsualizarReorganizacion(carpetaBase, plantilla.trim());
      setCambios(cambiosCalculados);
    } catch (e) {
      setError(`No se pudo calcular la vista previa: ${e}`);
    } finally {
      setCargando(false);
    }
  };

  const handleAplicar = async () => {
    if (!carpetaBase || !plantilla.trim()) return;
    setError(null);
    setAplicando(true);
    try {
      const res = await api.aplicarReorganizacion(carpetaBase, plantilla.trim());
      setResultado(res);
      setCambios(null);
      onAplicado();
    } catch (e) {
      setError(`No se pudo aplicar la reorganización: ${e}`);
    } finally {
      setAplicando(false);
    }
  };

  const aMover = cambios?.filter((c) => !c.omitido) ?? [];
  const omitidos = cambios?.filter((c) => c.omitido) ?? [];

  return (
    <div className="lector-overlay" onClick={onCerrar}>
      <div className="config-modal reorganizar-modal" onClick={(e) => e.stopPropagation()}>
        <div className="lector-header">
          <strong>Reorganizar biblioteca por plantilla</strong>
          <button className="icon-btn" title="Cerrar" aria-label="Cerrar" onClick={onCerrar}>
            <X size={18} />
          </button>
        </div>

        <div className="config-contenido">
          <p className="panel-vacio config-ayuda">
            Mueve todos los archivos indexados a carpetas organizadas según la plantilla, usando los metadatos de
            cada obra (tipo, autor, título). El nombre de cada archivo no cambia, solo la carpeta que lo contiene.
            Nada se mueve hasta que apretás "Aplicar cambios".
          </p>

          <div className="campo-form">
            <span>Carpeta destino</span>
            <button className="btn btn-secundario" onClick={elegirCarpeta} disabled={cargando || aplicando}>
              <FolderOpen size={15} />
              {carpetaBase ?? "Elegir carpeta..."}
            </button>
          </div>

          <div className="campo-form">
            <span>Plantilla</span>
            <input
              type="text"
              value={plantilla}
              onChange={(e) => {
                setPlantilla(e.target.value);
                setCambios(null);
                setResultado(null);
              }}
              placeholder="{tipo}/{autor}/{obra}"
            />
          </div>

          <div className="reorganizar-sugerencias">
            {PLANTILLAS_SUGERIDAS.map((s) => (
              <button
                key={s.valor}
                className={`chip-sugerencia${plantilla === s.valor ? " activo" : ""}`}
                onClick={() => {
                  setPlantilla(s.valor);
                  setCambios(null);
                  setResultado(null);
                }}
              >
                {s.etiqueta}
              </button>
            ))}
          </div>

          <p className="panel-vacio config-ayuda">
            Variables disponibles: <code>{"{tipo}"}</code>, <code>{"{autor}"}</code>, <code>{"{obra}"}</code>.
          </p>

          {error && <p className="panel-vacio inspector-error">{error}</p>}

          {resultado && (
            <div className="panel-seccion confirmacion-eliminar" style={{ borderColor: "var(--exito)" }}>
              <p>
                {resultado.cancelado ? "Reorganización cancelada:" : "Listo:"} {resultado.movidos} archivo(s) movido(s),{" "}
                {resultado.omitidos} sin cambios.
                {resultado.errores.length > 0 && ` ${resultado.errores.length} con error.`}
              </p>
              {resultado.errores.length > 0 && (
                <ul className="lista-simple">
                  {resultado.errores.slice(0, 20).map((e, i) => (
                    <li key={i} className="reorganizar-error-item">
                      {e}
                    </li>
                  ))}
                </ul>
              )}
            </div>
          )}

          {!resultado && (
            <div className="config-acciones-respaldo">
              <button
                className="btn btn-secundario"
                onClick={handlePrevisualizar}
                disabled={!carpetaBase || !plantilla.trim() || cargando || aplicando}
              >
                {cargando ? <Loader2 size={15} className="girando" /> : null}
                Vista previa
              </button>
              {cambios && aMover.length > 0 && (
                <button className="btn btn-primario" onClick={handleAplicar} disabled={aplicando}>
                  {aplicando ? <Loader2 size={15} className="girando" /> : null}
                  Aplicar cambios ({aMover.length})
                </button>
              )}
            </div>
          )}

          {cambios && !resultado && (
            <div className="panel-seccion">
              <h4 className="panel-subtitulo">
                Vista previa: {aMover.length} se moverían, {omitidos.length} sin cambios
              </h4>

              {aMover.length === 0 && (
                <p className="panel-vacio">
                  Nada para mover con esta plantilla — o ya está todo organizado así, o los destinos calculados ya
                  existen.
                </p>
              )}

              <ul className="lista-simple reorganizar-lista">
                {aMover.slice(0, MAX_FILAS_MOSTRADAS).map((c) => (
                  <li key={c.archivo_id} className="reorganizar-fila">
                    <span className="reorganizar-ruta" title={c.ruta_actual}>
                      {c.ruta_actual}
                    </span>
                    <ArrowRight size={13} className="reorganizar-flecha" />
                    <span className="reorganizar-ruta reorganizar-ruta-nueva" title={c.ruta_nueva}>
                      {c.ruta_nueva}
                    </span>
                  </li>
                ))}
              </ul>
              {aMover.length > MAX_FILAS_MOSTRADAS && (
                <p className="panel-vacio">...y {aMover.length - MAX_FILAS_MOSTRADAS} más.</p>
              )}

              {omitidos.length > 0 && (
                <details className="reorganizar-omitidos">
                  <summary>
                    <AlertTriangle size={13} /> Ver {omitidos.length} omitido(s)
                  </summary>
                  <ul className="lista-simple reorganizar-lista">
                    {omitidos.slice(0, MAX_FILAS_MOSTRADAS).map((c) => (
                      <li key={c.archivo_id} className="reorganizar-fila">
                        <span className="reorganizar-ruta" title={c.ruta_actual}>
                          {c.ruta_actual}
                        </span>
                        <span className="reorganizar-motivo">{c.motivo_omitido}</span>
                      </li>
                    ))}
                  </ul>
                </details>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};

export default Reorganizar;
