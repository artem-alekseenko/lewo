import { devices, type PlaywrightTestConfig } from "@playwright/test";

/**
 * Isolated Firefox latest-two-major launcher for T321 (authored by T243).
 *
 * Playwright has no branded Firefox product `use.channel` equivalent to
 * Chrome's `chrome` or Edge's `msedge` that locates an installed Stable
 * binary. Both cells therefore require `use.launchOptions.executablePath` to a
 * real Mozilla Firefox binary. Omitting it would launch Playwright's bundled
 * Firefox, which is supporting automation only (T241) and MUST NOT be recorded
 * as CL-002 evidence.
 *
 * Playwright 1.61's default `firefox` browser type injects `-juggler-pipe`,
 * which stock Mozilla Firefox does not speak. Each release-evidence cell sets
 * `use.channel = "moz-firefox"` as the WebDriver BiDi protocol selector while
 * keeping `executablePath` on the identified Stable binary. That channel is
 * not a T241 supporting-automation project and is not an `npx playwright test`
 * CLI flag.
 *
 * `web/playwright.config.ts` stays supporting-automation-only (T241) and MUST
 * NOT gain named Firefox release-evidence projects.
 *
 * Do not import this module from the default Playwright config. Load it only
 * via `playwright.firefox.rc.config.ts` (`npx playwright test --config=...`).
 */

export const FIREFOX_RC_CELLS = [
  "firefox-current-stable",
  "firefox-previous-stable",
] as const;

export type FirefoxRcCell = (typeof FIREFOX_RC_CELLS)[number];

export const FIREFOX_RC_EVIDENCE_ROLE = "release-evidence" as const;

/**
 * Playwright WebDriver BiDi protocol selector for stock Mozilla Firefox.
 * Not a branded product lookup and not a substitute for `executablePath`.
 */
export const FIREFOX_RC_BIDI_CHANNEL = "moz-firefox" as const;

/**
 * Isolated from `web/tests/e2e` so T222/T240 `guided_server` suites cannot be
 * selected as Firefox RC evidence.
 */
export const FIREFOX_RC_TEST_DIR = "./tests/browser-matrix";

export const FIREFOX_RC_SPEC = "firefox-rc.spec.ts";

const FORBIDDEN_VITE_DEV_ORIGINS = new Set([
  "http://127.0.0.1:5173",
  "http://localhost:5173",
]);

function requiredEnv(env: NodeJS.Dict<string>, name: string): string {
  const value = env[name]?.trim();
  if (value === undefined || value.length === 0) {
    throw new Error(
      `${name} is required for Firefox RC evidence (T243/T321).`,
    );
  }
  return value;
}

function isFirefoxRcCell(value: string): value is FirefoxRcCell {
  return (FIREFOX_RC_CELLS as readonly string[]).includes(value);
}

/**
 * Viewport and input defaults from Playwright's desktop Firefox descriptor,
 * without `userAgent`. Spreading `devices["Desktop Firefox"]` would advertise
 * Playwright's bundled Firefox major to pages and capability detection
 * (CL-002 / FR-A11Y-011).
 */
function desktopFirefoxWithoutUserAgent(): Omit<
  (typeof devices)["Desktop Firefox"],
  "userAgent"
> {
  const { userAgent, ...neutral } = devices["Desktop Firefox"];
  void userAgent;
  return neutral;
}

function executableEnvName(cell: FirefoxRcCell): string {
  switch (cell) {
    case "firefox-current-stable":
      return "LEWO_FIREFOX_CURRENT_MAJOR_EXECUTABLE";
    case "firefox-previous-stable":
      return "LEWO_FIREFOX_PREVIOUS_MAJOR_EXECUTABLE";
  }
}

function cellUse(
  cell: FirefoxRcCell,
  env: NodeJS.Dict<string>,
): NonNullable<PlaywrightTestConfig["use"]> {
  return {
    ...desktopFirefoxWithoutUserAgent(),
    channel: FIREFOX_RC_BIDI_CHANNEL,
    launchOptions: {
      executablePath: requiredEnv(env, executableEnvName(cell)),
    },
  };
}

function assertRcOrigin(origin: string): void {
  if (
    FORBIDDEN_VITE_DEV_ORIGINS.has(origin) ||
    origin.includes(":5173")
  ) {
    throw new Error(
      "LEWO_RC_ORIGIN must be the RC image same-origin URL, not Vite `npm run dev` (T194 loopback 5173).",
    );
  }
}

function assertRcWebServerCommand(command: string): void {
  if (/\bnpm(?:\s+run)?\s+dev\b/.test(command) || command.trim() === "vite") {
    throw new Error(
      "LEWO_RC_WEBSERVER_COMMAND must start the RC image stack, not Vite `npm run dev`.",
    );
  }
}

export function createFirefoxRcPlaywrightConfig(
  env: NodeJS.Dict<string>,
): PlaywrightTestConfig {
  const cell = requiredEnv(env, "LEWO_FIREFOX_CELL");
  if (!isFirefoxRcCell(cell)) {
    throw new Error(
      `LEWO_FIREFOX_CELL must be one of: ${FIREFOX_RC_CELLS.join(", ")}.`,
    );
  }

  const rcOrigin = requiredEnv(env, "LEWO_RC_ORIGIN");
  assertRcOrigin(rcOrigin);
  const webServerCommand = requiredEnv(env, "LEWO_RC_WEBSERVER_COMMAND");
  assertRcWebServerCommand(webServerCommand);

  return {
    testDir: FIREFOX_RC_TEST_DIR,
    testMatch: FIREFOX_RC_SPEC,
    use: {
      baseURL: rcOrigin,
    },
    webServer: {
      command: webServerCommand,
      url: rcOrigin,
      reuseExistingServer: true,
    },
    projects: [
      {
        name: cell,
        metadata: { evidenceRole: FIREFOX_RC_EVIDENCE_ROLE },
        use: cellUse(cell, env),
      },
    ],
  };
}
