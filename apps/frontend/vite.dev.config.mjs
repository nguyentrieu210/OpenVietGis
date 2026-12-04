import {fileURLToPath} from "node:url";
import {defineConfig, searchForWorkspaceRoot} from "vite";
import react from "@vitejs/plugin-react";

const root = fileURLToPath(new URL(".", import.meta.url));
const workspace = searchForWorkspaceRoot(root);

export default defineConfig({
  root,
  base: "/__ovg_dev/",
  plugins: [react()],
  cacheDir: process.env.OVG_DEV_CACHE || "node_modules/.vite",
  server: {
    host: "127.0.0.1",
    port: 18584,
    strictPort: true,
    allowedHosts: ["openvietgis.cloud"],
    ws: {protocol: "wss", host: "openvietgis.cloud", clientPort: 443, path: "__ovg_hmr"},
    fs: {
      allow: [workspace, process.env.OVG_DEV_CACHE || root],
      deny: [".env", ".env.*", "*.{pem,crt,key,p12,pfx}", "**/.git/**", "**/.ssh/**", "**/.npmrc", "**/.codex/**", "**/secrets/**", "**/fixture.tmp"]
    }
  }
});
