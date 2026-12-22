import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// https://tauri.app/develop/#vite
export default defineConfig({
  plugins: [react()],

  // Tauri espera un puerto fijo y predecible para el servidor de desarrollo.
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: {
      // Ignora la carpeta de Rust para no disparar reloads en cada cargo build.
      ignored: ["**/src-tauri/**"],
    },
  },
  build: {
    outDir: "dist",
    rollupOptions: {
      output: {
        manualChunks: {
          pdf: ["react-pdf", "pdfjs-dist"],
          epub: ["epubjs"],
          office: ["mammoth", "read-excel-file/universal-single-thread", "dompurify"],
          vendor: ["react", "react-dom", "lucide-react"],
        },
      },
    },
  },
});
