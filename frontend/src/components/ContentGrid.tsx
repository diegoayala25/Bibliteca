import React from "react";
import { BookImage } from "lucide-react";
import { ArchivoNodo, ObraNodo, archivoParaAbrir, resolverPortada } from "../lib/tauri";

interface ContentGridProps {
  obras: ObraNodo[];
  obraSeleccionadaId: number | null;
  onSeleccionarObra: (obra: ObraNodo) => void;
  onLeer: (archivo: ArchivoNodo, obra: ObraNodo) => void;
}

const ETIQUETA_ESTADO: Record<string, string> = {
  ONGOING: "En emisión",
  HIATUS: "En pausa",
  COMPLETED: "Finalizado",
  CANCELLED: "Cancelado",
  UNKNOWN: "Sin datos",
};

const ETIQUETA_TIPO: Record<string, string> = {
  MANGA: "Manga",
  LIGHT_NOVEL: "Light Novel",
  WEB_NOVEL: "Web Novel",
  ACADEMIC_PDF: "PDF académico",
  BOOK: "Libro",
  OTHER: "Otro",
};

// Un color de acento por tipo (idea tomada del mockup, donde cada
// categoría de archivo tenía su propio color de badge), adaptado a los
// tipos reales de obra de esta biblioteca en vez de los tipos de archivo
// genéricos del mockup original.
const ACENTO_TIPO: Record<string, string> = {
  MANGA: "#a855f7",
  LIGHT_NOVEL: "#60a5fa",
  WEB_NOVEL: "#38bdf8",
  ACADEMIC_PDF: "#ef4444",
  BOOK: "#34d399",
  OTHER: "#94a3b8",
};

function progresoObra(obra: ObraNodo): number {
  if (obra.archivos.length === 0) return 0;
  const terminados = obra.archivos.filter((a) => a.estado_lectura === "TERMINADO").length;
  return Math.round((terminados / obra.archivos.length) * 100);
}

export const ContentGrid: React.FC<ContentGridProps> = ({ obras, obraSeleccionadaId, onSeleccionarObra, onLeer }) => {
  if (obras.length === 0) {
    return (
      <div className="panel-vacio panel-vacio-central">
        <BookImage size={32} strokeWidth={1.5} />
        <p>No hay obras que mostrar todavía. Añade archivos o carpetas para empezar.</p>
      </div>
    );
  }

  const handleDobleClick = (obra: ObraNodo) => {
    const archivo = archivoParaAbrir(obra);
    if (archivo) onLeer(archivo, obra);
  };

  return (
    <div className="grid-portadas">
      {obras.map((obra) => {
        const progreso = progresoObra(obra);
        return (
          <div
            key={obra.obra_id}
            className={"tarjeta-obra" + (obra.obra_id === obraSeleccionadaId ? " tarjeta-obra-activa" : "")}
            style={{ borderTopColor: ACENTO_TIPO[obra.tipo] ?? ACENTO_TIPO.OTHER, borderTopWidth: 2 }}
            onClick={() => onSeleccionarObra(obra)}
            onDoubleClick={() => handleDobleClick(obra)}
            title="Doble clic para leer"
            role="button"
            tabIndex={0}
            aria-label={`${obra.titulo}, ${ETIQUETA_TIPO[obra.tipo] ?? obra.tipo}, ${progreso}% completado`}
            aria-pressed={obra.obra_id === obraSeleccionadaId}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                handleDobleClick(obra);
              }
              if (e.key === " ") {
                e.preventDefault();
                onSeleccionarObra(obra);
              }
            }}
          >
            <div className="portada">
              {obra.portada_path ? (
                <img src={resolverPortada(obra.portada_path)} alt="" />
              ) : (
                <BookImage size={28} strokeWidth={1.5} />
              )}
              <span className="badge-estado">{ETIQUETA_ESTADO[obra.estado_publicacion] ?? obra.estado_publicacion}</span>
            </div>
            <div className="tarjeta-info">
              <p className="tarjeta-titulo" title={obra.titulo}>
                {obra.titulo}
              </p>
              <small className="tarjeta-tipo">{ETIQUETA_TIPO[obra.tipo] ?? obra.tipo}</small>
              <div className="barra-progreso" title={`${progreso}% completado`}>
                <div className="barra-progreso-relleno" style={{ width: `${progreso}%` }} />
              </div>
            </div>
          </div>
        );
      })}
    </div>
  );
};

export default ContentGrid;
