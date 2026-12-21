import React, { useEffect, useRef, useState } from "react";
import { ChevronRight, ChevronDown, User, BookOpen } from "lucide-react";
import { AutorNodo, ObraNodo } from "../lib/tauri";

interface TreeViewProps {
  arbol: AutorNodo[];
  obraSeleccionadaId: number | null;
  onSeleccionarObra: (obra: ObraNodo) => void;
}

/**
 * Antes esto era <details>/<summary>: el navegador dibuja un triángulo
 * nativo que muchos motores/temas ocultan por completo, así que en la
 * práctica no había ningún signo de expandir/colapsar. Aquí el estado
 * y el icono los controlamos nosotros.
 */
export const TreeView: React.FC<TreeViewProps> = ({ arbol, obraSeleccionadaId, onSeleccionarObra }) => {
  const [expandidos, setExpandidos] = useState<Set<number>>(() => new Set(arbol.map((a) => a.autor_id)));
  // Autores ya vistos alguna vez, para poder distinguir "autor nuevo que
  // acaba de aparecer" (se expande solo) de "autor existente que el
  // usuario colapsó a mano" (se respeta su elección).
  const conocidosRef = useRef<Set<number>>(new Set(arbol.map((a) => a.autor_id)));

  useEffect(() => {
    const nuevos = arbol.map((a) => a.autor_id).filter((id) => !conocidosRef.current.has(id));
    if (nuevos.length === 0) return;
    nuevos.forEach((id) => conocidosRef.current.add(id));
    setExpandidos((prev) => {
      const siguiente = new Set(prev);
      nuevos.forEach((id) => siguiente.add(id));
      return siguiente;
    });
  }, [arbol]);

  const alternar = (autorId: number) => {
    setExpandidos((prev) => {
      const siguiente = new Set(prev);
      if (siguiente.has(autorId)) {
        siguiente.delete(autorId);
      } else {
        siguiente.add(autorId);
      }
      return siguiente;
    });
  };

  if (arbol.length === 0) {
    return (
      <p className="panel-vacio">
        Todavía no hay nada indexado. Usa <strong>“+ Añadir archivos/carpetas”</strong> para empezar tu biblioteca.
      </p>
    );
  }

  return (
    <ul className="tree-root">
      {arbol.map((autor) => {
        const abierto = expandidos.has(autor.autor_id);
        return (
          <li key={autor.autor_id} className="tree-autor">
            <button className="tree-fila tree-fila-autor" onClick={() => alternar(autor.autor_id)}>
              {abierto ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
              <User size={13} />
              <span className="tree-nombre">{autor.autor_nombre}</span>
              <span className="tree-contador">{autor.obras.length}</span>
            </button>

            {abierto && (
              <ul className="tree-obras">
                {autor.obras.map((obra) => (
                  <li key={obra.obra_id}>
                    <button
                      className={
                        "tree-fila tree-fila-obra" +
                        (obra.obra_id === obraSeleccionadaId ? " tree-fila-activa" : "")
                      }
                      onClick={() => onSeleccionarObra(obra)}
                    >
                      <BookOpen size={13} />
                      <span className="tree-nombre">{obra.titulo}</span>
                      <span className="tree-contador">{obra.archivos.length}</span>
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </li>
        );
      })}
    </ul>
  );
};

export default TreeView;
