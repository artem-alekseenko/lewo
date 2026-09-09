import { defineConfig } from "vitest/config";
import vue from "@vitejs/plugin-vue";
import { fileURLToPath, URL } from "node:url";
import { vitePlaywrightHttpSettings } from "./vite-playwright-origin";

// Toolchain pin (Vue + Vite + Vitest). Playwright origin wiring is T194.
export default defineConfig({
  plugins: [vue()],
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
  },
});
