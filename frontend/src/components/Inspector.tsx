import React, { useState } from "react";
import {
  PanelRightClose,
  BookImage,
  Globe,
  FolderOpen,
  BookOpenCheck,
  Loader2,
  Trash2,
  BookOpen,
  Pencil,
  Tag,
  Plus,
} from "lucide-react";
import { api, archivoParaAbrir, ArchivoNodo, MetadatosManual, MetadatosObra, ObraNodo, resolverPortada } from "../lib/tauri";

interface InspectorProps {
  obra: ObraNodo | null;
  onColapsar: () => void;
  onMetadatosAplicados: () => void;
  onLeer: (archivo: ArchivoNodo, obra: ObraNodo) => void;
  autoresExistentes: string[];
}

const ETIQUETA_ESTADO: Record<string, string> = {
  ONGOING: "🟡 En emisión",
  HIATUS: "⏸ En pausa",
  COMPLETED: "✅ Finalizado",
  CANCELLED: "⛔ Cancelado",
  UNKNOWN: "Sin datos",
};

const ETIQUETA_LECTURA: Record<string, string> = {
  NO_LEIDO: "No leído",
  LEYENDO: "Leyendo",
  TERMINADO: "Terminado",
};

function nombreArchivo(a: ArchivoNodo): string {
  return a.titulo_capitulo || a.ruta_local.split(/[\\/]/).pop() || "Sin título";
}

export const Inspector: React.FC<InspectorProps> = ({
  obra,
  onColapsar,
  onMetadatosAplicados,
  onLeer,
  autoresExistentes,
}) => {
  const [accionEnCurso, setAccionEnCurso] = useState<"explorador" | "internet" | "aplicar" | "eliminar" | "etiqueta" | null>(
    null
  );
  const [error, setError] = useState<string | null>(null);
  const [resultados, setResultados] = useState<MetadatosObra[] | null>(null);
  const [confirmandoEliminar, setConfirmandoEliminar] = useState<
    { tipo: "obra" } | { tipo: "archivo"; archivo: ArchivoNodo } | null
  >(null);
  const [editando, setEditando] = useState(false);
  const [nuevaEtiqueta, setNuevaEtiqueta] = useState("");
  const [formEdicion, setFormEdicion] = useState<{
    titulo: string;
    titulo_original: string;
    autor_nombre: string;
    sinopsis: string;
    estado: string;
    fecha_inicio: string;
  } | null>(null);

  // El estado de acciones/resultados es por-obra: si el usuario cambia de
  // obra seleccionada, se limpia para no arrastrar resultados viejos.
  const obraIdRef = React.useRef<number | null>(null);
  if (obra && obraIdRef.current !== obra.obra_id) {
    obraIdRef.current = obra.obra_id;
    if (resultados !== null) setResultados(null);
    if (error !== null) setError(null);
    if (confirmandoEliminar !== null) setConfirmandoEliminar(null);
    if (editando) setEditando(false);
    if (formEdicion !== null) setFormEdicion(null);
    if (nuevaEtiqueta !== "") setNuevaEtiqueta("");
  }

  const handleLeerAhora = () => {
    if (!obra) return;
    const archivo = archivoParaAbrir(obra);
    if (!archivo) {
      setError("Esta obra no tiene archivos indexados todavía.");
      return;
    }
    setError(null);
    onLeer(archivo, obra);
  };

  const handleVerExplorador = async () => {
    if (!obra) return;
    const archivo = archivoParaAbrir(obra);
    if (!archivo) {
      setError("Esta obra no tiene archivos indexados todavía.");
      return;
    }
    setError(null);
    setAccionEnCurso("explorador");
    try {
      await api.revelarEnExplorador(archivo.ruta_local);
    } catch (e) {
      setError(`No se pudo abrir el explorador de archivos: ${e}`);
    } finally {
      setAccionEnCurso(null);
    }
  };

  const handleActualizarInternet = async () => {
    if (!obra) return;
    setError(null);
    setResultados(null);
    setAccionEnCurso("internet");
    try {
      const busqueda = await api.buscarMetadatosExternos(obra.titulo);
      const { resultados: encontrados, errores, total_proveedores } = busqueda;
      if (encontrados.length === 0) {
        if (errores.length >= total_proveedores) {
          // Todos fallaron: es un problema de conexión, no "sin resultados".
          setError(
            `No se pudo contactar con ningún proveedor (${errores.join("; ")}). Revisa tu conexión a internet.`
          );
        } else {
          setError(
            `Sin resultados para "${obra.titulo}" en ${total_proveedores - errores.length} proveedores consultados` +
              (errores.length ? ` (fallaron: ${errores.join("; ")})` : "") +
              `. Si el título del archivo es distinto al real, prueba renombrando la obra o completa los datos manualmente.`
          );
        }
      } else {
        setResultados(encontrados);
        if (errores.length) setError(`Algunos proveedores fallaron: ${errores.join("; ")}`);
      }
    } catch (e) {
      setError(`No se pudo conectar a internet (o el servicio no respondió): ${e}`);
    } finally {
      setAccionEnCurso(null);
    }
  };

  const iniciarEdicionManual = () => {
    if (!obra) return;
    setError(null);
    setResultados(null);
    setFormEdicion({
      titulo: obra.titulo,
      titulo_original: obra.titulo_original ?? "",
      autor_nombre: obra.autor_nombre ?? "",
      sinopsis: obra.sinopsis ?? "",
      estado: obra.estado_publicacion,
      fecha_inicio: obra.fecha_inicio ?? "",
    });
    setEditando(true);
  };

  const handleGuardarEdicionManual = async () => {
    if (!obra || !formEdicion) return;
    if (!formEdicion.titulo.trim()) {
      setError("El título no puede quedar vacío.");
      return;
    }
    setError(null);
    setAccionEnCurso("aplicar");
    const datos: MetadatosManual = {
      titulo: formEdicion.titulo.trim(),
      titulo_original: formEdicion.titulo_original.trim() || null,
      autor_nombre: formEdicion.autor_nombre.trim() || null,
      sinopsis: formEdicion.sinopsis.trim() || null,
      estado: formEdicion.estado,
      fecha_inicio: formEdicion.fecha_inicio.trim() || null,
    };
    try {
      await api.actualizarMetadatosManual(obra.obra_id, datos);
      setEditando(false);
      setFormEdicion(null);
      onMetadatosAplicados();
    } catch (e) {
      setError(`No se pudo guardar: ${e}`);
    } finally {
      setAccionEnCurso(null);
    }
  };

  const handleAplicarMetadato = async (m: MetadatosObra) => {
    if (!obra) return;
    setError(null);
    setAccionEnCurso("aplicar");
    try {
      await api.aplicarMetadatosObra(obra.obra_id, m);
      setResultados(null);
      onMetadatosAplicados();
    } catch (e) {
      setError(`No se pudo aplicar el metadato: ${e}`);
    } finally {
      setAccionEnCurso(null);
    }
  };

  const handleConfirmarEliminar = async (borrarDelDisco: boolean) => {
    if (!obra || !confirmandoEliminar) return;
    setError(null);
    setAccionEnCurso("eliminar");
    try {
      if (confirmandoEliminar.tipo === "obra") {
        await api.eliminarObra(obra.obra_id, borrarDelDisco);
      } else {
        await api.eliminarArchivo(confirmandoEliminar.archivo.archivo_id, borrarDelDisco);
      }
      setConfirmandoEliminar(null);
      onMetadatosAplicados(); // reutiliza el mismo refresh de árbol que "aplicar metadatos"
    } catch (e) {
      setError(`No se pudo eliminar: ${e}`);
    } finally {
      setAccionEnCurso(null);
    }
  };

  const handleAgregarEtiqueta = async () => {
    if (!obra) return;
    const nombre = nuevaEtiqueta.trim();
    if (!nombre) return;
    if (obra.etiquetas.some((e) => e.nombre.toLowerCase() === nombre.toLowerCase())) {
      setNuevaEtiqueta("");
      return;
    }
    setError(null);
    setAccionEnCurso("etiqueta");
    try {
      await api.asignarEtiqueta(obra.obra_id, nombre);
      setNuevaEtiqueta("");
      onMetadatosAplicados();
    } catch (e) {
      setError(`No se pudo agregar la etiqueta: ${e}`);
    } finally {
      setAccionEnCurso(null);
    }
  };

  const handleQuitarEtiqueta = async (etiquetaId: number) => {
    if (!obra) return;
    setError(null);
    setAccionEnCurso("etiqueta");
    try {
      await api.quitarEtiqueta(obra.obra_id, etiquetaId);
      onMetadatosAplicados();
    } catch (e) {
      setError(`No se pudo quitar la etiqueta: ${e}`);
    } finally {
      setAccionEnCurso(null);
    }
  };

  return (
    <aside className="panel panel-derecho">
      <div className="panel-header">
        <h2 className="panel-titulo">Inspector</h2>
        <button className="icon-btn" title="Ocultar panel" aria-label="Ocultar inspector" onClick={onColapsar}>
          <PanelRightClose size={16} />
        </button>
      </div>

      <div className="panel-scroll">
        {!obra ? (
          <p className="panel-vacio">Selecciona una obra para ver sus metadatos.</p>
        ) : (
          <>
            <div className="inspector-portada">
              {obra.portada_path ? <img src={resolverPortada(obra.portada_path)} alt="" /> : <BookImage size={40} strokeWidth={1.2} />}
            </div>

            <h3 className="inspector-titulo">{obra.titulo}</h3>
            <dl className="inspector-datos">
              <div>
                <dt>Tipo</dt>
                <dd>{obra.tipo}</dd>
              </div>
              <div>
                <dt>Estado</dt>
                <dd>{ETIQUETA_ESTADO[obra.estado_publicacion] ?? obra.estado_publicacion}</dd>
              </div>
              <div>
                <dt>Capítulos/volúmenes</dt>
                <dd>{obra.archivos.length}</dd>
              </div>
            </dl>

            <div className="etiquetas-obra">
              {obra.etiquetas.map((et) => (
                <span key={et.id} className="pill-etiqueta">
                  <Tag size={11} />
                  {et.nombre}
                  <button
                    onClick={() => handleQuitarEtiqueta(et.id)}
                    disabled={accionEnCurso !== null}
                    aria-label={`Quitar etiqueta ${et.nombre}`}
                    title="Quitar"
                  >
                    ×
                  </button>
                </span>
              ))}
              <span className="pill-etiqueta-nueva">
                <input
                  type="text"
                  value={nuevaEtiqueta}
                  onChange={(e) => setNuevaEtiqueta(e.target.value)}
                  onKeyDown={(e) => e.key === "Enter" && handleAgregarEtiqueta()}
                  placeholder="Agregar etiqueta..."
                  disabled={accionEnCurso !== null}
                />
                <button
                  onClick={handleAgregarEtiqueta}
                  disabled={accionEnCurso !== null || !nuevaEtiqueta.trim()}
                  aria-label="Agregar etiqueta"
                  title="Agregar"
                >
                  <Plus size={13} />
                </button>
              </span>
            </div>

            <div className="inspector-acciones">
              <button className="btn btn-secundario" onClick={handleLeerAhora} disabled={accionEnCurso !== null}>
                <BookOpenCheck size={15} />
                Leer ahora
              </button>
              <button className="btn btn-secundario" onClick={handleActualizarInternet} disabled={accionEnCurso !== null}>
                {accionEnCurso === "internet" ? <Loader2 size={15} className="girando" /> : <Globe size={15} />}
                Actualizar de Internet
              </button>
              <button className="btn btn-secundario" onClick={iniciarEdicionManual} disabled={accionEnCurso !== null}>
                <Pencil size={15} />
                Editar manualmente
              </button>
              <button className="btn btn-secundario" onClick={handleVerExplorador} disabled={accionEnCurso !== null}>
                {accionEnCurso === "explorador" ? <Loader2 size={15} className="girando" /> : <FolderOpen size={15} />}
                Ver en el explorador
              </button>
              <button
                className="btn btn-peligro"
                onClick={() => setConfirmandoEliminar({ tipo: "obra" })}
                disabled={accionEnCurso !== null}
              >
                <Trash2 size={15} />
                Eliminar obra
              </button>
            </div>

            {error && <p className="panel-vacio inspector-error">{error}</p>}

            {/* Lista de archivos: cuando una obra agrupa varios capítulos/
                volúmenes sueltos (p. ej. una carpeta con PDFs sin
                subcarpetas por libro), esta es la única forma de ver y
                abrir cada uno por separado en vez de que "Leer ahora"
                elija siempre uno solo por heurística. */}
            {obra.archivos.length > 0 && (
              <div className="panel-seccion">
                <h4 className="panel-subtitulo">Archivos ({obra.archivos.length})</h4>
                <ul className="lista-simple">
                  {obra.archivos.map((a) => (
                    <li key={a.archivo_id} className="fila-archivo">
                      <button
                        className="fila-vista"
                        onClick={() => onLeer(a, obra)}
                        disabled={accionEnCurso !== null}
                        title="Abrir este archivo"
                      >
                        <BookOpen size={14} />
                        <span className="fila-archivo-nombre">{nombreArchivo(a)}</span>
                        <span className="fila-archivo-estado">{ETIQUETA_LECTURA[a.estado_lectura]}</span>
                      </button>
                      <button
                        className="icon-btn icon-btn-peligro"
                        title="Eliminar este archivo"
                        aria-label="Eliminar este archivo"
                        onClick={() => setConfirmandoEliminar({ tipo: "archivo", archivo: a })}
                        disabled={accionEnCurso !== null}
                      >
                        <Trash2 size={14} />
                      </button>
                    </li>
                  ))}
                </ul>
              </div>
            )}

            {confirmandoEliminar && (
              <div className="panel-seccion confirmacion-eliminar">
                <p>
                  {confirmandoEliminar.tipo === "obra"
                    ? `¿Eliminar "${obra.titulo}" y sus ${obra.archivos.length} archivo(s) de la biblioteca?`
                    : `¿Eliminar "${nombreArchivo(confirmandoEliminar.archivo)}" de la biblioteca?`}
                </p>
                <div className="confirmacion-eliminar-botones">
                  <button
                    className="btn btn-secundario"
                    onClick={() => handleConfirmarEliminar(false)}
                    disabled={accionEnCurso !== null}
                  >
                    Quitar solo de la biblioteca
                  </button>
                  <button
                    className="btn btn-peligro"
                    onClick={() => handleConfirmarEliminar(true)}
                    disabled={accionEnCurso !== null}
                  >
                    {accionEnCurso === "eliminar" ? <Loader2 size={15} className="girando" /> : <Trash2 size={15} />}
                    Borrar también del disco
                  </button>
                  <button
                    className="btn btn-texto"
                    onClick={() => setConfirmandoEliminar(null)}
                    disabled={accionEnCurso !== null}
                  >
                    Cancelar
                  </button>
                </div>
              </div>
            )}

            {editando && formEdicion && (
              <div className="panel-seccion formulario-edicion">
                <h4 className="panel-subtitulo">Editar manualmente</h4>

                <label className="campo-form">
                  <span>Título</span>
                  <input
                    type="text"
                    value={formEdicion.titulo}
                    onChange={(e) => setFormEdicion({ ...formEdicion, titulo: e.target.value })}
                  />
                </label>

                <label className="campo-form">
                  <span>Título original</span>
                  <input
                    type="text"
                    value={formEdicion.titulo_original}
                    onChange={(e) => setFormEdicion({ ...formEdicion, titulo_original: e.target.value })}
                  />
                </label>

                <label className="campo-form">
                  <span>Autor</span>
                  <input
                    type="text"
                    value={formEdicion.autor_nombre}
                    onChange={(e) => setFormEdicion({ ...formEdicion, autor_nombre: e.target.value })}
                    placeholder="Autor Desconocido"
                    list="autores-existentes"
                  />
                  <datalist id="autores-existentes">
                    {autoresExistentes.map((nombre) => (
                      <option key={nombre} value={nombre} />
                    ))}
                  </datalist>
                </label>

                <label className="campo-form">
                  <span>Estado</span>
                  <select
                    value={formEdicion.estado}
                    onChange={(e) => setFormEdicion({ ...formEdicion, estado: e.target.value })}
                  >
                    {Object.entries(ETIQUETA_ESTADO).map(([valor, etiqueta]) => (
                      <option key={valor} value={valor}>
                        {etiqueta}
                      </option>
                    ))}
                  </select>
                </label>

                <label className="campo-form">
                  <span>Fecha de inicio (AAAA-MM-DD)</span>
                  <input
                    type="text"
                    value={formEdicion.fecha_inicio}
                    onChange={(e) => setFormEdicion({ ...formEdicion, fecha_inicio: e.target.value })}
                    placeholder="2024-01-15"
                  />
                </label>

                <label className="campo-form">
                  <span>Sinopsis</span>
                  <textarea
                    rows={4}
                    value={formEdicion.sinopsis}
                    onChange={(e) => setFormEdicion({ ...formEdicion, sinopsis: e.target.value })}
                  />
                </label>

                <div className="confirmacion-eliminar-botones">
                  <button
                    className="btn btn-primario"
                    onClick={handleGuardarEdicionManual}
                    disabled={accionEnCurso !== null}
                  >
                    {accionEnCurso === "aplicar" ? <Loader2 size={15} className="girando" /> : null}
                    Guardar cambios
                  </button>
                  <button
                    className="btn btn-texto"
                    onClick={() => {
                      setEditando(false);
                      setFormEdicion(null);
                    }}
                    disabled={accionEnCurso !== null}
                  >
                    Cancelar
                  </button>
                </div>
              </div>
            )}

            {resultados && (
              <div className="panel-seccion">
                <h4 className="panel-subtitulo">Resultados encontrados</h4>
                <ul className="lista-simple">
                  {resultados.map((m) => (
                    <li key={`${m.proveedor}-${m.id_externo}`}>
                      <button
                        className="fila-vista"
                        onClick={() => handleAplicarMetadato(m)}
                        disabled={accionEnCurso !== null}
                      >
                        <span>
                          {m.titulo} · {ETIQUETA_ESTADO[m.estado] ?? m.estado} ({m.proveedor})
                        </span>
                      </button>
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </>
        )}
      </div>
    </aside>
  );
};

export default Inspector;
