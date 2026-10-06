import { defineConfig } from "@playwright/test";
import { createFirefoxRcPlaywrightConfig } from "./firefox-rc-playwright";

/**
 * Isolated Playwright config for real Firefox latest-two-major evidence.
 *
 * Invoke only with `--config=playwright.firefox.rc.config.ts` from `web/`
 * as documented in `artifacts/browser/firefox-procedure.md`. `testDir` is
 * `./tests/browser-matrix`, not `./tests/e2e`. This file is not the default
 * Playwright config; T241 supporting projects remain in `playwright.config.ts`.
 *
 * Launch bindings (`use.channel = "moz-firefox"` WebDriver BiDi plus
 * `use.launchOptions.executablePath`) live in `createFirefoxRcPlaywrightConfig`.
 * Do not pass `--channel` / `--executablePath` to `npx playwright test`.
 */
export default defineConfig(createFirefoxRcPlaywrightConfig(process.env));
