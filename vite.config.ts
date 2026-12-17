import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Tauri espera el servidor de desarrollo en el puerto fijo 1420 (ver src-tauri/tauri.conf.json).
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
});
