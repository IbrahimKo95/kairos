import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Servi par Tauri : port fixe, pas d'effacement de la console (erreurs Rust visibles).
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: "127.0.0.1" },
  build: { target: "chrome120", outDir: "dist" },
});
