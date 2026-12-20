import React, { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { X } from "lucide-react";
import { api, EstadoJob, Trabajo } from "../lib/tauri";

const ETIQUETA_ESTADO: Record<EstadoJob, string> = {
  PENDIENTE: "En cola",
  EN_PROGRESO: "En progreso",
  COMPLETADO: "Completado",
  FALLIDO: "Falló",
  CANCELADO: "Cancelado",
};

/**
 * Pequeño panel flotante con las tareas en segundo plano (importaciones,
 * reorganizaciones): progreso en vivo, cancelar, y un vistazo a las últimas
 * terminadas. Se oculta solo cuando no hay nada activo ni reciente.
 */
export function TrabajosPanel() {
  const [trabajos, setTrabajos] = useState<Trabajo[]>([]);
  const [cerradoManualmente, setCerradoManualmente] = useState(false);
  const huboActivoRef = useRef(false);

  const cargar = () => api.listarTrabajos().then(setTrabajos).catch(() => {});

  useEffect(() => {
    cargar();
    const unlisten = listen("trabajo-actualizado", cargar);
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  const activos = trabajos.filter((t) => t.estado === "EN_PROGRESO" || t.estado === "PENDIENTE");
  const recientes = trabajos.filter((t) => t.estado !== "EN_PROGRESO" && t.estado !== "PENDIENTE").slice(0, 3);

  useEffect(() => {
    if (activos.length > 0) {
      huboActivoRef.current = true;
      setCerradoManualmente(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activos.length]);

  if (cerradoManualmente || (activos.length === 0 && (!huboActivoRef.current || recientes.length === 0))) {
    return null;
  }

  return (
    <div className="panel-trabajos" role="status" aria-live="polite">
      <div className="panel-trabajos-cabecera">
        <span>Tareas en segundo plano</span>
        {activos.length === 0 && (
          <button
            className="btn-icono"
            onClick={() => setCerradoManualmente(true)}
            aria-label="Cerrar panel de tareas"
          >
            <X size={14} />
          </button>
        )}
      </div>
      <ul className="panel-trabajos-lista">
        {[...activos, ...recientes].map((t) => (
          <li key={t.id} className={`panel-trabajos-item panel-trabajos-${t.estado.toLowerCase()}`}>
            <div className="panel-trabajos-fila">
              <span>
                {t.tipo} — {ETIQUETA_ESTADO[t.estado]}
              </span>
              {t.cancelable && (
                <button className="btn btn-secundario" onClick={() => api.cancelarTrabajo(t.id).then(cargar)}>
                  Cancelar
                </button>
              )}
            </div>
            {(t.estado === "EN_PROGRESO" || t.estado === "PENDIENTE") && (
              <div className="barra-progreso">
                <div className="barra-progreso-relleno" style={{ width: `${Math.max(2, t.porcentaje)}%` }} />
              </div>
            )}
            {t.mensaje && <p className="panel-trabajos-mensaje">{t.mensaje}</p>}
          </li>
        ))}
      </ul>
    </div>
  );
}
