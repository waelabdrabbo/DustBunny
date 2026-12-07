import { defineConfig, type Plugin } from "vite";
import { fileURLToPath, URL } from "node:url";
import react from "@vitejs/plugin-react";

const host = process.env.TAURI_DEV_HOST;

const woff2Only: Plugin = {
  name: "woff2-only",
  enforce: "pre",
  transform(code, id) {
    if (!id.includes("@fontsource") || !id.endsWith(".css")) return null;
    const next = code.replace(
      /,\s*url\([^)]*\.woff\)\s*format\(['"]woff['"]\)/g,
      "",
    );
    return next === code ? null : next;
  },
};

export default defineConfig({
  plugins: [react(), woff2Only],
  resolve: {
    alias: {
      "@": fileURLToPath(new URL("./src", import.meta.url)),
    },
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || "127.0.0.1",
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**", "**/target/**"],
    },
  },
  envPrefix: ["VITE_", "TAURI_ENV_*"],
  build: {
    target: ["safari16", "chrome110", "firefox115"],
    sourcemap: false,
    rollupOptions: {
      input: {
        main: fileURLToPath(new URL("./index.html", import.meta.url)),
        "quick-search": fileURLToPath(
          new URL("./quick-search.html", import.meta.url),
        ),
      },
      output: {
        manualChunks(id) {
          if (id.includes("node_modules/@radix-ui")) return "radix";
          if (id.includes("node_modules/d3-hierarchy")) return "charts";
          return undefined;
        },
      },
    },
  },
});
