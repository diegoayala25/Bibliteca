import React, { useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Search, RefreshCw, PanelLeftOpen, PanelRightOpen, Loader2 } from "lucide-react";
import { api, ArchivoNodo, AutorNodo, Etiqueta, ObraNodo } from "./lib/tauri";
import { TitleBar } from "./components/TitleBar";
import { AddMenu } from "./components/AddMenu";
import { Sidebar, VistaRapida } from "./components/Sidebar";
import { ContentGrid } from "./components/ContentGrid";
import { Inspector } from "./components/Inspector";
import { StatusBar } from "./components/StatusBar";
import { TrabajosPanel } from "./components/TrabajosPanel";
import { Lector } from "./components/Lector";
import { Configuracion } from "./components/Configuracion";

/**
 * Layout de 3 paneles (Master-Detail con explorador jerárquico):
 * Navegación/Árbol · Contenido principal (grid de portadas) · Inspector.
 * Estructura descrita en el wireframe original (paso10 / estilo.txt).
 */
export default function App() {
  const [arbol, setArbol] = useState<AutorNodo[]>([]);
  const [cargandoArbol, setCargandoArbol] = useState(true);
  const [busqueda, setBusqueda] = useState("");
  const [avisoEliminado, setAvisoEliminado] = useState<string | null>(null);
  const [vistaActiva, setVistaActiva] = useState<VistaRapida>("TODOS");
  const [obraSeleccionada, setObraSeleccionada] = useState<ObraNodo | null>(null);

  const [sidebarVisible, setSidebarVisible] = useState(true);
  const [inspectorVisible, setInspectorVisible] = useState(true);

  const [lectorAbierto, setLectorAbierto] = useState<{ archivo: ArchivoNodo; obra: ObraNodo } | null>(null);
  const [configuracionAbierta, setConfiguracionAbierta] = useState(false);

  const [etiquetas, setEtiquetas] = useState<Etiqueta[]>([]);
  const [etiquetasFiltro, setEtiquetasFiltro] = useState<number[]>([]);
  const [tiposFiltro, setTiposFiltro] = useState<string[]>([]);
  const [estadosPubFiltro, setEstadosPubFiltro] = useState<string[]>([]);

  const toggleEnLista = <T,>(lista: T[], valor: T): T[] =>
    lista.includes(valor) ? lista.filter((v) => v !== valor) : [...lista, valor];

  // Resultados de búsqueda de texto completo (FTS5): a diferencia del
  // filtro de arriba (título/autor/tipo sobre lo ya cargado), esta
  // consulta va al backend y también encuentra coincidencias dentro de
  // la sinopsis y los nombres de capítulo/archivo.
  const [resultadosFts, setResultadosFts] = useState<
    { tipo: string; id: number; texto: string }[] | null
  >(null);
  const [buscandoFts, setBuscandoFts] = useState(false);
  const debounceFtsRef = useRef<number | null>(null);

  const cargarEtiquetas = () => {
    api.listarEtiquetas().then(setEtiquetas).catch(console.error);
  };

  const cargarArbol = () => {
    setCargandoArbol(true);
    api
      .obtenerArbol()
      .then((nuevoArbol) => {
        setArbol(nuevoArbol);
        // Si la obra seleccionada sigue existiendo, refresca su referencia
        // (p. ej. tras aplicar metadatos de internet) en vez de dejar el
        // Inspector mostrando el objeto viejo.
        setObraSeleccionada((actual) => {
          if (!actual) return actual;
          for (const autor of nuevoArbol) {
            const encontrada = autor.obras.find((o) => o.obra_id === actual.obra_id);
            if (encontrada) return encontrada;
          }
          return null;
        });
      })
      .catch(console.error)
      .finally(() => setCargandoArbol(false));
  };

  useEffect(() => {
    cargarArbol();
    cargarEtiquetas();

    // Sync liviano de progreso al abrir la app (best-effort: si no hay
    // carpeta configurada todavía, `sincronizarProgreso` rechaza y acá
    // simplemente no hacemos nada — no vale la pena molestar al usuario
    // con un error por algo que ni configuró).
    api
      .obtenerConfigSync()
      .then((config) => {
        if (config.carpeta) return api.sincronizarProgreso().then(() => cargarArbol());
      })
      .catch(() => {});

    // Cuando el bot de Telegram indexa un archivo nuevo en segundo plano
    // (ver src-tauri/src/telegram/mod.rs), o el watcher de carpetas
    // detecta/reorganiza algo solo (ver src-tauri/src/watcher/mod.rs),
    // refresca la biblioteca sola en vez de que el usuario tenga que
    // acordarse de apretar "Actualizar".
    const desuscribir = Promise.all([
      listen<{ nombre: string; archivos_nuevos: number }>("telegram-archivo-recibido", () => {
        cargarArbol();
        cargarEtiquetas();
      }),
      listen("watcher-archivos-nuevos", () => {
        cargarArbol();
        cargarEtiquetas();
      }),
      listen("watcher-reorganizacion-automatica", () => {
        cargarArbol();
      }),
      listen("watcher-archivo-renombrado", () => {
        cargarArbol();
      }),
      // Un archivo desapareció del disco: el registro se conserva (puede ser
      // un disco desmontado), pero se avisa y se refresca el árbol.
      listen<{ ruta: string }>("watcher-archivo-eliminado", (e) => {
        const nombre = e.payload?.ruta?.split(/[\\/]/).pop() ?? "un archivo";
        setAvisoEliminado(`Se eliminó o movió del disco: ${nombre}`);
        window.setTimeout(() => setAvisoEliminado(null), 8000);
        cargarArbol();
      }),
    ]);

    // Sync liviano de progreso al cerrar la app: si hay carpeta
    // configurada, exporta el estado propio antes de que la ventana
    // termine de cerrarse, para que el otro dispositivo lo encuentre la
    // próxima vez que sincronice. Si falla (carpeta no accesible, etc.)
    // no bloquea el cierre — es best-effort.
    let desuscribirCierre: (() => void) | null = null;
    getCurrentWindow()
      .onCloseRequested(async (event) => {
        // Cierre seguro: se detiene el cierre hasta que el sync termine (con
        // un tope de 5 s para no dejar la app colgada si la carpeta no
        // responde) y luego se cierra de verdad. Sin preventDefault el
        // sync no estaba garantizado.
        event.preventDefault();
        try {
          const config = await api.obtenerConfigSync();
          if (config.carpeta) {
            await Promise.race([
              api.sincronizarProgreso(),
              new Promise((resolve) => window.setTimeout(resolve, 5000)),
            ]);
          }
        } catch {
          // best-effort: nunca impedimos que la app cierre por esto
        }
        await getCurrentWindow().destroy();
      })
      .then((fn) => {
        desuscribirCierre = fn;
      });

    return () => {
      desuscribir.then((fns) => fns.forEach((fn) => fn()));
      desuscribirCierre?.();
    };
  }, []);

  // Búsqueda de texto completo (backend), con debounce para no invocar el
  // comando en cada tecla. Solo se activa a partir de 2 caracteres.
  useEffect(() => {
    if (debounceFtsRef.current) window.clearTimeout(debounceFtsRef.current);
    const termino = busqueda.trim();
    if (termino.length < 2) {
      setResultadosFts(null);
      setBuscandoFts(false);
      return;
    }
    setBuscandoFts(true);
    debounceFtsRef.current = window.setTimeout(() => {
      api
        .buscar(termino)
        .then((filas) => setResultadosFts(filas.map(([tipo, id, texto]) => ({ tipo, id, texto }))))
        .catch(() => setResultadosFts(null))
        .finally(() => setBuscandoFts(false));
    }, 300);
    return () => {
      if (debounceFtsRef.current) window.clearTimeout(debounceFtsRef.current);
    };
  }, [busqueda]);

  // Resuelve un resultado de búsqueda (obra/autor/archivo) a la obra
  // correspondiente y la selecciona en el Inspector.
  const seleccionarResultadoFts = (r: { tipo: string; id: number }) => {
    for (const autor of arbol) {
      for (const obra of autor.obras) {
        if (r.tipo === "obra" && obra.obra_id === r.id) {
          setObraSeleccionada(obra);
          setResultadosFts(null);
          return;
        }
        if (r.tipo === "archivo" && obra.archivos.some((a) => a.archivo_id === r.id)) {
          setObraSeleccionada(obra);
          setResultadosFts(null);
          return;
        }
      }
      if (r.tipo === "autor" && autor.autor_id === r.id && autor.obras.length > 0) {
        setObraSeleccionada(autor.obras[0]);
        setResultadosFts(null);
        return;
      }
    }
  };

  // Todas las obras "planas", con el nombre de autor ya resuelto (útil
  // para el grid central y para el filtro de búsqueda/vistas rápidas).
  const obrasVisibles = useMemo(() => {
    const termino = busqueda.trim().toLowerCase();
    const todas = arbol.flatMap((autor) =>
      autor.obras.map((obra) => ({ obra, autorNombre: autor.autor_nombre }))
    );

    return todas
      .filter(({ obra }) => {
        if (vistaActiva === "TODOS") return true;
        return obra.archivos.some((a) => a.estado_lectura === vistaActiva);
      })
      .filter(({ obra }) => {
        if (tiposFiltro.length === 0) return true;
        return tiposFiltro.includes(obra.tipo);
      })
      .filter(({ obra }) => {
        if (estadosPubFiltro.length === 0) return true;
        return estadosPubFiltro.includes(obra.estado_publicacion);
      })
      .filter(({ obra }) => {
        if (etiquetasFiltro.length === 0) return true;
        return obra.etiquetas.some((e) => etiquetasFiltro.includes(e.id));
      })
      .filter(({ obra, autorNombre }) => {
        if (!termino) return true;
        return (
          obra.titulo.toLowerCase().includes(termino) ||
          autorNombre.toLowerCase().includes(termino) ||
          obra.tipo.toLowerCase().includes(termino)
        );
      })
      .map(({ obra }) => obra);
  }, [arbol, busqueda, vistaActiva, tiposFiltro, estadosPubFiltro, etiquetasFiltro]);

  // Lista de autores ya existentes (sin duplicados), para el
  // autocompletado del formulario de edición manual: reduce el riesgo de
  // crear "Yomu Mishima" y "yomu mishima" como personas distintas por un
  // typo, más allá de la comparación insensible a mayúsculas del backend.
  const autoresExistentes = useMemo(() => {
    const nombres = new Set<string>();
    for (const autor of arbol) nombres.add(autor.autor_nombre);
    return Array.from(nombres).sort((a, b) => a.localeCompare(b));
  }, [arbol]);

  return (
    <div className="app-shell">
      <TitleBar />

      <div className="app-layout">
        <header className="app-header">
          {!sidebarVisible && (
            <button
              className="icon-btn"
              title="Mostrar panel de navegación"
              aria-label="Mostrar panel de navegación"
              onClick={() => setSidebarVisible(true)}
            >
              <PanelLeftOpen size={16} />
            </button>
          )}

          <div className="omnibox">
            <Search size={15} />
            <input
              placeholder="Buscar por título, autor, tipo o sinopsis..."
              value={busqueda}
              onChange={(e) => setBusqueda(e.target.value)}
            />
            {buscandoFts && <Loader2 size={14} className="girando" />}

            {resultadosFts && resultadosFts.length > 0 && (
              <div className="omnibox-resultados">
                {resultadosFts.slice(0, 12).map((r) => (
                  <button
                    key={`${r.tipo}-${r.id}`}
                    className="omnibox-resultado-item"
                    onClick={() => seleccionarResultadoFts(r)}
                  >
                    <span className="omnibox-resultado-tipo">
                      {r.tipo === "obra" ? "Obra" : r.tipo === "autor" ? "Autor" : "Capítulo"}
                    </span>
                    <span className="omnibox-resultado-texto">{r.texto || "(sin título)"}</span>
                  </button>
                ))}
              </div>
            )}
            {resultadosFts && resultadosFts.length === 0 && !buscandoFts && (
              <div className="omnibox-resultados">
                <p className="omnibox-resultado-vacio">Sin coincidencias en sinopsis, capítulos o autores.</p>
              </div>
            )}
          </div>

          <AddMenu onImportado={cargarArbol} />

          <button className="icon-btn" title="Actualizar biblioteca" aria-label="Actualizar biblioteca" onClick={cargarArbol}>
            <RefreshCw size={15} className={cargandoArbol ? "girando" : ""} />
          </button>

          {!inspectorVisible && (
            <button
              className="icon-btn"
              title="Mostrar inspector"
              aria-label="Mostrar inspector de metadatos"
              onClick={() => setInspectorVisible(true)}
            >
              <PanelRightOpen size={16} />
            </button>
          )}
        </header>

        <div
          className="app-paneles"
          style={{
            gridTemplateColumns: `${sidebarVisible ? "260px" : "0px"} 1fr ${inspectorVisible ? "320px" : "0px"}`,
          }}
        >
          {/*
            Los 3 paneles se mantienen siempre montados y en el mismo orden
            en el DOM; la visibilidad se controla solo con el ancho de la
            columna del grid (arriba) más "overflow: hidden" en .panel.
            Si en cambio se desmontan condicionalmente (como antes), al
            faltar un hijo el auto-placement de CSS Grid reubica a los
            paneles restantes en las columnas equivocadas (p. ej. el
            Inspector termina ocupando la columna central "1fr" y el panel
            central queda aplastado en una columna de 0px).
          */}
          <Sidebar
            arbol={arbol}
            vistaActiva={vistaActiva}
            onCambiarVista={setVistaActiva}
            obraSeleccionadaId={obraSeleccionada?.obra_id ?? null}
            onSeleccionarObra={setObraSeleccionada}
            onColapsar={() => setSidebarVisible(false)}
            onAbrirConfiguracion={() => setConfiguracionAbierta(true)}
            etiquetas={etiquetas}
            etiquetasFiltro={etiquetasFiltro}
            onToggleEtiqueta={(id) => setEtiquetasFiltro((actual) => toggleEnLista(actual, id))}
            tiposFiltro={tiposFiltro}
            onToggleTipo={(tipo) => setTiposFiltro((actual) => toggleEnLista(actual, tipo))}
            estadosPubFiltro={estadosPubFiltro}
            onToggleEstadoPub={(estado) => setEstadosPubFiltro((actual) => toggleEnLista(actual, estado))}
            onLimpiarFiltros={() => {
              setEtiquetasFiltro([]);
              setTiposFiltro([]);
              setEstadosPubFiltro([]);
            }}
          />

          <main className="panel panel-central">
            <ContentGrid
              obras={obrasVisibles}
              obraSeleccionadaId={obraSeleccionada?.obra_id ?? null}
              onSeleccionarObra={setObraSeleccionada}
              onLeer={(archivo, obra) => setLectorAbierto({ archivo, obra })}
            />
          </main>

          <Inspector
            obra={obraSeleccionada}
            onColapsar={() => setInspectorVisible(false)}
            onMetadatosAplicados={() => {
              cargarArbol();
              cargarEtiquetas();
            }}
            onLeer={(archivo, obra) => setLectorAbierto({ archivo, obra })}
            autoresExistentes={autoresExistentes}
          />
        </div>

        {avisoEliminado && (
          <div role="status" aria-live="polite" className="aviso-watcher">
            {avisoEliminado}
          </div>
        )}
        <TrabajosPanel />
        <StatusBar arbol={arbol} />
      </div>

      {lectorAbierto && (
        <Lector
          archivo={lectorAbierto.archivo}
          obra={lectorAbierto.obra}
          onCerrar={() => setLectorAbierto(null)}
        />
      )}

      {configuracionAbierta && (
        <Configuracion
          onCerrar={() => setConfiguracionAbierta(false)}
          onCambiosAplicados={() => {
            cargarArbol();
            cargarEtiquetas();
          }}
        />
      )}
    </div>
  );
}
