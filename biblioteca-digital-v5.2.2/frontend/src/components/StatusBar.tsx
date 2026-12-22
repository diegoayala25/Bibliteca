import React from "react";
import { AutorNodo } from "../lib/tauri";

interface StatusBarProps {
  arbol: AutorNodo[];
}

export const StatusBar: React.FC<StatusBarProps> = ({ arbol }) => {
  const totalArchivos = arbol.reduce(
    (acc, autor) => acc + autor.obras.reduce((a, obra) => a + obra.archivos.length, 0),
    0
  );
  const totalObras = arbol.reduce((acc, autor) => acc + autor.obras.length, 0);

  return (
    <footer className="status-bar">
      <span className="status-punto" />
      <span>{arbol.length} autor(es) · {totalObras} obra(s) · {totalArchivos} archivo(s) indexados</span>
    </footer>
  );
};

export default StatusBar;
