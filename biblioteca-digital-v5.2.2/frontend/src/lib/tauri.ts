import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";

export interface ArchivoNodo {
  archivo_id: number;
  titulo_capitulo: string | null;
  numero_volumen: number | null;
  numero_capitulo: number | null;
  ruta_local: string;
  formato: string;
  estado_lectura: "NO_LEIDO" | "LEYENDO" | "TERMINADO";
  progreso_pagina: number;
  total_paginas: number;
  fecha_publicacion: string | null;
}

export interface EtiquetaObra {
  id: number;
  nombre: string;
}

export interface ObraNodo {
  obra_id: number;
  titulo: string;
  titulo_original: string | null;
  tipo: string;
  estado_publicacion: string;
  sinopsis: string | null;
  fecha_inicio: string | null;
  portada_path: string | null;
  autor_nombre: string;
  etiquetas: EtiquetaObra[];
  archivos: ArchivoNodo[];
}

export interface Etiqueta {
  id: number;
  nombre: string;
  total_obras: number;
}

export interface AutorNodo {
  autor_id: number;
  autor_nombre: string;
  obras: ObraNodo[];
}

export interface ResultadoEscaneo {
  archivos_nuevos: number;
  archivos_omitidos: number;
  obras_creadas: number;
  autores_creados: number;
}

export interface MetadatosObra {
  titulo: string;
  titulo_original: string | null;
  autores: string[];
  sinopsis: string | null;
  estado: string;
  fecha_inicio: string | null;
  portada_url: string | null;
  id_externo: string;
  proveedor: string;
}

export interface InfoApp {
  version: string;
  ruta_base_datos: string;
  extensiones_soportadas: string[];
  carpetas_vigiladas: { ruta_absoluta: string; sync_activo: boolean; reorganizar_automatico: boolean }[];
}

export interface ConfigSyncProgreso {
  carpeta: string | null;
  dispositivo_id: string;
}

export interface ResultadoSyncProgreso {
  dispositivos_leidos: number;
  entradas_vistas: number;
  aplicadas: number;
  sin_archivo_local: number;
}

export interface PaginaComic {
  nombre: string;
  datos_b64: string;
}

export interface MetadatosManual {
  titulo: string;
  titulo_original: string | null;
  autor_nombre: string | null;
  sinopsis: string | null;
  estado: string;
  fecha_inicio: string | null;
}

export interface CambioPlanificado {
  archivo_id: number;
  ruta_actual: string;
  ruta_nueva: string;
  omitido: boolean;
  motivo_omitido: string | null;
}

export interface ResultadoReorganizacion {
  movidos: number;
  omitidos: number;
  errores: string[];
  cancelado: boolean;
}

export type EstadoJob = "PENDIENTE" | "EN_PROGRESO" | "COMPLETADO" | "FALLIDO" | "CANCELADO";

export interface Trabajo {
  id: number;
  tipo: string;
  estado: EstadoJob;
  porcentaje: number;
  mensaje: string | null;
  creado_en: string;
  actualizado_en: string;
  cancelable: boolean;
}

export interface ArchivoProblema {
  archivo_id: number;
  ruta: string;
  titulo: string | null;
  estado: "Ok" | "Faltante" | "Modificado" | "NoEsArchivo";
}

export interface InformeIntegridad {
  total: number;
  correctos: number;
  problemas: ArchivoProblema[];
}

export interface EntradaPapelera {
  id: number;
  ruta_original: string;
  titulo: string | null;
  eliminado_en: string;
}

export interface BusquedaMetadatos {
  resultados: MetadatosObra[];
  errores: string[];
  total_proveedores: number;
}

export interface ChatsTelegram {
  autorizados: number[];
  ultimo_rechazado: number | null;
}

export interface InfoTelegram {
  conectado: boolean;
  bot_username: string | null;
}

// Elige qué archivo abrir cuando una obra tiene varios capítulos/archivos:
// continúa el que está en curso, si no hay ninguno toma el primero sin
// leer, y en último caso el primero de la lista. Compartido entre el
// Inspector (botón "Leer ahora") y el grid central (doble clic).
export function archivoParaAbrir(obra: ObraNodo): ArchivoNodo | null {
  if (obra.archivos.length === 0) return null;
  return (
    obra.archivos.find((a) => a.estado_lectura === "LEYENDO") ??
    obra.archivos.find((a) => a.estado_lectura === "NO_LEIDO") ??
    obra.archivos[0]
  );
}

export const api = {
  obtenerArbol: async (): Promise<AutorNodo[]> =>
    JSON.parse(await invoke<string>("obtener_arbol")),

  progresoBiblioteca: () => invoke<{ obra_id: number; titulo: string; porcentaje: number }[]>(
    "progreso_biblioteca"
  ),

  buscar: (termino: string) =>
    invoke<[string, number, string][]>("buscar", { termino }),

  actualizarProgreso: (archivoId: number, paginaActual: number) =>
    invoke<void>("actualizar_progreso", { archivoId, paginaActual }),

  registrarProgresoConTotal: (archivoId: number, paginaActual: number, totalPaginas: number) =>
    invoke<void>("registrar_progreso_con_total", { archivoId, paginaActual, totalPaginas }),

  establecerTotalPaginas: (archivoId: number, totalPaginas: number) =>
    invoke<void>("establecer_total_paginas", { archivoId, totalPaginas }),

  buscarMetadatosExternos: (titulo: string) =>
    invoke<BusquedaMetadatos>("buscar_metadatos_externos", { titulo }),

  aplicarMetadatosObra: (obraId: number, metadatos: MetadatosObra) =>
    invoke<void>("aplicar_metadatos_obra", { obraId, metadatos }),

  // Abre un archivo con el visor/aplicación predeterminada del sistema.
  // Se usa como fallback desde Lector.tsx (botón "abrir con la app
  // externa") y para formatos sin lector integrado (CBZ/CBR/MOBI/AZW3).
  abrirArchivo: (rutaLocal: string) => invoke<void>("abrir_archivo", { ruta: rutaLocal }),
  abrirEnlaceExterno: (url: string) => {
    // Solo http(s): nunca file:, javascript: ni esquemas propios del sistema.
    if (!/^https?:\/\//i.test(url)) return Promise.reject(new Error("Enlace no permitido"));
    return openUrl(url);
  },

  // Revela el archivo en el explorador de archivos del sistema (Finder/
  // Explorer/Nautilus, según el SO), seleccionándolo.
  revelarEnExplorador: (rutaLocal: string) => invoke<void>("revelar_archivo", { ruta: rutaLocal }),

  prepararTextoTts: (textoCrudo: string) =>
    invoke<string[]>("preparar_texto_tts", { textoCrudo }),

  exportarBiblioteca: (idsSeleccionados: number[] | null, destino: string) =>
    invoke<void>("exportar_biblioteca", { idsSeleccionados, destino }),

  importarBiblioteca: (zipOrigen: string, carpetaDestino: string) =>
    invoke<{
      archivos_nuevos: number;
      archivos_actualizados: number;
      obras_mapeadas: number;
      autores_mapeados: number;
      errores: string[];
    }>(
      "importar_biblioteca",
      { zipOrigen, carpetaDestino }
    ),

  // Handlers del botón "+ Añadir archivos/carpetas": escanean lo elegido
  // por el usuario e indexan todo lo soportado (ver src-tauri/importer/escaneo.rs).
  anadirCarpeta: (carpeta: string) =>
    invoke<ResultadoEscaneo>("anadir_carpeta", { carpeta }),

  anadirArchivos: (rutas: string[]) =>
    invoke<ResultadoEscaneo>("anadir_archivos", { rutas }),

  obtenerInfoApp: () => invoke<InfoApp>("obtener_info_app"),

  // Devuelve el contenido del archivo codificado en base64 (ver Lector.tsx).
  tamanoArchivo: (ruta: string) => invoke<number>("tamano_archivo", { ruta }),
  leerRangoArchivo: (ruta: string, inicio: number, longitud: number) =>
    invoke<string>("leer_rango_archivo", { ruta, inicio, longitud }),
  leerArchivoBytes: (ruta: string) => invoke<string>("leer_archivo_bytes", { ruta }),

  // Extrae las páginas (imágenes) de un CBZ/CBR para el lector de cómics.
  listarPaginasComic: (ruta: string) => invoke<string[]>("listar_paginas_comic", { ruta }),
  leerPaginaComic: (ruta: string, nombre: string) =>
    invoke<PaginaComic>("leer_pagina_comic", { ruta, nombre }),
  leerPaginasComic: (ruta: string) => invoke<PaginaComic[]>("leer_paginas_comic", { ruta }),

  // Elimina un archivo/capítulo de la biblioteca. `borrarDelDisco` es
  // opt-in explícito (el usuario lo confirma en el diálogo del Inspector).
  listarTrabajos: () => invoke<Trabajo[]>("listar_trabajos"),
  cancelarTrabajo: (id: number) => invoke<boolean>("cancelar_trabajo", { id }),
  verificarIntegridad: (profundo: boolean) =>
    invoke<InformeIntegridad>("verificar_integridad", { profundo }),
  relocalizarFaltantes: () => invoke<number>("relocalizar_faltantes"),
  listarPapelera: () => invoke<EntradaPapelera[]>("listar_papelera"),
  restaurarDePapelera: (id: number) => invoke<void>("restaurar_de_papelera", { id }),
  vaciarPapelera: (id: number | null) => invoke<number>("vaciar_papelera", { id }),
  eliminarArchivo: (archivoId: number, borrarDelDisco: boolean) =>
    invoke<void>("eliminar_archivo", { archivoId, borrarDelDisco }),

  // Elimina una obra completa junto con todos sus archivos indexados.
  eliminarObra: (obraId: number, borrarDelDisco: boolean) =>
    invoke<void>("eliminar_obra", { obraId, borrarDelDisco }),

  // Guarda una portada generada localmente (primera página/imagen de
  // portada del propio archivo). No pisa una portada ya existente.
  guardarPortadaGenerada: (obraId: number, dataUrl: string) =>
    invoke<void>("guardar_portada_generada", { obraId, dataUrl }),

  // Edición manual de metadatos cuando "Actualizar de Internet" no
  // encuentra coincidencias.
  actualizarMetadatosManual: (obraId: number, datos: MetadatosManual) =>
    invoke<void>("actualizar_metadatos_manual", { obraId, datos }),

  // Etiquetas/géneros: se reutilizan por nombre (insensible a mayúsculas)
  // en vez de crear una nueva cada vez.
  listarEtiquetas: () => invoke<Etiqueta[]>("listar_etiquetas"),
  asignarEtiqueta: (obraId: number, nombre: string) =>
    invoke<Etiqueta>("asignar_etiqueta", { obraId, nombre }),
  quitarEtiqueta: (obraId: number, etiquetaId: number) =>
    invoke<void>("quitar_etiqueta", { obraId, etiquetaId }),

  actualizarSyncCarpeta: (ruta: string, activo: boolean) =>
    invoke<void>("actualizar_sync_carpeta", { ruta, activo }),
  actualizarReorganizarAutomatico: (ruta: string, activo: boolean) =>
    invoke<void>("actualizar_reorganizar_automatico", { ruta, activo }),
  obtenerConfigSync: () => invoke<ConfigSyncProgreso>("obtener_config_sync"),
  configurarCarpetaSync: (carpeta: string) => invoke<void>("configurar_carpeta_sync", { carpeta }),
  sincronizarProgreso: () => invoke<ResultadoSyncProgreso>("sincronizar_progreso"),

  previsualizarReorganizacion: (carpetaBase: string, plantilla: string) =>
    invoke<CambioPlanificado[]>("previsualizar_reorganizacion", { carpetaBase, plantilla }),

  aplicarReorganizacion: (carpetaBase: string, plantilla: string) =>
    invoke<ResultadoReorganizacion>("aplicar_reorganizacion", { carpetaBase, plantilla }),

  // Motor de voz nativo del sistema operativo: se usa como respaldo
  // cuando la Web Speech API del WebView no está disponible (WebKitGTK
  // en Linux, típicamente).
  ttsNativoDisponible: () => invoke<boolean>("tts_nativo_disponible"),
  hablarTtsNativo: (texto: string, velocidad: number, idioma: "es" | "en") =>
    invoke<void>("hablar_tts_nativo", { texto, velocidad, idioma }),
  detenerTtsNativo: () => invoke<void>("detener_tts_nativo"),

  // Modelo de voz neuronal Piper (opcional): si el usuario instala el
  // binario y descarga un modelo .onnx, se usa en vez de espeak/pico2wave
  // para una voz notablemente menos robótica.
  obtenerModeloPiper: () => invoke<string | null>("obtener_modelo_piper"),
  establecerModeloPiper: (ruta: string | null) =>
    invoke<void>("establecer_modelo_piper", { ruta }),
  // Descarga una voz en español (MIT, ~60MB) desde el repositorio oficial
  // de modelos de Piper y la deja configurada sola. Requiere que el
  // binario `piper` ya esté instalado (esto solo resuelve el modelo).
  descargarVozPiper: () => invoke<string>("descargar_voz_piper"),

  // Telegram: conecta un bot propio (no la cuenta personal) para que los
  // documentos que le lleguen se descarguen e indexen solos.
  telegramConectar: (token: string) => invoke<InfoTelegram>("telegram_conectar", { token }),
  telegramEstado: () => invoke<InfoTelegram>("telegram_estado"),
  telegramChatsInfo: () => invoke<ChatsTelegram>("telegram_chats_info"),
  telegramAutorizarChat: (chatId: number) => invoke<ChatsTelegram>("telegram_autorizar_chat", { chatId }),
  telegramRevocarChat: (chatId: number) => invoke<ChatsTelegram>("telegram_revocar_chat", { chatId }),
  telegramDesconectar: () => invoke<void>("telegram_desconectar"),
};

/**
 * Resuelve `obra.portada_path` a algo que un <img src> pueda cargar.
 * Puede ser tres cosas distintas según de dónde salió la portada:
 * - Una data URL (`data:image/...;base64,...`) — portadas generadas
 *   ANTES de este fix, que quedaron guardadas así en la base de datos
 *   (se mantiene esta rama por compatibilidad con lo ya guardado, no
 *   porque se sigan generando así).
 * - Una URL externa (`https://...`) — portada aplicada desde un
 *   proveedor de metadatos (MangaDex/AniList/Google Books/etc).
 * - Una ruta de archivo local (`/home/.../portadas/12.jpg`) — portadas
 *   generadas ahora, que viven como archivo físico y necesitan pasar por
 *   `convertFileSrc` para que el WebView pueda cargarlas.
 */
export function resolverPortada(portadaPath: string | null): string | undefined {
  if (!portadaPath) return undefined;
  if (portadaPath.startsWith("data:") || portadaPath.startsWith("http://") || portadaPath.startsWith("https://")) {
    return portadaPath;
  }
  return convertFileSrc(portadaPath);
}
