// Kilat Remote: the phone web app (remote/). The desktop's remote server
// serves dist/remote, and the native app (remote/src-tauri) packages it.
import { defineConfig } from "vite";
import { svelte, vitePreprocess } from "@sveltejs/vite-plugin-svelte";
import { fileURLToPath } from "node:url";

const repo = fileURLToPath(new URL(".", import.meta.url));
// `tauri android|ios dev` sets this to the computer's LAN address
const devHost = process.env.TAURI_DEV_HOST;
// where `pnpm dev:remote` forwards /ws: the desktop server or remote/dev/mock-server.mjs
const backend = process.env.KILAT_REMOTE_BACKEND ?? "127.0.0.1:47420";

export default defineConfig({
  root: "remote",
  base: "./",
  plugins: [svelte({ configFile: false, preprocess: vitePreprocess() })],
  clearScreen: false,
  server: {
    port: 1421,
    strictPort: true,
    host: devHost || false,
    hmr: devHost ? { protocol: "ws", host: devHost, port: 1431 } : undefined,
    fs: { allow: [repo] },
    watch: { ignored: ["**/src-tauri/**"] },
    proxy: {
      "/ws": { target: `ws://${backend}`, ws: true },
      "/kilat.json": { target: `http://${backend}` },
    },
  },
  build: {
    outDir: "../dist/remote",
    emptyOutDir: true,
    target: "es2022",
    chunkSizeWarningLimit: 1500,
  },
});
