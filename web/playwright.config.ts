import { defineConfig } from "@playwright/test";
import {
  VITE_PLAYWRIGHT_ORIGIN,
} from "./vite-playwright-origin";

/**
 * Playwright base URL wiring (T194).
 *
 * `use.baseURL` matches Vite `server`/`preview` (`vite-playwright-origin.ts`).
 * Browser projects (Chromium/Firefox/WebKit) remain T241.
 * Online onboarding specs against `guided_server` (T222) start
 * `cargo run -p api_runtime --bin guided_server` from the spec harness.
 */
export default defineConfig({
  testDir: "./tests/e2e",
  testMatch: "**/*.spec.ts",
  use: {
    baseURL: VITE_PLAYWRIGHT_ORIGIN,
  },
  webServer: {
    command: "npm run dev",
    url: VITE_PLAYWRIGHT_ORIGIN,
    reuseExistingServer: !process.env.CI,
  },
});
