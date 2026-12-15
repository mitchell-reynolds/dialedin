import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// In the desktop app the UI talks to Rust over Tauri IPC. In a plain browser
// it talks to `dialedin-devserver` instead, proxied here during development.
const devserver = "http://127.0.0.1:4747";

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    proxy: { "/rpc": devserver, "/events": devserver },
  },
  build: { target: "es2022", chunkSizeWarningLimit: 900 },
});
