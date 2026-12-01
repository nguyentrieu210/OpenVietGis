import {defineConfig} from "vite";

// A local-only dev host. No production API or credentials are embedded.
export default defineConfig({
  base: "./",
  server: {
    host: "127.0.0.1",
    port: 8080,
    strictPort: true,
    proxy: {"/api": {target: "http://127.0.0.1:8000", changeOrigin: false}},
  },
  preview: {host: "127.0.0.1", port: 8080, strictPort: true},
});
