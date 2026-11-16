import { defineConfig } from "vitest/config";
import vue from "@vitejs/plugin-vue";
import { fileURLToPath, URL } from "node:url";
import { hashedStaticShellServiceWorkerPlugin } from "./hashed-static-shell-service-worker";
import { vitePlaywrightHttpSettings } from "./vite-playwright-origin";

// Toolchain pin (Vue + Vite + Vitest). Playwright origin wiring is T194.
// T230 serves the hashed-shell worker at `/sw.js` so root pages are controlled.
export default defineConfig({
  plugins: [vue(), hashedStaticShellServiceWorkerPlugin()],
  resolve: {
    alias: {
      "@": fileURLToPath(new URL("./src", import.meta.url)),
    },
  },
  server: vitePlaywrightHttpSettings,
  preview: vitePlaywrightHttpSettings,
  test: {
    environment: "jsdom",
    include: ["tests/**/*.test.ts"],
    // Node's experimental Web Storage global is undefined without
    // --localstorage-file and then shadows jsdom Storage. Keep it off so
    // persistence spies observe the jsdom objects.
    execArgv: ["--no-experimental-webstorage"],
  },
});
