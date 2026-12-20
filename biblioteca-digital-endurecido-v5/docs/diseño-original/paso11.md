Describe cómo integrar un visor web para archivos EPUB y PDF dentro del software conservando el punto exacto de lectura.

La integración de un visor web integrado para **EPUB** y **PDF** requiere abordar dos dinámicas de maquetación distintas: los archivos **PDF** tienen una maquetación fija (páginas absolutas), mientras que los archivos **EPUB** tienen una maquetación fluida y reajustable (*reflowable*), donde el número de páginas varía según el tamaño de la ventana y la fuente.

---

### 1. Librerías Clave Recomendadas

* **Para EPUB:** [`epub.js`](https://github.com/futurepress/epub.js/) (Soporta navegación por CFI, temas de lectura, búsqueda interna y cálculo de locaciones).
* **Para PDF:** [`pdf.js`](https://mozilla.github.io/pdf.js/) o su envoltura para React [`react-pdf`](https://github.com/wojtekmaj/react-pdf) / Vue [`vue-pdf-embed`](https://www.google.com/search?q=https://github.com/mickael-kerjean/vue-pdf-embed).

---

### 2. Estrategia de Guardado del Punto de Lectura

Para sincronizar el progreso con la base de datos SQLite descrita en el DDL (`progreso_pagina`, `total_paginas`, `ultimo_acceso`):

| Formato | Unidad de Posición | Cómo se calcula y guarda |
| --- | --- | --- |
| **PDF** | **Número de Página (`INTEGER`)** | Se guarda directamente el número de página actual ($1 \dots N$). |
| **EPUB** | **CFI (Canonical Fragment Identifier)** + **Porcentaje** | El EPUB no tiene páginas fijas. Se guarda el string **CFI** (ej: `epubcfi(/6/4[chap02]!/4/2/10)`) para restaurar la posición exacta, y se calcula la equivalencia en página o porcentaje para la barra de progreso. |

---

### 3. Implementación en Frontend (Ejemplo React / TypeScript)

#### A. Componente Visor de EPUB (`EpubReader.tsx`)

```tsx
import React, { useEffect, useRef, useState } from 'react';
import ePub, { Book, Rendition } from 'epubjs';

interface EpubReaderProps {
  archivoId: number;
  rutaLocalFile: string; // Ruta procesada por protocolo local (asset:// o tauri://)
  cfiInicial?: string;
  onProgresoChange: (archivoId: number, progresoPagina: number, totalPaginas: number, cfiActual: str) => void;
}

export const EpubReader: React.FC<EpubReaderProps> = ({
  archivoId,
  rutaLocalFile,
  cfiInicial,
  onProgresoChange
}) => {
  const viewerRef = useRef<HTMLDivElement>(null);
  const bookRef = useRef<Book | null>(null);
  const renditionRef = useRef<Rendition | null>(null);
  const [cargando, setCargando] = useState(true);

  useEffect(() => {
    if (!viewerRef.current) return;

    // 1. Cargar el libro y renderizarlo en el contenedor DOM
    const book = ePub(rutaLocalFile);
    bookRef.current = book;

    const rendition = book.renderTo(viewerRef.current, {
      width: '100%',
      height: '100%',
      spread: 'always'
    });
    renditionRef.current = rendition;

    // 2. Generar mapa de locaciones en segundo plano para calcular progreso %
    book.ready.then(() => {
      return book.locations.generate(1024); // Segmentos de 1KB
    }).then(() => {
      setCargando(false);
      // Restaurar posición guardada previa
      if (cfiInicial) {
        rendition.display(cfiInicial);
      } else {
        rendition.display();
      }
    });

    // 3. Capturar el evento de cambio de página/desplazamiento (Relocation)
    let timeoutDebounce: NodeJS.Timeout;

    rendition.on('relocated', (location: any) => {
      if (!book.locations) return;

      const cfiActual = location.start.cfi;
      const porcentaje = book.locations.percentageFromCfi(cfiActual);
      const totalPaginas = book.locations.total;
      const paginaCalculada = Math.floor(porcentaje * totalPaginas);

      // Debounce de 1 segundo para evitar saturar la base de datos con IPC al pasar páginas rápido
      clearTimeout(timeoutDebounce);
      timeoutDebounce = setTimeout(() => {
        onProgresoChange(archivoId, paginaCalculada, totalPaginas, cfiActual);
      }, 1000);
    });

    return () => {
      book.destroy();
    };
  }, [rutaLocalFile]);

  return (
    <div style={{ width: '100%', height: '100vh', position: 'relative' }}>
      {cargando && <div>Cargando EPUB y calculando páginas...</div>}
      <div ref={viewerRef} style={{ width: '100%', height: '100%' }} />

      {/* Botones de navegación manual */}
      <button
        style={{ position: 'absolute', left: 10, top: '50%' }}
        onClick={() => renditionRef.current?.prev()}
      >
        ◀
      </button>
      <button
        style={{ position: 'absolute', right: 10, top: '50%' }}
        onClick={() => renditionRef.current?.next()}
      >
        ▶
      </button>
    </div>
  );
};

```

---

#### B. Componente Visor de PDF (`PdfReader.tsx`)

```tsx
import React, { useState } from 'react';
import { Document, Page, pdfjs } from 'react-pdf';

// Configurar Worker de PDF.js
pdfjs.GlobalWorkerOptions.workerSrc = `//unpkg.com/pdfjs-dist@${pdfjs.version}/build/pdf.worker.min.js`;

interface PdfReaderProps {
  archivoId: number;
  rutaLocalFile: string;
  paginaInicial?: number;
  onProgresoChange: (archivoId: number, paginaActual: number, totalPaginas: number) => void;
}

export const PdfReader: React.FC<PdfReaderProps> = ({
  archivoId,
  rutaLocalFile,
  paginaInicial = 1,
  onProgresoChange
}) => {
  const [numPages, setNumPages] = useState<number>(0);
  const [pageNumber, setPageNumber] = useState<number>(paginaInicial);

  const onDocumentLoadSuccess = ({ numPages }: { numPages: number }) => {
    setNumPages(numPages);
    // Ajustar si la página inicial excedía el rango
    const pagInicialValida = Math.min(paginaInicial, numPages);
    setPageNumber(pagInicialValida);
  };

  const cambiarPagina = (nuevaPagina: number) => {
    if (nuevaPagina >= 1 && nuevaPagina <= numPages) {
      setPageNumber(nuevaPagina);
      // Notificar al backend sobre el cambio
      onProgresoChange(archivoId, nuevaPagina, numPages);
    }
  };

  return (
    <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'center' }}>
      <Document file={rutaLocalFile} onLoadSuccess={onDocumentLoadSuccess}>
        <Page pageNumber={pageNumber} renderTextLayer={true} renderAnnotationLayer={true} />
      </Document>

      {/* Barra Flotante de Control de Lectura */}
      <div style={{ position: 'fixed', bottom: 20, background: '#222', color: '#fff', padding: '10px 20px', borderRadius: 8 }}>
        <button onClick={() => cambiarPagina(pageNumber - 1)} disabled={pageNumber <= 1}>
          Anterior
        </button>
        <span style={{ margin: '0 15px' }}>
          Página {pageNumber} de {numPages}
        </span>
        <button onClick={() => cambiarPagina(pageNumber + 1)} disabled={pageNumber >= numPages}>
          Siguiente
        </button>
      </div>
    </div>
  );
};

```

---

### 4. Flujo de Sincronización con el Backend y SQLite

1. **Apertura del Visor:**
When the user opens a file from the UI, the frontend calls the backend SQLite via IPC:
```sql
SELECT id, ruta_local, progreso_pagina, total_paginas, formato
FROM archivos WHERE id = :id;

```


2. **Inyección de la Posición Guardada:**
* Si es **PDF**: Pasa `progreso_pagina` a la prop `paginaInicial` del componente `PdfReader`.
* Si es **EPUB**: Si se guardó una locación CFI (puede almacenarse en la tabla o extraerse), se pasa a `rendition.display(cfi)`.


3. **Guardado en Tiempo Real (Debounced IPC):**
Al cambiar de página, el frontend dispara una función que ejecuta en SQLite:
```sql
UPDATE archivos
SET
    progreso_pagina = :progreso_pagina,
    total_paginas = :total_paginas,
    ultimo_acceso = CURRENT_TIMESTAMP
WHERE id = :archivo_id;

```


*Gracias a los **triggers de SQLite** definidos anteriormente, si `progreso_pagina == total_paginas`, la columna `estado_lectura` cambiará automáticamente a `'TERMINADO'`.*
