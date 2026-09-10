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
  use: {
    baseURL: VITE_PLAYWRIGHT_ORIGIN,
  },
  webServer: {
    command: "npm run dev",
    url: VITE_PLAYWRIGHT_ORIGIN,
    reuseExistingServer: !process.env.CI,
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
