import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [react(), tailwindcss()],
  // Preact, not React: the same components, a smaller payload and no WASM.
  // `react` / `react-dom` resolve to Preact's compatibility layer.
  build: {
    rollupOptions: {
      input: {
        main: "index.html",
        preview: "preview.html",
      },
    },
  },
  resolve: {
    // `BUILD_REACT=1` builds the same source on React instead of Preact, for
    // a side-by-side comparison of the two runtimes.
    alias: process.env.BUILD_REACT === "1" ? [] : [
      { find: /^react-dom\/client$/, replacement: "preact/compat/client" },
      { find: /^react-dom\/test-utils$/, replacement: "preact/test-utils" },
      { find: /^react-dom$/, replacement: "preact/compat" },
      { find: /^react$/, replacement: "preact/compat" },
      { find: /^react\/jsx-runtime$/, replacement: "preact/jsx-runtime" },
      { find: /^react\/jsx-dev-runtime$/, replacement: "preact/jsx-dev-runtime" },
    ],
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? { protocol: "ws", host, port: 1421 }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**", "**/audio-capture/**"],
    },
  },
});
