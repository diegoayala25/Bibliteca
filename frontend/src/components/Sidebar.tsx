import React from "react";
import { BookOpen, Sparkles, CheckCircle2, Tag, Settings, PanelLeftClose, X, Layers } from "lucide-react";
import { AutorNodo, Etiqueta, ObraNodo } from "../lib/tauri";
import { TreeView } from "./TreeView";

export type VistaRapida = "TODOS" | "LEYENDO" | "NO_LEIDO" | "TERMINADO";

const ETIQUETA_ESTADO_PUB: Record<string, string> = {
  ONGOING: "🟡 En emisión",
  HIATUS: "⏸ En pausa",
  COMPLETED: "✅ Finalizado",
  CANCELLED: "⛔ Cancelado",
  UNKNOWN: "Sin datos",
};

interface SidebarProps {
  arbol: AutorNodo[];
  vistaActiva: VistaRapida;
  onCambiarVista: (v: VistaRapida) => void;
  obraSeleccionadaId: number | null;
  onSeleccionarObra: (obra: ObraNodo) => void;
  onColapsar: () => void;
  onAbrirConfiguracion: () => void;
  etiquetas: Etiqueta[];
  etiquetasFiltro: number[];
  onToggleEtiqueta: (id: number) => void;
  tiposFiltro: string[];
  onToggleTipo: (tipo: string) => void;
  estadosPubFiltro: string[];
  onToggleEstadoPub: (estado: string) => void;
  onLimpiarFiltros: () => void;
}

function contarPorEstado(arbol: AutorNodo[], estado: string): number {
  return arbol.reduce(
    (acc, autor) =>
      acc + autor.obras.reduce((a, obra) => a + obra.archivos.filter((f) => f.estado_lectura === estado).length, 0),
    0
  );
}

function tiposDerivados(arbol: AutorNodo[]): { nombre: string; total: number }[] {
  const conteo = new Map<string, number>();
  for (const autor of arbol) {
    for (const obra of autor.obras) {
      conteo.set(obra.tipo, (conteo.get(obra.tipo) ?? 0) + 1);
    }
  }
  return Array.from(conteo.entries()).map(([nombre, total]) => ({ nombre, total }));
}

function estadosPubDerivados(arbol: AutorNodo[]): { nombre: string; total: number }[] {
  const conteo = new Map<string, number>();
  for (const autor of arbol) {
    for (const obra of autor.obras) {
      conteo.set(obra.estado_publicacion, (conteo.get(obra.estado_publicacion) ?? 0) + 1);
    }
  }
  return Array.from(conteo.entries()).map(([nombre, total]) => ({ nombre, total }));
}

export const Sidebar: React.FC<SidebarProps> = ({
  arbol,
  vistaActiva,
  onCambiarVista,
  obraSeleccionadaId,
  onSeleccionarObra,
  onColapsar,
  onAbrirConfiguracion,
  etiquetas,
  etiquetasFiltro,
  onToggleEtiqueta,
  tiposFiltro,
  onToggleTipo,
  estadosPubFiltro,
  onToggleEstadoPub,
  onLimpiarFiltros,
}) => {
  const leyendo = contarPorEstado(arbol, "LEYENDO");
  const noLeidos = contarPorEstado(arbol, "NO_LEIDO");
  const terminados = contarPorEstado(arbol, "TERMINADO");
  const tipos = tiposDerivados(arbol);
  const estadosPub = estadosPubDerivados(arbol);
  const hayFiltrosActivos = tiposFiltro.length > 0 || estadosPubFiltro.length > 0 || etiquetasFiltro.length > 0;

  return (
    <aside className="panel panel-izquierdo">
      <div className="panel-header">
        <h2 className="panel-titulo">Biblioteca</h2>
        <button className="icon-btn" title="Ocultar panel" aria-label="Ocultar panel de navegación" onClick={onColapsar}>
          <PanelLeftClose size={16} />
        </button>
      </div>

      <div className="panel-scroll">
        <section className="panel-seccion">
          <h4 className="panel-subtitulo">Vistas rápidas</h4>
          <ul className="lista-simple">
            <li>
              <button
                className={"fila-vista" + (vistaActiva === "LEYENDO" ? " fila-vista-activa" : "")}
                onClick={() => onCambiarVista(vistaActiva === "LEYENDO" ? "TODOS" : "LEYENDO")}
              >
                <BookOpen size={14} />
                <span>Leyendo</span>
                <span className="tree-contador">{leyendo}</span>
              </button>
            </li>
            <li>
              <button
                className={"fila-vista" + (vistaActiva === "NO_LEIDO" ? " fila-vista-activa" : "")}
                onClick={() => onCambiarVista(vistaActiva === "NO_LEIDO" ? "TODOS" : "NO_LEIDO")}
              >
                <Sparkles size={14} />
                <span>No leídos</span>
                <span className="tree-contador">{noLeidos}</span>
              </button>
            </li>
            <li>
              <button
                className={"fila-vista" + (vistaActiva === "TERMINADO" ? " fila-vista-activa" : "")}
                onClick={() => onCambiarVista(vistaActiva === "TERMINADO" ? "TODOS" : "TERMINADO")}
              >
                <CheckCircle2 size={14} />
                <span>Terminados</span>
                <span className="tree-contador">{terminados}</span>
              </button>
            </li>
          </ul>
        </section>

        <section className="panel-seccion">
          <h4 className="panel-subtitulo">Jerarquía</h4>
          <TreeView arbol={arbol} obraSeleccionadaId={obraSeleccionadaId} onSeleccionarObra={onSeleccionarObra} />
        </section>

        {hayFiltrosActivos && (
          <button className="btn btn-secundario btn-limpiar-filtros" onClick={onLimpiarFiltros}>
            <X size={13} />
            Limpiar filtros ({tiposFiltro.length + estadosPubFiltro.length + etiquetasFiltro.length})
          </button>
        )}

        {tipos.length > 0 && (
          <section className="panel-seccion">
            <h4 className="panel-subtitulo">Tipo</h4>
            <ul className="lista-simple">
              {tipos.map((t) => (
                <li key={t.nombre}>
                  <button
                    className={"fila-vista" + (tiposFiltro.includes(t.nombre) ? " fila-vista-activa" : "")}
                    onClick={() => onToggleTipo(t.nombre)}
                    title={tiposFiltro.includes(t.nombre) ? "Quitar filtro" : `Filtrar por "${t.nombre}"`}
                  >
                    <Layers size={13} />
                    <span>{t.nombre}</span>
                    <span className="tree-contador">{t.total}</span>
                  </button>
                </li>
              ))}
            </ul>
          </section>
        )}

        {estadosPub.length > 0 && (
          <section className="panel-seccion">
            <h4 className="panel-subtitulo">Estado de publicación</h4>
            <ul className="lista-simple">
              {estadosPub.map((e) => (
                <li key={e.nombre}>
                  <button
                    className={"fila-vista" + (estadosPubFiltro.includes(e.nombre) ? " fila-vista-activa" : "")}
                    onClick={() => onToggleEstadoPub(e.nombre)}
                    title={estadosPubFiltro.includes(e.nombre) ? "Quitar filtro" : "Filtrar por este estado"}
                  >
                    <span>{ETIQUETA_ESTADO_PUB[e.nombre] ?? e.nombre}</span>
                    <span className="tree-contador">{e.total}</span>
                  </button>
                </li>
              ))}
            </ul>
          </section>
        )}

        {etiquetas.length > 0 && (
          <section className="panel-seccion">
            <h4 className="panel-subtitulo">Etiquetas</h4>
            <ul className="lista-simple">
              {etiquetas.map((et) => (
                <li key={et.id}>
                  <button
                    className={"fila-vista" + (etiquetasFiltro.includes(et.id) ? " fila-vista-activa" : "")}
                    onClick={() => onToggleEtiqueta(et.id)}
                    title={etiquetasFiltro.includes(et.id) ? "Quitar filtro" : `Filtrar por "${et.nombre}"`}
                  >
                    <Tag size={13} />
                    <span>{et.nombre}</span>
                    <span className="tree-contador">{et.total_obras}</span>
                  </button>
                </li>
              ))}
            </ul>
          </section>
        )}
      </div>

      <button className="fila-vista panel-footer-btn" onClick={onAbrirConfiguracion}>
        <Settings size={14} />
        <span>Configuración</span>
      </button>
    </aside>
  );
};

export default Sidebar;
