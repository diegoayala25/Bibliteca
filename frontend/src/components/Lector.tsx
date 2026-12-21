import React, { useEffect, useMemo, useRef, useState } from "react";
import { Document, Page, pdfjs } from "react-pdf";
import { PDFDataRangeTransport } from "pdfjs-dist";
import "react-pdf/dist/Page/AnnotationLayer.css";
import "react-pdf/dist/Page/TextLayer.css";
import ePub, { Rendition } from "epubjs";
import mammoth from "mammoth";
import DOMPurify from "dompurify";
import readExcelFile from "read-excel-file/universal-single-thread";
import {
  ChevronLeft,
  ChevronRight,
  X,
  ExternalLink,
  Loader2,
  ZoomIn,
  ZoomOut,
  Maximize2,
  Volume2,
  Play,
  Pause,
  Square,
} from "lucide-react";
import { api, ArchivoNodo, ObraNodo, PaginaComic } from "../lib/tauri";

// pdf.js necesita su worker; lo servimos como asset local (vía Vite) para
// que el lector funcione sin conexión, en vez de apuntar a un CDN.
// eslint-disable-next-line import/no-unresolved
import pdfWorkerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
pdfjs.GlobalWorkerOptions.workerSrc = pdfWorkerUrl;

interface LectorProps {
  archivo: ArchivoNodo;
  obra: ObraNodo;
  onCerrar: () => void;
}

type ModoLectura = "pagina" | "doble" | "cascada";

function base64ABytes(b64: string): Uint8Array {
  const binario = atob(b64);
  const bytes = new Uint8Array(binario.length);
  for (let i = 0; i < binario.length; i++) bytes[i] = binario.charCodeAt(i);
  return bytes;
}

function mimeDesdeNombre(nombre: string): string {
  const ext = nombre.split(".").pop()?.toLowerCase() ?? "";
  switch (ext) {
    case "jpg":
    case "jpeg":
      return "image/jpeg";
    case "png":
      return "image/png";
    case "gif":
      return "image/gif";
    case "webp":
      return "image/webp";
    case "bmp":
      return "image/bmp";
    case "avif":
      return "image/avif";
    default:
      return "image/jpeg";
  }
}

function blobADataUrl(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const lector = new FileReader();
    lector.onload = () => resolve(lector.result as string);
    lector.onerror = () => reject(lector.error);
    lector.readAsDataURL(blob);
  });
}

// Formatos con un lector propio dentro de la app; el resto cae al botón
// "abrir con la aplicación externa" (MOBI/AZW3: formatos propietarios de
// Amazon sin una librería de parseo confiable disponible aquí — la mejor
// alternativa real para esos dos es Calibre, no una implementación propia).
/** Límite del lector de Excel: read-excel-file parsea todo en memoria. */
const MAX_BYTES_XLSX = 25 * 1024 * 1024;

/** PDFs más grandes que esto se abren "por bloques" (ver `TransportePdf`)
 * en vez de cargar el archivo entero en memoria. Por debajo de este umbral
 * se mantiene el camino de siempre (más simple y ya probado). */
const UMBRAL_RANGO_PDF = 50 * 1024 * 1024;

/**
 * Sirve un PDF a pdf.js pidiendo solo los rangos de bytes que realmente
 * necesita (vía IPC a `leer_rango_archivo`), en vez de volcar el archivo
 * completo en la WebView. Si una petición de rango falla, se resuelve con
 * un trozo vacío: pdf.js puede reintentar esa zona más adelante en vez de
 * que todo el documento quede sin poder abrirse.
 */
class TransportePdf extends PDFDataRangeTransport {
  private cancelado = false;

  constructor(
    private rutaLocal: string,
    longitud: number,
    private alFallar: (error: unknown) => void,
  ) {
    super(longitud, null);
  }

  cancelar(): void {
    this.cancelado = true;
  }

  requestDataRange(inicio: number, fin: number): void {
    if (this.cancelado) return;
    api
      .leerRangoArchivo(this.rutaLocal, inicio, fin - inicio)
      .then((b64) => {
        if (!this.cancelado) {
          this.onDataRange(inicio, base64ABytes(b64));
        }
      })
      .catch((err) => {
        if (!this.cancelado) {
          this.cancelado = true;
          this.alFallar(err);
        }
      });
  }
}

/** Sanea el HTML producido por mammoth a partir de un .docx no confiable. */
function sanearHtmlDocx(html: string): string {
  return DOMPurify.sanitize(html, {
    USE_PROFILES: { html: true },
    FORBID_TAGS: ["style", "form", "input", "button", "iframe", "object", "embed", "link", "meta", "base"],
    FORBID_ATTR: ["style", "srcset"],
    // Solo http(s) y mailto en enlaces; las imágenes embebidas del docx son data:image.
    ALLOWED_URI_REGEXP: /^(?:https?:|mailto:|#|data:image\/(?:png|jpe?g|gif|webp);base64,)/i,
  });
}

const FORMATOS_CON_LECTOR = new Set(["PDF", "EPUB", "DOCX", "TXT", "CBZ", "CBR", "XLSX"]);
const FORMATOS_PAGINADOS = new Set(["PDF", "CBZ", "CBR"]);
// Formatos de los que se puede extraer texto plano para leer en voz alta.
// CBZ/CBR quedan afuera porque son solo imágenes (sin texto seleccionable).
const FORMATOS_CON_TTS = new Set(["PDF", "EPUB", "DOCX", "TXT"]);

// La lectura en voz ya NO usa la Web Speech API del navegador: en el
// WebView de Linux (WebKitGTK) suele no estar disponible en absoluto, lo
// que rompía el lector para cualquier formato apenas se montaba (ver
// tts::motor_nativo en el backend). Ahora habla el sistema operativo
// directamente (spd-say/espeak en Linux, `say` en macOS, System.Speech en
// Windows) vía comandos Tauri, y la disponibilidad se consulta al backend
// en vez de mirar una propiedad del navegador.

export const Lector: React.FC<LectorProps> = ({ archivo, obra, onCerrar }) => {
  const [bytes, setBytes] = useState<Uint8Array | null>(null);
  // Solo para PDFs grandes (ver UMBRAL_RANGO_PDF); si falla, se reintenta
  // con `bytes` completos en vez de dejar el PDF sin poder abrirse.
  const [transportePdf, setTransportePdf] = useState<TransportePdf | null>(null);
  const fallbackPdfRef = useRef(false);
  const rutaActivaRef = useRef(archivo.ruta_local);
  rutaActivaRef.current = archivo.ruta_local;
  const [error, setError] = useState<string | null>(null);
  const [cargando, setCargando] = useState(true);

  // Compartido entre PDF y cómics (CBZ/CBR): ambos son "N páginas", solo
  // cambia cómo se obtiene y renderiza cada una.
  const [numPaginas, setNumPaginas] = useState<number | null>(null);
  const [pagina, setPagina] = useState(Math.max(1, archivo.progreso_pagina || 1));

  // Modo de lectura y zoom: solo aplican a PDF/CBZ/CBR (páginas discretas).
  // "pagina": una página a la vez. "doble": dos páginas lado a lado, solo
  // de izquierda a derecha (como pediste, sin modo manga R→L). "cascada":
  // scroll continuo con todas las páginas apiladas, estilo webtoon.
  const [modoLectura, setModoLectura] = useState<ModoLectura>("pagina");
  const [zoomPct, setZoomPct] = useState(100); // 100% = ajustado a la altura del panel

  // Solo relevante para CBZ/CBR.
  // Solo los NOMBRES de página se guardan en estado; las imágenes se piden
  // una a una y viven en una caché acotada (antes se cargaba el cómic
  // completo en base64: cientos de MB de RAM en archivos grandes).
  const [paginasComic, setPaginasComic] = useState<string[] | null>(null);
  const cacheComicRef = useRef<Map<number, string>>(new Map());
  const pidiendoComicRef = useRef<Set<number>>(new Set());
  const generacionComicRef = useRef(0);
  const [, setTickComic] = useState(0);
  // Páginas cuya imagen no se pudo decodificar (corrupta dentro del ZIP/RAR):
  // antes se mostraba el ícono roto del navegador sin explicación ni forma
  // de saber qué pasó; ahora se avisa explícitamente en esa página.
  const [paginasComicRotas, setPaginasComicRotas] = useState<Set<number>>(new Set());

  // Solo relevante para EPUB.
  const contenedorEpubRef = useRef<HTMLDivElement>(null);
  const renditionRef = useRef<Rendition | null>(null);
  // Antes no había NADA mostrándose entre "ya tenemos los bytes" y "epub.js
  // terminó de renderizar" — durante ese lapso (que puede tardar varios
  // segundos en EPUBs grandes o con muchas imágenes) el usuario veía el
  // contenedor vacío, que con el tema oscuro de la app se ve directamente
  // como pantalla negra. Ahora hay un spinner explícito hasta que
  // `rendition.display()` resuelve, y un timeout de seguridad por si el
  // EPUB está corrupto y epub.js se queda esperando para siempre sin
  // rechazar la promesa (le pasa con algunos EPUBs mal empaquetados).
  const [epubCargando, setEpubCargando] = useState(true);

  // Solo relevante para DOCX.
  const [htmlDocx, setHtmlDocx] = useState<string | null>(null);

  // Solo relevante para TXT.
  const [textoPlano, setTextoPlano] = useState<string | null>(null);

  // Solo relevante para XLSX. Cada hoja se trata como una "página" más
  // (reutiliza `pagina`/`numPaginas`, igual que PDF/cómics), así el
  // progreso de lectura y la navegación con flechas funcionan igual que
  // en el resto de los formatos paginados.
  const [hojasExcel, setHojasExcel] = useState<{ sheet: string; data: unknown[][] }[] | null>(null);

  // Mide el panel de contenido para poder "ajustar a la ventana" por
  // defecto (evita tener que hacer scroll horizontal/vertical de más) y
  // para que el zoom manual sea relativo a ese tamaño base.
  const contenidoRef = useRef<HTMLDivElement>(null);
  const [altoContenido, setAltoContenido] = useState(720);

  // Evita reintentar/guardar la portada más de una vez por archivo abierto.
  const portadaIntentadaRef = useRef(false);
  const pdfPrimeraPaginaRef = useRef<HTMLDivElement>(null);
  const scrollTimeoutRef = useRef<number | null>(null);

  // Virtualización del modo cascada: con archivos largos (300+ páginas)
  // montar TODAS las páginas de golpe en el DOM es pesado. Como en este
  // modo todas las páginas comparten la misma altura objetivo
  // (`alturaPagina`), alcanza con trackear el scroll y renderizar solo
  // las páginas cercanas a lo visible, dejando un contenedor del alto
  // total simulado para que la barra de scroll se comporte igual que si
  // estuvieran todas montadas.
  const [scrollTop, setScrollTop] = useState(0);
  const GAP_CASCADA = 10;
  const BUFFER_CASCADA = 2;

  // Lectura en voz (TTS). Usa la Web Speech API del propio navegador
  // embebido de Tauri (funciona sin internet); el texto se extrae según
  // el formato (ver obtenerTextoParaTts) y se sanea en el backend
  // (tts::sanitizer) antes de mandarlo al motor de voz, para que no lea
  // literalmente asteriscos, comillas, notas al pie, etc.
  const [ttsVisible, setTtsVisible] = useState(false);
  const [ttsDisponible, setTtsDisponible] = useState(false);
  const [ttsCargando, setTtsCargando] = useState(false);
  const [ttsOraciones, setTtsOraciones] = useState<string[]>([]);
  const [ttsIndice, setTtsIndice] = useState(0);
  const [ttsReproduciendo, setTtsReproduciendo] = useState(false);
  const [ttsVelocidad, setTtsVelocidad] = useState(1.0);
  // Idioma de lectura: evita forzar pronunciación en español sobre texto
  // en inglés (frecuente en traducciones de novelas web/ligeras) y
  // viceversa, algo que antes estaba fijo y sonaba muy artificial.
  const [ttsIdioma, setTtsIdioma] = useState<"es" | "en">("es");
  const ttsIdiomaRef = useRef<"es" | "en">("es");
  const pdfDocRef = useRef<{ getPage: (n: number) => Promise<any> } | null>(null);
  // El loop de reproducción es un bucle async (ver ttsHablarDesde); estas
  // refs le permiten leer "¿sigo activo?" y "¿a qué velocidad?" en cada
  // vuelta sin depender de closures viejas de useState.
  const ttsActivoRef = useRef(false);
  const ttsVelocidadRef = useRef(1.0);

  useEffect(() => {
    ttsVelocidadRef.current = ttsVelocidad;
  }, [ttsVelocidad]);

  useEffect(() => {
    ttsIdiomaRef.current = ttsIdioma;
  }, [ttsIdioma]);

  // Disponibilidad del motor de voz nativo: se consulta una sola vez (no
  // depende del archivo abierto, es una capacidad del sistema operativo).
  useEffect(() => {
    api
      .ttsNativoDisponible()
      .then(setTtsDisponible)
      .catch(() => setTtsDisponible(false));
  }, []);

  const esComic = archivo.formato === "CBZ" || archivo.formato === "CBR";

  // Cerrar con Escape: antes esto estaba duplicado en 3 lugares distintos
  // (paginados, EPUB, XLSX) y ninguno cubría DOCX/TXT, así que en esos dos
  // formatos Escape simplemente no hacía nada. Un solo listener global,
  // válido para cualquier formato, reemplaza a los tres.
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") onCerrar();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onCerrar]);

  // Ajuste automático por defecto: cada "página" ocupa el alto disponible
  // del panel (menos un margen), multiplicado por el zoom manual. Así el
  // documento entra sin tener que desplazar arriba/abajo salvo que el
  // usuario aumente el zoom a propósito. Se calcula temprano porque tanto
  // la virtualización del modo cascada como el render de páginas la usan.
  const alturaPagina = Math.max(200, (altoContenido - 24) * (zoomPct / 100));

  useEffect(() => {
    const el = contenidoRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const obs = new ResizeObserver((entradas) => {
      const entrada = entradas[0];
      if (entrada) setAltoContenido(entrada.contentRect.height);
    });
    obs.observe(el);
    return () => obs.disconnect();
  }, []);

  // Reinicia modo/zoom/portada/TTS al cambiar de archivo.
  useEffect(() => {
    setModoLectura("pagina");
    setZoomPct(100);
    portadaIntentadaRef.current = false;
    ttsActivoRef.current = false;
    api.detenerTtsNativo().catch(() => {});
    setTtsVisible(false);
    setTtsOraciones([]);
    setTtsIndice(0);
    setTtsReproduciendo(false);
  }, [archivo.archivo_id]);

  // Corta la voz si se cierra el lector con TTS todavía reproduciendo.
  useEffect(() => {
    return () => {
      ttsActivoRef.current = false;
      api.detenerTtsNativo().catch(() => {});
    };
  }, []);

  // Carga inicial: bytes crudos para PDF/EPUB/DOCX/TXT, o la lista de
  // páginas ya decodificadas para CBZ/CBR (comandos distintos porque un
  // cómic puede tener decenas de imágenes; no tiene sentido pedir "el
  // archivo entero" y parsear el ZIP/RAR en el navegador).
  useEffect(() => {
    let cancelado = false;
    setCargando(true);
    setError(null);
    setBytes(null);
    setPaginasComic(null);
    setPaginasComicRotas(new Set());
    setPaginasPdfRotas(new Set());
    setNumPaginas(null);
    setHojasExcel(null);
    setTransportePdf((prev) => {
      prev?.cancelar();
      return null;
    });
    fallbackPdfRef.current = false;

    // PDFs grandes: pedir solo los rangos de bytes que pdf.js necesita en
    // cada momento, en vez de volcar el archivo entero en memoria. Si algo
    // falla al preparar el transporte (tamaño ilegible, etc.), se cae al
    // camino de siempre sin dejar el lector sin abrir.
    let transporteActual: TransportePdf | null = null;
    const cargarComoBytes = () => {
      if (cancelado || fallbackPdfRef.current) return;
      fallbackPdfRef.current = true;
      transporteActual?.cancelar();
      setTransportePdf(null);
      setCargando(true);
      api
        .leerArchivoBytes(archivo.ruta_local)
        .then((b64) => {
          if (!cancelado) setBytes(base64ABytes(b64));
        })
        .catch((e) => {
          if (!cancelado) setError(`No se pudo leer el archivo: ${e}`);
        })
        .finally(() => {
          if (!cancelado) setCargando(false);
        });
    };

    if (archivo.formato === "PDF") {
      api
        .tamanoArchivo(archivo.ruta_local)
        .then((tam) => {
          if (cancelado) return;
          if (tam > UMBRAL_RANGO_PDF) {
            transporteActual = new TransportePdf(
              archivo.ruta_local,
              tam,
              () => cargarComoBytes(),
            );
            setTransportePdf(transporteActual);
            setCargando(false);
          } else {
            cargarComoBytes();
          }
        })
        .catch(cargarComoBytes); // sin tamaño fiable, camino de siempre
      return () => {
        cancelado = true;
        transporteActual?.cancelar();
      };
    }

    if (esComic) {
      generacionComicRef.current += 1;
      cacheComicRef.current.clear();
      pidiendoComicRef.current.clear();
      api
        .listarPaginasComic(archivo.ruta_local)
        .then(async (nombres) => {
          if (cancelado) return;
          if (nombres.length === 0) {
            setError("No se encontraron imágenes dentro de este archivo.");
            return;
          }
          setPaginasComic(nombres);
          setNumPaginas(nombres.length);
          if (!archivo.total_paginas) {
            api.establecerTotalPaginas(archivo.archivo_id, nombres.length).catch(() => {});
          }
          // La portada de un cómic es directamente su primera página.
          if (!obra.portada_path && !portadaIntentadaRef.current) {
            portadaIntentadaRef.current = true;
            try {
              const primera = await api.leerPaginaComic(archivo.ruta_local, nombres[0]);
              if (!cancelado) {
                const dataUrl = `data:${mimeDesdeNombre(primera.nombre)};base64,${primera.datos_b64}`;
                api.guardarPortadaGenerada(obra.obra_id, dataUrl).catch(() => {});
              }
            } catch {
              /* sin portada generada: no es crítico */
            }
          }
        })
        .catch((e) => {
          if (!cancelado) setError(String(e));
        })
        .finally(() => {
          if (!cancelado) setCargando(false);
        });
    } else {
      cargarComoBytes();
    }

    return () => {
      cancelado = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [archivo.ruta_local, esComic, archivo.formato]);

  // DOCX -> HTML vía mammoth, una vez que tenemos los bytes.
  useEffect(() => {
    if (!bytes || archivo.formato !== "DOCX") return;
    let cancelado = false;
    mammoth
      .convertToHtml({
        arrayBuffer: bytes.buffer.slice(
          bytes.byteOffset,
          bytes.byteOffset + bytes.byteLength,
        ) as ArrayBuffer,
      })
      .then((res) => {
        // Seguridad: mammoth NO sanea el HTML que genera. Se purifica con
        // DOMPurify (sin scripts, handlers ni protocolos javascript:/data: en
        // enlaces) antes de insertarlo con dangerouslySetInnerHTML.
        if (!cancelado) setHtmlDocx(sanearHtmlDocx(res.value));
      })
      .catch((e) => {
        if (!cancelado) setError(`No se pudo convertir el documento Word: ${e}`);
      });
    return () => {
      cancelado = true;
    };
  }, [bytes, archivo.formato]);

  // TXT -> texto decodificado.
  useEffect(() => {
    if (!bytes || archivo.formato !== "TXT") return;
    setTextoPlano(new TextDecoder("utf-8").decode(bytes));
  }, [bytes, archivo.formato]);

  // XLSX -> workbook parseado. Cada hoja cuenta como una "página" para
  // que el progreso de lectura (y la navegación) reuse exactamente el
  // mismo mecanismo que PDF/cómics.
  useEffect(() => {
    if (!bytes || archivo.formato !== "XLSX") return;
    if (bytes.byteLength > MAX_BYTES_XLSX) {
      setError(
        `La hoja de cálculo pesa ${Math.round(bytes.byteLength / 1048576)} MB y supera el límite del lector integrado (${MAX_BYTES_XLSX / 1048576} MB). Ábrela con una aplicación externa.`,
      );
      return;
    }
    readExcelFile(bytes, { worker: false })
      .then((hojas) => {
        setHojasExcel(hojas);
        const totalHojas = Math.max(1, hojas.length);
        setNumPaginas(totalHojas);
        if (!archivo.total_paginas) {
          api.establecerTotalPaginas(archivo.archivo_id, totalHojas).catch(() => {});
        }
      })
      .catch((e) => {
        setError(`No se pudo leer el archivo de Excel: ${e}`);
      });
  }, [bytes, archivo.formato]);

  // Progreso de lectura para TXT/DOCX: a diferencia de PDF/cómics/XLSX no
  // tienen "páginas" discretas (es un único bloque scrolleable dentro de
  // .lector-contenido), así que el progreso se aproxima por porcentaje de
  // scroll (0-100, tratando total_paginas=100 como "100%"). Si el texto
  // entero entra sin necesitar scroll, se marca terminado apenas se abre
  // en vez de quedar en "No leído" para siempre.
  useEffect(() => {
    const esTexto = archivo.formato === "TXT" && textoPlano !== null;
    const esDocx = archivo.formato === "DOCX" && htmlDocx !== null;
    if (!esTexto && !esDocx) return;
    const contenedor = contenidoRef.current;
    if (!contenedor) return;

    const calcularYGuardar = () => {
      const desplazable = contenedor.scrollHeight - contenedor.clientHeight;
      const porcentaje =
        desplazable <= 0 ? 100 : Math.min(100, Math.round((contenedor.scrollTop / desplazable) * 100));
      // Total y progreso en UNA transacción: evita la carrera que dejaba
      // documentos completos en estado LEYENDO.
      api.registrarProgresoConTotal(archivo.archivo_id, Math.max(1, porcentaje), 100).catch(() => {});
    };

    // Se ejecuta una vez al abrir (cubre el caso "el texto entero ya
    // entra en la pantalla, sin scroll posible") y de ahí en más por
    // cada scroll, con un pequeño debounce para no invocar el backend en
    // cada pixel desplazado.
    calcularYGuardar();
    let timeoutId: number | null = null;
    const onScroll = () => {
      if (timeoutId) window.clearTimeout(timeoutId);
      timeoutId = window.setTimeout(calcularYGuardar, 400);
    };
    contenedor.addEventListener("scroll", onScroll);
    return () => {
      contenedor.removeEventListener("scroll", onScroll);
      if (timeoutId) window.clearTimeout(timeoutId);
    };
  }, [archivo.formato, archivo.archivo_id, archivo.total_paginas, textoPlano, htmlDocx]);

  // EPUB -> render con epub.js dentro del contenedor.
  useEffect(() => {
    if (!bytes || archivo.formato !== "EPUB" || !contenedorEpubRef.current) return;
    setEpubCargando(true);
    let resuelto = false;
    const libro = ePub(
      bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer,
    );
    const rendition = libro.renderTo(contenedorEpubRef.current, {
      width: "100%",
      height: "100%",
      flow: "scrolled-doc",
    });
    renditionRef.current = rendition;

    // Salvavidas: si epub.js se queda colgado con un archivo corrupto (no
    // siempre rechaza la promesa de `display()`), a los 15s se muestra un
    // error en vez de dejar la pantalla en blanco/negro para siempre.
    const timeoutId = window.setTimeout(() => {
      if (!resuelto) {
        setError("El EPUB tardó demasiado en abrirse. Puede estar dañado o tener un formato no estándar.");
        setEpubCargando(false);
      }
    }, 15000);

    rendition
      .display()
      .then(() => {
        resuelto = true;
        window.clearTimeout(timeoutId);
        setEpubCargando(false);
      })
      .catch((e: unknown) => {
        resuelto = true;
        window.clearTimeout(timeoutId);
        setError(`No se pudo abrir el EPUB: ${e}`);
        setEpubCargando(false);
      });
    // Progreso EPUB: epub.js solo conoce porcentajes tras generar las
    // "locations" del libro. Se guarda como 0-100 con total 100 (antes no
    // se fijaba ningún total y el EPUB nunca llegaba a TERMINADO).
    let locationsListas = false;
    libro.ready
      .then(() => libro.locations.generate(1024))
      .then(() => {
        locationsListas = true;
      })
      .catch(() => {
        /* sin locations no hay progreso fiable: se omite sin romper la lectura */
      });
    rendition.on("relocated", (ubicacion: { start: { cfi: string } }) => {
      if (!locationsListas) return;
      const pct = libro.locations.percentageFromCfi(ubicacion.start.cfi);
      if (typeof pct !== "number" || Number.isNaN(pct)) return;
      const progreso = pct >= 0.98 ? 100 : Math.max(1, Math.round(pct * 100));
      api.registrarProgresoConTotal(archivo.archivo_id, progreso, 100).catch(() => {});
    });

    // Portada embebida del EPUB (si el libro la trae): epub.js la expone
    // como un blob URL propio del navegador; hay que convertirla a data
    // URL antes de mandarla al backend porque un blob: URL solo existe
    // en esta sesión de la webview.
    if (!obra.portada_path && !portadaIntentadaRef.current) {
      libro
        .coverUrl()
        .then((url: string | null) => {
          if (!url) return;
          portadaIntentadaRef.current = true;
          return fetch(url)
            .then((r) => r.blob())
            .then(blobADataUrl)
            .then((dataUrl) => api.guardarPortadaGenerada(obra.obra_id, dataUrl));
        })
        .catch(() => {});
    }

    return () => {
      window.clearTimeout(timeoutId);
      rendition.destroy();
      libro.destroy();
      renditionRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [bytes, archivo.formato]);

  // Navegación por página, compartida entre PDF y cómics. Guarda el
  // progreso automáticamente en cada cambio (no hace falta "guardar" a
  // mano: el trigger de SQLite ya marca LEYENDO/TERMINADO según avance).
  const irAPagina = (nuevaPagina: number, total: number) => {
    setPagina(nuevaPagina);
    api.actualizarProgreso(archivo.archivo_id, nuevaPagina).catch(() => {});
    if (!archivo.total_paginas) {
      api.establecerTotalPaginas(archivo.archivo_id, total).catch(() => {});
    }
  };

  const paso = modoLectura === "doble" ? 2 : 1;
  const irSiguiente = () => numPaginas && irAPagina(Math.min(numPaginas, pagina + paso), numPaginas);
  const irAnterior = () => numPaginas && irAPagina(Math.max(1, pagina - paso), numPaginas);

  // Atajos de teclado para pasar página (PDF/cómics).
  useEffect(() => {
    if (!FORMATOS_PAGINADOS.has(archivo.formato) || !numPaginas || modoLectura === "cascada") return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "ArrowRight") irSiguiente();
      if (e.key === "ArrowLeft") irAnterior();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pagina, numPaginas, archivo.formato, modoLectura]);

  // En modo "cascada" no hay botones de página: la página visible se
  // calcula de forma EXACTA a partir del scroll (todas las filas miden
  // `alturaFila`, a diferencia de la aproximación anterior que dividía el
  // alto total entre el número de páginas). El mismo listener sirve para
  // dos cosas: actualizar qué páginas hay que montar (virtualización,
  // sin debounce, con rAF) y guardar el progreso de lectura (con un
  // pequeño debounce para no invocar el backend en cada pixel de scroll).
  useEffect(() => {
    if (modoLectura !== "cascada" || !numPaginas) return;
    const contenedor = contenidoRef.current;
    if (!contenedor) return;
    const alturaFila = alturaPagina + GAP_CASCADA;
    let ticking = false;

    const onScroll = () => {
      if (!ticking) {
        ticking = true;
        requestAnimationFrame(() => {
          setScrollTop(contenedor.scrollTop);
          ticking = false;
        });
      }
      if (scrollTimeoutRef.current) window.clearTimeout(scrollTimeoutRef.current);
      scrollTimeoutRef.current = window.setTimeout(() => {
        const nuevaPagina = Math.min(numPaginas, Math.max(1, Math.floor(contenedor.scrollTop / alturaFila) + 1));
        setPagina((actual) => {
          if (nuevaPagina !== actual) {
            api.actualizarProgreso(archivo.archivo_id, nuevaPagina).catch(() => {});
            return nuevaPagina;
          }
          return actual;
        });
      }, 350);
    };

    onScroll();
    contenedor.addEventListener("scroll", onScroll);
    return () => {
      contenedor.removeEventListener("scroll", onScroll);
      if (scrollTimeoutRef.current) window.clearTimeout(scrollTimeoutRef.current);
    };
  }, [modoLectura, numPaginas, archivo.archivo_id, alturaPagina]);

  // Al entrar en modo cascada, salta el scroll a la página donde te
  // habías quedado en vez de arrancar siempre desde arriba.
  useEffect(() => {
    if (modoLectura !== "cascada") return;
    const contenedor = contenidoRef.current;
    if (!contenedor || !numPaginas) return;
    const alturaFila = alturaPagina + GAP_CASCADA;
    contenedor.scrollTop = (pagina - 1) * alturaFila;
    setScrollTop(contenedor.scrollTop);
    // Solo al cambiar de modo, no en cada cambio de página/zoom.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [modoLectura]);

  // Navegación EPUB: epub.js no tiene "número de página" fijo (depende del
  // tamaño de fuente/ventana), así que se avanza por sección con
  // rendition.next()/prev() en vez de páginas numeradas.
  const epubIrSiguiente = () => renditionRef.current?.next();
  const epubIrAnterior = () => renditionRef.current?.prev();

  useEffect(() => {
    if (archivo.formato !== "EPUB") return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "ArrowRight" || e.key === "PageDown") epubIrSiguiente();
      if (e.key === "ArrowLeft" || e.key === "PageUp") epubIrAnterior();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [archivo.formato]);

  useEffect(() => {
    if (archivo.formato !== "XLSX" || !numPaginas) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "ArrowRight") irSiguiente();
      if (e.key === "ArrowLeft") irAnterior();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [archivo.formato, pagina, numPaginas]);

  const abrirExternamente = () => {
    api.abrirArchivo(archivo.ruta_local).catch((e) => setError(`No se pudo abrir el archivo: ${e}`));
  };

  const titulo = archivo.titulo_capitulo || obra.titulo;

  // react-pdf compara `file` por referencia: un objeto literal `{ data: bytes }`
  // creado en cada render dispara una recarga del documento, pero pdf.js ya
  // transfirió (y "desconectó") el ArrayBuffer al worker en la carga previa,
  // así que la recarga falla con "The object can not be cloned". Memoizado a
  // `bytes`, solo se crea un objeto nuevo cuando el contenido realmente cambia.
  const archivoPdf = useMemo(
    () => (transportePdf ? { range: transportePdf } : bytes ? { data: bytes } : null),
    [transportePdf, bytes],
  );

  const capturarPortadaPdf = () => {
    if (obra.portada_path || portadaIntentadaRef.current) return;
    const canvas = pdfPrimeraPaginaRef.current?.querySelector("canvas");
    if (!canvas) return;
    portadaIntentadaRef.current = true;
    try {
      const dataUrl = (canvas as HTMLCanvasElement).toDataURL("image/jpeg", 0.72);
      api.guardarPortadaGenerada(obra.obra_id, dataUrl).catch(() => {});
    } catch {
      // Si el canvas no se puede leer (p. ej. por CORS en algún recurso
      // embebido del PDF) simplemente no se genera portada; no es crítico.
    }
  };

  // Ajuste automático por defecto: cada "página" ocupa el alto disponible
  // del panel (menos un margen), multiplicado por el zoom manual. Así el
  // documento entra sin tener que desplazar arriba/abajo salvo que el
  // usuario aumente el zoom a propósito.
  const [paginasPdfRotas, setPaginasPdfRotas] = useState<Set<number>>(new Set());

  const renderPaginaPdf = (n: number, estiloExtra?: React.CSSProperties) => (
    <div
      key={n}
      ref={n === 1 ? pdfPrimeraPaginaRef : undefined}
      className="lector-pagina-item"
      style={estiloExtra}
    >
      {paginasPdfRotas.has(n) ? (
        <div
          className="lector-pagina-rota"
          style={{ height: alturaPagina }}
          role="img"
          aria-label={`Página ${n}: no se pudo renderizar (posiblemente dañada)`}
        >
          <p>Página {n} dañada — no se pudo renderizar.</p>
        </div>
      ) : (
        <Page
          pageNumber={n}
          height={alturaPagina}
          renderTextLayer={modoLectura !== "cascada"}
          renderAnnotationLayer={modoLectura !== "cascada"}
          onRenderSuccess={n === 1 ? capturarPortadaPdf : undefined}
          onLoadError={() => setPaginasPdfRotas((actual) => new Set(actual).add(n))}
          onRenderError={() => setPaginasPdfRotas((actual) => new Set(actual).add(n))}
        />
      )}
    </div>
  );

  // Pide una página al backend (si no está ya) y conserva solo las ~16 más
  // cercanas a la que se está pidiendo.
  const pedirPaginaComic = (n: number) => {
    const nombre = paginasComic?.[n - 1];
    if (!nombre || cacheComicRef.current.has(n) || pidiendoComicRef.current.has(n)) return;
    const gen = generacionComicRef.current;
    pidiendoComicRef.current.add(n);
    api
      .leerPaginaComic(archivo.ruta_local, nombre)
      .then((p) => {
        if (gen !== generacionComicRef.current) return;
        const cache = cacheComicRef.current;
        cache.set(n, p.datos_b64);
        while (cache.size > 16) {
          let lejana = -1;
          let dist = -1;
          cache.forEach((_v, k) => {
            if (Math.abs(k - n) > dist) {
              dist = Math.abs(k - n);
              lejana = k;
            }
          });
          cache.delete(lejana);
        }
        setTickComic((t) => t + 1);
        pedirPaginaComic(n + 1); // precarga de la siguiente para que pasar de página sea fluido
      })
      .catch(() => {
        if (gen === generacionComicRef.current) setPaginasComicRotas((a) => new Set(a).add(n));
      })
      .finally(() => pidiendoComicRef.current.delete(n));
  };

  const renderPaginaComic = (n: number, estiloExtra?: React.CSSProperties) => {
    const nombrePagina = paginasComic?.[n - 1];
    if (!nombrePagina) return null;
    const datos = cacheComicRef.current.get(n);
    if (!datos && !paginasComicRotas.has(n)) {
      queueMicrotask(() => pedirPaginaComic(n));
      return (
        <div
          key={n}
          className="lector-pagina-item"
          style={{ height: alturaPagina, ...estiloExtra }}
          role="img"
          aria-label={`Cargando página ${n}`}
        />
      );
    }
    if (paginasComicRotas.has(n)) {
      return (
        <div
          key={n}
          className="lector-pagina-item lector-pagina-rota"
          style={{ height: alturaPagina, ...estiloExtra }}
          role="img"
          aria-label={`Página ${n}: la imagen no se pudo mostrar (archivo dañado)`}
        >
          <p>Página {n} dañada — no se pudo mostrar esta imagen.</p>
        </div>
      );
    }
    const esInteractiva = modoLectura === "pagina";
    return (
      <img
        key={n}
        className="lector-pagina-item"
        src={`data:${mimeDesdeNombre(nombrePagina)};base64,${datos}`}
        alt={`Página ${n} de ${numPaginas}`}
        style={{ height: alturaPagina, ...estiloExtra, cursor: esInteractiva ? "pointer" : undefined }}
        onClick={esInteractiva ? irSiguiente : undefined}
        onError={() => setPaginasComicRotas((actual) => new Set(actual).add(n))}
        // Sin esto, avanzar de página tocando la imagen solo funcionaba con
        // el mouse: un lector de pantalla o alguien navegando por teclado
        // no tenía forma de activar el "click" de avance de página.
        role={esInteractiva ? "button" : undefined}
        tabIndex={esInteractiva ? 0 : undefined}
        onKeyDown={
          esInteractiva
            ? (e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  irSiguiente();
                }
              }
            : undefined
        }
      />
    );
  };

  // En modo doble página siempre se ancla la página izquierda a un número
  // impar (1-2, 3-4, ...) para que las aperturas queden alineadas al
  // cambiar de modo desde una página par.
  const paginaDobleIzq = pagina % 2 === 0 ? Math.max(1, pagina - 1) : pagina;

  const cambiarModo = (modo: ModoLectura) => {
    setModoLectura(modo);
    if (modo === "doble") setPagina((p) => (p % 2 === 0 ? Math.max(1, p - 1) : p));
  };

  // Extrae el texto plano "legible" según el formato, para mandarlo al
  // sanitizador de TTS. PDF/CBZ/CBR trabajan por página; EPUB usa la
  // sección actualmente renderizada; TXT/DOCX no tienen "páginas" en la
  // app, así que se lee el documento completo de una vez.
  const obtenerTextoParaTts = async (): Promise<string> => {
    if (archivo.formato === "PDF") {
      if (!pdfDocRef.current) return "";
      const page = await pdfDocRef.current.getPage(pagina);
      const contenido = await page.getTextContent();
      return contenido.items.map((item: any) => ("str" in item ? item.str : "")).join(" ");
    }
    if (archivo.formato === "EPUB") {
      const contenidos = renditionRef.current?.getContents();
      if (!contenidos) return "";
      const lista = Array.isArray(contenidos) ? contenidos : [contenidos];
      return lista
        .map((c: any) => c?.content?.textContent || c?.document?.body?.textContent || "")
        .join(" ");
    }
    if (archivo.formato === "TXT") return textoPlano ?? "";
    if (archivo.formato === "DOCX") return (htmlDocx ?? "").replace(/<[^>]+>/g, " ");
    return "";
  };

  // Bucle de reproducción: cada vuelta le pide al backend que hable UNA
  // oración y espera (el comando de Rust bloquea hasta que termina de
  // hablar o hasta que detenerTtsNativo la corta). ttsActivoRef.current
  // es lo que permite que pausar/detener corte el bucle entre oraciones
  // sin depender de closures viejas de useState.
  const ttsHablarDesde = async (indiceInicial: number, oraciones: string[]) => {
    let indice = indiceInicial;
    while (indice < oraciones.length && ttsActivoRef.current) {
      setTtsIndice(indice);
      try {
        await api.hablarTtsNativo(oraciones[indice], ttsVelocidadRef.current, ttsIdiomaRef.current);
      } catch (e) {
        if (ttsActivoRef.current) setError(`El motor de voz falló: ${e}`);
        ttsActivoRef.current = false;
        setTtsReproduciendo(false);
        return;
      }
      if (!ttsActivoRef.current) return; // se pausó/detuvo mientras hablaba esta oración
      indice += 1;
    }
    if (!ttsActivoRef.current) return;

    // Continuar automáticamente a la página siguiente (solo PDF: EPUB no
    // tiene un "hay más" confiable sin arriesgar un loop en la última
    // sección, y TXT/DOCX ya se leyeron completos de una sola vez).
    if (archivo.formato === "PDF" && numPaginas && pagina < numPaginas) {
      irAPagina(pagina + 1, numPaginas);
      await cargarYReproducirTts();
      return;
    }
    ttsActivoRef.current = false;
    setTtsReproduciendo(false);
  };

  const cargarYReproducirTts = async () => {
    setTtsCargando(true);
    setError(null);
    try {
      const textoCrudo = await obtenerTextoParaTts();
      if (!textoCrudo.trim()) {
        setError(
          archivo.formato === "PDF"
            ? "Esta página no tiene texto legible (puede ser una imagen escaneada)."
            : "No se encontró texto legible para leer en voz alta aquí."
        );
        setTtsReproduciendo(false);
        return;
      }
      const oraciones = await api.prepararTextoTts(textoCrudo);
      if (oraciones.length === 0) {
        setError("No se encontró texto legible para leer en voz alta aquí.");
        setTtsReproduciendo(false);
        return;
      }
      setTtsOraciones(oraciones);
      setTtsIndice(0);
      setTtsReproduciendo(true);
      ttsActivoRef.current = true;
      ttsHablarDesde(0, oraciones); // sin await: corre en paralelo, la UI sigue respondiendo
    } catch (e) {
      setError(`No se pudo preparar el texto para leer: ${e}`);
      setTtsReproduciendo(false);
    } finally {
      setTtsCargando(false);
    }
  };

  const ttsPlay = () => {
    if (ttsOraciones.length > 0 && !ttsReproduciendo) {
      // Reanuda donde se había pausado en vez de arrancar de cero.
      setTtsReproduciendo(true);
      ttsActivoRef.current = true;
      ttsHablarDesde(ttsIndice, ttsOraciones);
    } else {
      cargarYReproducirTts();
    }
  };

  const ttsPausar = () => {
    ttsActivoRef.current = false;
    setTtsReproduciendo(false);
    api.detenerTtsNativo().catch(() => {});
  };

  const ttsDetener = () => {
    ttsActivoRef.current = false;
    setTtsReproduciendo(false);
    setTtsOraciones([]);
    setTtsIndice(0);
    api.detenerTtsNativo().catch(() => {});
  };

  // Rango de páginas a montar en modo cascada (virtualización): solo las
  // cercanas a lo visible, con un margen (`BUFFER_CASCADA`) para que no se
  // note un parpadeo en blanco al hacer scroll rápido.
  const alturaFilaCascada = alturaPagina + GAP_CASCADA;
  const primerIndiceCascada =
    modoLectura === "cascada" && numPaginas
      ? Math.max(1, Math.floor(scrollTop / alturaFilaCascada) + 1 - BUFFER_CASCADA)
      : 1;
  const ultimoIndiceCascada =
    modoLectura === "cascada" && numPaginas
      ? Math.min(numPaginas, Math.ceil((scrollTop + altoContenido) / alturaFilaCascada) + 1 + BUFFER_CASCADA)
      : 1;

  return (
    <div className="lector-overlay" role="dialog" aria-modal="true" aria-label={`Lector: ${titulo}`}>
      <div className="lector-header">
        <div className="lector-titulos">
          <strong title={obra.titulo}>{obra.titulo}</strong>
          {archivo.titulo_capitulo && <span>{archivo.titulo_capitulo}</span>}
        </div>

        {FORMATOS_PAGINADOS.has(archivo.formato) && numPaginas && modoLectura !== "cascada" && (
          <div className="lector-paginacion">
            <button className="icon-btn" disabled={pagina <= 1} onClick={irAnterior} aria-label="Página anterior">
              <ChevronLeft size={16} />
            </button>
            <span>
              {modoLectura === "doble" && paginaDobleIzq + 1 <= numPaginas
                ? `${paginaDobleIzq}-${paginaDobleIzq + 1}`
                : pagina}{" "}
              / {numPaginas}
            </span>
            <button
              className="icon-btn"
              disabled={pagina >= numPaginas}
              onClick={irSiguiente}
              aria-label="Página siguiente"
            >
              <ChevronRight size={16} />
            </button>
          </div>
        )}

        {FORMATOS_PAGINADOS.has(archivo.formato) && numPaginas && modoLectura === "cascada" && (
          <div className="lector-paginacion">
            <span>
              Página {pagina} / {numPaginas}
            </span>
          </div>
        )}

        {archivo.formato === "EPUB" && !cargando && !error && (
          <div className="lector-paginacion">
            <button className="icon-btn" onClick={epubIrAnterior} aria-label="Sección anterior" title="Anterior (←)">
              <ChevronLeft size={16} />
            </button>
            <span>Usa ← / → para avanzar</span>
            <button className="icon-btn" onClick={epubIrSiguiente} aria-label="Sección siguiente" title="Siguiente (→)">
              <ChevronRight size={16} />
            </button>
          </div>
        )}

        {archivo.formato === "XLSX" && !cargando && !error && hojasExcel && numPaginas && (
          <div className="lector-paginacion">
            <button className="icon-btn" disabled={pagina <= 1} onClick={irAnterior} aria-label="Hoja anterior">
              <ChevronLeft size={16} />
            </button>
            <span>
              Hoja {pagina} / {numPaginas} — {hojasExcel[pagina - 1]?.sheet}
            </span>
            <button
              className="icon-btn"
              disabled={pagina >= numPaginas}
              onClick={irSiguiente}
              aria-label="Hoja siguiente"
            >
              <ChevronRight size={16} />
            </button>
          </div>
        )}

        <div className="lector-acciones-header">
          {FORMATOS_CON_TTS.has(archivo.formato) && ttsDisponible && (
            <button
              className={`icon-btn${ttsVisible ? " icon-btn-activo" : ""}`}
              title="Leer en voz alta"
              aria-label="Leer en voz alta"
              onClick={() => setTtsVisible((v) => !v)}
            >
              <Volume2 size={16} />
            </button>
          )}
          <button
            className="icon-btn"
            title="Abrir con la aplicación externa"
            aria-label="Abrir con la aplicación externa"
            onClick={abrirExternamente}
          >
            <ExternalLink size={16} />
          </button>
          <button className="icon-btn" title="Cerrar lector" aria-label="Cerrar lector" onClick={onCerrar}>
            <X size={18} />
          </button>
        </div>
      </div>

      {FORMATOS_PAGINADOS.has(archivo.formato) && !cargando && !error && (
        <div className="lector-herramientas">
          <div className="segmentado">
            <button
              className={modoLectura === "pagina" ? "activo" : ""}
              onClick={() => cambiarModo("pagina")}
              title="Una página a la vez"
            >
              Página
            </button>
            <button
              className={modoLectura === "doble" ? "activo" : ""}
              onClick={() => cambiarModo("doble")}
              title="Doble página (izquierda a derecha)"
            >
              Doble página
            </button>
            <button
              className={modoLectura === "cascada" ? "activo" : ""}
              onClick={() => cambiarModo("cascada")}
              title="Scroll continuo"
            >
              Cascada
            </button>
          </div>

          <div className="lector-zoom">
            <button className="icon-btn" onClick={() => setZoomPct((z) => Math.max(40, z - 10))} aria-label="Alejar">
              <ZoomOut size={15} />
            </button>
            <span>{zoomPct}%</span>
            <button className="icon-btn" onClick={() => setZoomPct((z) => Math.min(300, z + 10))} aria-label="Acercar">
              <ZoomIn size={15} />
            </button>
            <button
              className="icon-btn"
              onClick={() => setZoomPct(100)}
              aria-label="Ajustar a la ventana"
              title="Ajustar a la ventana"
            >
              <Maximize2 size={15} />
            </button>
          </div>
        </div>
      )}

      {ttsVisible && ttsDisponible && FORMATOS_CON_TTS.has(archivo.formato) && (
        <div className="lector-tts">
          <div className="lector-tts-texto">
            {ttsCargando && (
              <div className="lector-estado">
                <Loader2 size={18} className="girando" />
              </div>
            )}
            {!ttsCargando && ttsOraciones.length === 0 && (
              <p className="panel-vacio">
                Presiona reproducir para escuchar {archivo.formato === "PDF" ? "esta página" : "esto"}.
                {archivo.formato === "PDF" && " Al terminar, sigue automáticamente con la página siguiente."}
              </p>
            )}
            {ttsOraciones.map((o, i) => (
              <span key={i} className={i === ttsIndice ? "tts-oracion-activa" : "tts-oracion"}>
                {o + " "}
              </span>
            ))}
          </div>

          <div className="lector-tts-controles">
            {!ttsReproduciendo ? (
              <button className="btn btn-secundario" onClick={ttsPlay} disabled={ttsCargando}>
                <Play size={14} />
                Reproducir
              </button>
            ) : (
              <button className="btn btn-secundario" onClick={ttsPausar}>
                <Pause size={14} />
                Pausar
              </button>
            )}
            <button className="btn btn-secundario" onClick={ttsDetener} disabled={ttsOraciones.length === 0}>
              <Square size={14} />
              Detener
            </button>
            <div className="segmentado segmentado-chico">
              <button
                className={ttsIdioma === "es" ? "activo" : ""}
                onClick={() => setTtsIdioma("es")}
                title="Leer como español"
              >
                ES
              </button>
              <button
                className={ttsIdioma === "en" ? "activo" : ""}
                onClick={() => setTtsIdioma("en")}
                title="Leer como inglés (para traducciones en inglés)"
              >
                EN
              </button>
            </div>
            <label className="lector-tts-velocidad">
              Velocidad {ttsVelocidad.toFixed(1)}x
              <input
                type="range"
                min={0.5}
                max={2}
                step={0.1}
                value={ttsVelocidad}
                onChange={(e) => setTtsVelocidad(parseFloat(e.target.value))}
              />
            </label>
          </div>
        </div>
      )}

      <div className="lector-contenido" ref={contenidoRef}>
        {cargando && (
          <div className="lector-estado">
            <Loader2 size={22} className="girando" />
            <p>Cargando {titulo}…</p>
          </div>
        )}

        {!cargando && error && (
          <div className="lector-estado">
            <p className="inspector-error">{error}</p>
            <button className="btn btn-secundario" onClick={abrirExternamente}>
              <ExternalLink size={15} />
              Abrir con la aplicación externa
            </button>
          </div>
        )}

        {!cargando && !error && !FORMATOS_CON_LECTOR.has(archivo.formato) && (
          <div className="lector-estado">
            <p>
              El formato <strong>{archivo.formato}</strong> todavía no tiene un lector integrado en la app.
            </p>
            <button className="btn btn-secundario" onClick={abrirExternamente}>
              <ExternalLink size={15} />
              Abrir con la aplicación externa
            </button>
          </div>
        )}

        {!cargando && !error && archivo.formato === "PDF" && archivoPdf && (
          <div className={`lector-pdf lector-paginas-${modoLectura}`}>
            <Document
              file={archivoPdf}
              onLoadSuccess={(pdf) => {
                pdfDocRef.current = pdf as unknown as { getPage: (n: number) => Promise<any> };
                setNumPaginas(pdf.numPages);
                if (!archivo.total_paginas) {
                  api.establecerTotalPaginas(archivo.archivo_id, pdf.numPages).catch(() => {});
                }
              }}
              onLoadError={(e) => {
                if (transportePdf && !fallbackPdfRef.current) {
                  fallbackPdfRef.current = true;
                  transportePdf.cancelar();
                  const rutaActual = archivo.ruta_local;
                  setTransportePdf(null);
                  setCargando(true);
                  api
                    .leerArchivoBytes(rutaActual)
                    .then((b64) => {
                      if (rutaActivaRef.current === rutaActual) {
                        setBytes(base64ABytes(b64));
                      }
                    })
                    .catch(() => {
                      if (rutaActivaRef.current === rutaActual) {
                        setError(`No se pudo abrir el PDF: ${e.message}`);
                      }
                    })
                    .finally(() => {
                      if (rutaActivaRef.current === rutaActual) {
                        setCargando(false);
                      }
                    });
                } else {
                  setError(`No se pudo abrir el PDF: ${e.message}`);
                }
              }}
              loading={
                <div className="lector-estado">
                  <Loader2 size={22} className="girando" />
                </div>
              }
            >
              {modoLectura === "cascada" && numPaginas && (
                <div
                  className="lector-paginas-virtual"
                  style={{ position: "relative", height: numPaginas * alturaFilaCascada - GAP_CASCADA, width: "100%" }}
                >
                  {Array.from(
                    { length: ultimoIndiceCascada - primerIndiceCascada + 1 },
                    (_, k) => primerIndiceCascada + k
                  ).map((n) =>
                    renderPaginaPdf(n, {
                      position: "absolute",
                      top: (n - 1) * alturaFilaCascada,
                      left: 0,
                      right: 0,
                      display: "flex",
                      justifyContent: "center",
                    })
                  )}
                </div>
              )}
              {modoLectura === "pagina" && renderPaginaPdf(pagina)}
              {modoLectura === "doble" && (
                <>
                  {renderPaginaPdf(paginaDobleIzq)}
                  {numPaginas && paginaDobleIzq + 1 <= numPaginas && renderPaginaPdf(paginaDobleIzq + 1)}
                </>
              )}
            </Document>
          </div>
        )}

        {!cargando && !error && esComic && paginasComic && (
          <div className={`lector-comic lector-paginas-${modoLectura}`}>
            {modoLectura === "cascada" && numPaginas && (
              <div
                className="lector-paginas-virtual"
                style={{ position: "relative", height: numPaginas * alturaFilaCascada - GAP_CASCADA, width: "100%" }}
              >
                {Array.from(
                  { length: ultimoIndiceCascada - primerIndiceCascada + 1 },
                  (_, k) => primerIndiceCascada + k
                ).map((n) =>
                  renderPaginaComic(n, {
                    position: "absolute",
                    top: (n - 1) * alturaFilaCascada,
                    left: "50%",
                    transform: "translateX(-50%)",
                  })
                )}
              </div>
            )}
            {modoLectura === "pagina" && renderPaginaComic(pagina)}
            {modoLectura === "doble" && (
              <>
                {renderPaginaComic(paginaDobleIzq)}
                {numPaginas && paginaDobleIzq + 1 <= numPaginas && renderPaginaComic(paginaDobleIzq + 1)}
              </>
            )}
          </div>
        )}

        {!cargando && !error && bytes && archivo.formato === "EPUB" && (
          <div className="lector-epub-contenedor">
            {epubCargando && (
              <div className="lector-estado lector-estado-superpuesto" role="status" aria-live="polite">
                <Loader2 size={22} className="girando" />
                <p>Abriendo {titulo}…</p>
              </div>
            )}
            <div className="lector-epub" ref={contenedorEpubRef} />
          </div>
        )}

        {!cargando && !error && archivo.formato === "DOCX" && (
          <div className="lector-docx">
            {htmlDocx ? (
              <div
                className="lector-docx-contenido"
                // Contenido ya saneado por sanearHtmlDocx().
                dangerouslySetInnerHTML={{ __html: htmlDocx }}
                // Los enlaces del documento nunca navegan la WebView.
                onClick={(e) => {
                  if ((e.target as HTMLElement).closest("a")) e.preventDefault();
                }}
              />
            ) : (
              <div className="lector-estado">
                <Loader2 size={22} className="girando" />
              </div>
            )}
          </div>
        )}

        {!cargando && !error && archivo.formato === "TXT" && (
          <div className="lector-txt">
            <pre>{textoPlano}</pre>
          </div>
        )}

        {!cargando && !error && archivo.formato === "XLSX" && (
          <div className="lector-xlsx">
            {hojasExcel ? (
              (() => {
                const filas = (hojasExcel[pagina - 1]?.data ?? []).filter(
                  (fila) => fila.some((c) => c !== null && c !== undefined && c !== ""),
                );
                if (filas.length === 0) {
                  return <p className="panel-vacio">Esta hoja está vacía.</p>;
                }
                return (
                  <table className="tabla-xlsx">
                    <tbody>
                      {filas.map((fila, i) => (
                        <tr key={i}>
                          {fila.map((celda, j) => (
                            <td key={j}>{celda === null || celda === undefined ? "" : String(celda)}</td>
                          ))}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                );
              })()
            ) : (
              <div className="lector-estado">
                <Loader2 size={22} className="girando" />
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
};

export default Lector;
