import React, { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Minus, Square, Copy, X, Library } from "lucide-react";

/**
 * La ventana se crea con `decorations: false` (ver tauri.conf.json) para
 * poder dibujar nosotros mismos la barra de título, igual que en el
 * wireframe de estilo.txt. Sin esto, en Windows/Linux no aparecen los
 * botones de minimizar/maximizar/cerrar en ningún lado.
 */
export const TitleBar: React.FC = () => {
  const [maximizada, setMaximizada] = useState(false);
  const ventana = getCurrentWindow();

  useEffect(() => {
    ventana.isMaximized().then(setMaximizada).catch(() => {});
    const unlisten = ventana.onResized(() => {
      ventana.isMaximized().then(setMaximizada).catch(() => {});
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  return (
    <div className="titlebar" data-tauri-drag-region>
      <div className="titlebar-marca" data-tauri-drag-region>
        <Library size={15} strokeWidth={2} />
        <span data-tauri-drag-region>Biblioteca Digital</span>
      </div>

      <div className="titlebar-controles">
        <button
          className="titlebar-btn"
          title="Minimizar"
          aria-label="Minimizar ventana"
          onClick={() => ventana.minimize()}
        >
          <Minus size={14} />
        </button>
        <button
          className="titlebar-btn"
          title={maximizada ? "Restaurar" : "Maximizar"}
          aria-label={maximizada ? "Restaurar ventana" : "Maximizar ventana"}
          onClick={() => ventana.toggleMaximize()}
        >
          {maximizada ? <Copy size={12} /> : <Square size={12} />}
        </button>
        <button
          className="titlebar-btn titlebar-btn-cerrar"
          title="Cerrar"
          aria-label="Cerrar ventana"
          onClick={() => ventana.close()}
        >
          <X size={15} />
        </button>
      </div>
    </div>
  );
};

export default TitleBar;
