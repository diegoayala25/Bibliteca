import React, { useEffect, useState } from "react";
import { api, EntradaPapelera, InformeIntegridad } from "../lib/tauri";

interface Props {
  /** Se llama tras cambiar rutas o restaurar archivos para refrescar el árbol. */
  onCambio?: () => void;
}

/** Verificación de integridad de la biblioteca y papelera recuperable. */
export function IntegridadPanel({ onCambio }: Props) {
  const [informe, setInforme] = useState<InformeIntegridad | null>(null);
  const [papelera, setPapelera] = useState<EntradaPapelera[]>([]);
  const [ocupado, setOcupado] = useState(false);
  const [mensaje, setMensaje] = useState<string | null>(null);

  const cargarPapelera = () => api.listarPapelera().then(setPapelera).catch(() => setPapelera([]));
  useEffect(() => {
    cargarPapelera();
  }, []);

  const ejecutar = async (tarea: () => Promise<void>) => {
    setOcupado(true);
    setMensaje(null);
    try {
      await tarea();
    } catch (e) {
      setMensaje(`${e}`);
    } finally {
      setOcupado(false);
    }
  };

  const verificar = (profundo: boolean) =>
    ejecutar(async () => setInforme(await api.verificarIntegridad(profundo)));

  const relocalizar = () =>
    ejecutar(async () => {
      const n = await api.relocalizarFaltantes();
      setMensaje(n > 0 ? `Se reencontraron ${n} archivo(s) por su contenido.` : "No se encontró ningún archivo movido.");
      setInforme(await api.verificarIntegridad(false));
      onCambio?.();
    });

  const restaurar = (id: number) =>
    ejecutar(async () => {
      await api.restaurarDePapelera(id);
      await cargarPapelera();
      onCambio?.();
    });

  const vaciar = (id: number | null) => {
    const texto = id === null ? "¿Borrar PARA SIEMPRE todo el contenido de la papelera?" : "¿Borrar este archivo para siempre?";
    if (!window.confirm(texto)) return;
    ejecutar(async () => {
      await api.vaciarPapelera(id);
      await cargarPapelera();
    });
  };

  return (
    <section className="panel-seccion" aria-labelledby="titulo-integridad">
      <h4 id="titulo-integridad" className="panel-subtitulo">
        Integridad y papelera
      </h4>
      <p className="panel-vacio config-ayuda">
        Comprueba que los archivos registrados sigan en su sitio. Si los moviste o renombraste fuera de la app, se
        reencuentran por su contenido en las carpetas vigiladas. Los archivos que eliminas del disco desde la app van
        a la papelera y se pueden restaurar.
      </p>
      <div className="config-acciones-respaldo">
        <button className="btn btn-secundario" onClick={() => verificar(false)} disabled={ocupado}>
          Verificar (rápido)
        </button>
        <button className="btn btn-secundario" onClick={() => verificar(true)} disabled={ocupado}>
          Verificar a fondo (hash)
        </button>
        <button className="btn btn-secundario" onClick={relocalizar} disabled={ocupado}>
          Buscar archivos movidos
        </button>
      </div>
      {mensaje && (
        <p className="panel-vacio" role="status">
          {mensaje}
        </p>
      )}
      {informe && (
        <div className="panel-vacio" role="status">
          <p>
            {informe.correctos} de {informe.total} archivos correctos.
            {informe.problemas.length > 0 && ` ${informe.problemas.length} con problemas:`}
          </p>
          <ul>
            {informe.problemas.slice(0, 50).map((p) => (
              <li key={p.archivo_id}>
                {p.estado === "Faltante" ? "Falta" : p.estado === "Modificado" ? "Modificado" : "No es un archivo"}:{" "}
                {p.titulo ?? p.ruta}
              </li>
            ))}
          </ul>
          {informe.problemas.length > 50 && <p>… y {informe.problemas.length - 50} más.</p>}
        </div>
      )}
      <h5>Papelera ({papelera.length})</h5>
      {papelera.length === 0 ? (
        <p className="panel-vacio">Vacía.</p>
      ) : (
        <>
          <ul className="panel-vacio">
            {papelera.map((e) => (
              <li key={e.id}>
                {e.titulo ?? e.ruta_original.split(/[\\/]/).pop()} · {e.eliminado_en}{" "}
                <button className="btn btn-secundario" onClick={() => restaurar(e.id)} disabled={ocupado}>
                  Restaurar
                </button>{" "}
                <button className="btn btn-secundario" onClick={() => vaciar(e.id)} disabled={ocupado}>
                  Borrar para siempre
                </button>
              </li>
            ))}
          </ul>
          <button className="btn btn-secundario" onClick={() => vaciar(null)} disabled={ocupado}>
            Vaciar papelera
          </button>
        </>
      )}
    </section>
  );
}
