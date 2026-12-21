import React, { useEffect, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderPlus, FilePlus, Plus } from "lucide-react";
import { api, ResultadoEscaneo } from "../lib/tauri";

interface AddMenuProps {
  onImportado: () => void; // refresca el árbol tras un escaneo exitoso
}

const EXTENSIONES = ["pdf", "epub", "cbz", "cbr", "mobi", "azw3", "docx", "txt", "xlsx", "xls"];

function resumen(r: ResultadoEscaneo): string {
  const partes = [`${r.archivos_nuevos} archivo(s) nuevos`];
  if (r.obras_creadas) partes.push(`${r.obras_creadas} obra(s) creadas`);
  if (r.autores_creados) partes.push(`${r.autores_creados} autor(es) nuevos`);
  if (r.archivos_omitidos) partes.push(`${r.archivos_omitidos} ya existían`);
  return partes.join(" · ");
}

/**
 * Antes este botón era un <button> sin onClick: no hacía absolutamente
 * nada. Ahora abre el selector nativo (carpeta o archivos sueltos) y
 * llama al comando Rust correspondiente para indexarlos de verdad.
 */
export const AddMenu: React.FC<AddMenuProps> = ({ onImportado }) => {
  const [abierto, setAbierto] = useState(false);
  const [cargando, setCargando] = useState(false);
  const [mensaje, setMensaje] = useState<string | null>(null);
  const contenedorRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const cerrarSiFuera = (e: MouseEvent) => {
      if (contenedorRef.current && !contenedorRef.current.contains(e.target as Node)) {
        setAbierto(false);
      }
    };
    document.addEventListener("mousedown", cerrarSiFuera);
    return () => document.removeEventListener("mousedown", cerrarSiFuera);
  }, []);

  useEffect(() => {
    if (!mensaje) return;
    const t = setTimeout(() => setMensaje(null), 5000);
    return () => clearTimeout(t);
  }, [mensaje]);

  const anadirCarpeta = async () => {
    setAbierto(false);
    const seleccion = await open({ directory: true, multiple: false, title: "Elegir carpeta a indexar" });
    if (!seleccion || typeof seleccion !== "string") return;
    setCargando(true);
    setMensaje(null);
    try {
      const resultado = await api.anadirCarpeta(seleccion);
      setMensaje(resumen(resultado));
      onImportado();
    } catch (err) {
      setMensaje(`Error al escanear la carpeta: ${err}`);
    } finally {
      setCargando(false);
    }
  };

  const anadirArchivos = async () => {
    setAbierto(false);
    const seleccion = await open({
      directory: false,
      multiple: true,
      title: "Elegir archivos a añadir",
      filters: [
        { name: "Libros y documentos", extensions: EXTENSIONES },
        { name: "Todos los archivos", extensions: ["*"] },
      ],
    });
    if (!seleccion) return;
    const rutas = Array.isArray(seleccion) ? seleccion : [seleccion];
    if (rutas.length === 0) return;
    setCargando(true);
    setMensaje(null);
    try {
      const resultado = await api.anadirArchivos(rutas);
      setMensaje(resumen(resultado));
      onImportado();
    } catch (err) {
      setMensaje(`Error al añadir archivos: ${err}`);
    } finally {
      setCargando(false);
    }
  };

  return (
    <div className="add-menu" ref={contenedorRef}>
      <button
        className="btn btn-primario"
        onClick={() => setAbierto((v) => !v)}
        disabled={cargando}
        aria-expanded={abierto}
      >
        <Plus size={15} />
        {cargando ? "Indexando…" : "Añadir archivos/carpetas"}
      </button>

      {abierto && (
        <div className="add-menu-desplegable" role="menu">
          <button role="menuitem" onClick={anadirCarpeta}>
            <FolderPlus size={15} />
            Añadir carpeta completa
          </button>
          <button role="menuitem" onClick={anadirArchivos}>
            <FilePlus size={15} />
            Añadir archivos sueltos
          </button>
        </div>
      )}

      {mensaje && <div className="add-menu-toast">{mensaje}</div>}
    </div>
  );
};

export default AddMenu;
