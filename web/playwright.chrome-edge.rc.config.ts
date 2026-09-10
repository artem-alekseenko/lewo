import { defineConfig } from "@playwright/test";
import { createChromeEdgeRcPlaywrightConfig } from "./chrome-edge-rc-playwright";

/**
 * Isolated Playwright config for real Chrome/Edge latest-two-major evidence.
 *
 * Invoke only with `--config=playwright.chrome-edge.rc.config.ts` from `web/`
 * as documented in `artifacts/browser/chrome-edge-procedure.md`. `testDir` is
 * `./tests/browser-matrix`, not `./tests/e2e`. This file is not the default
 * Playwright config; T241 supporting projects remain in `playwright.config.ts`.
 */
export default defineConfig(createChromeEdgeRcPlaywrightConfig(process.env));
