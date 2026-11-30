import { defineConfig, devices } from "@playwright/test";
import {
  VITE_PLAYWRIGHT_ORIGIN,
} from "./vite-playwright-origin";

/**
 * Evidence role for T241 Playwright engines.
 *
 * FR-A11Y-011 / CL-002 require the latest two stable majors of Chrome, Edge,
 * Firefox, and Safari. These bundled Playwright projects are supporting
 * automation only and MUST NOT substitute for that release evidence:
 * Chromium is not Chrome or Edge majors; Playwright Firefox is not the real
 * Firefox majors; WebKit is supporting only, not Safari (research.md §14).
 */
export const PLAYWRIGHT_BROWSER_EVIDENCE_ROLE =
  "supporting-automation-only" as const;

const supportingAutomationMetadata = {
  evidenceRole: PLAYWRIGHT_BROWSER_EVIDENCE_ROLE,
} as const;

/**
 * Playwright base URL wiring (T194) plus supporting browser projects (T241).
 *
 * `use.baseURL` matches Vite `server`/`preview` (`vite-playwright-origin.ts`).
 * Online onboarding specs against `guided_server` (T222) start
 * `cargo run -p api_runtime --bin guided_server` from the spec harness.
 */
export default defineConfig({
  testDir: "./tests/e2e",
  testMatch: "**/*.spec.ts",
  // guided_server binds 127.0.0.1:8080 exclusively (T222). Chromium, Firefox,
  // and WebKit supporting projects therefore cannot share a worker pool.
  workers: 1,
  use: {
    baseURL: VITE_PLAYWRIGHT_ORIGIN,
    // Hashed-static-shell SW passthrough fetch (T229/T231) bypasses page.route
    // abort on WebKit, so a simulated disconnect reaches guided_server and
    // completes instead of queueing (T312 / AC-US4-001).
    serviceWorkers: "block",
  },
  webServer: {
    command: "npm run dev",
    url: VITE_PLAYWRIGHT_ORIGIN,
    // The Firebase session regression needs this server's synthetic project.
    reuseExistingServer: false,
    env: {
      VITE_FIREBASE_API_KEY: "playwright-tab-session-key",
      VITE_FIREBASE_AUTH_DOMAIN: "firebase-tab-session.example.test",
      VITE_FIREBASE_PROJECT_ID: "firebase-tab-session",
      VITE_FIREBASE_APP_ID: "1:0:web:tab-session",
    },
  },
  projects: [
    {
      name: "chromium",
      metadata: supportingAutomationMetadata,
      use: { ...devices["Desktop Chrome"] },
    },
    {
      name: "firefox",
      metadata: supportingAutomationMetadata,
      use: { ...devices["Desktop Firefox"] },
    },
    {
      name: "webkit",
      metadata: supportingAutomationMetadata,
      use: { ...devices["Desktop Safari"] },
    },
  ],
});
