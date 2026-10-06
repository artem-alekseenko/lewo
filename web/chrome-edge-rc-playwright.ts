import { devices, type PlaywrightTestConfig } from "@playwright/test";

/**
 * Isolated Chrome/Edge latest-two-major launcher for T320 (authored by T242).
 *
 * Playwright's test CLI does not accept `--channel` or `--executablePath`.
 * Those are `use.channel` / `use.launchOptions.executablePath` on this config.
 * `web/playwright.config.ts` stays supporting-automation-only (T241) and MUST
 * NOT gain named Chrome/Edge release-evidence projects.
 *
 * Do not import this module from the default Playwright config. Load it only
 * via `playwright.chrome-edge.rc.config.ts` (`npx playwright test --config=...`).
 */

export const CHROME_EDGE_RC_CELLS = [
  "chrome-current-stable",
  "chrome-previous-stable",
  "edge-current-stable",
  "edge-previous-stable",
] as const;

export type ChromeEdgeRcCell = (typeof CHROME_EDGE_RC_CELLS)[number];

export const CHROME_EDGE_RC_EVIDENCE_ROLE = "release-evidence" as const;

/**
 * Isolated from `web/tests/e2e` so T222/T240 `guided_server` suites cannot be
 * selected as Chrome/Edge RC evidence.
 */
export const CHROME_EDGE_RC_TEST_DIR = "./tests/browser-matrix";

export const CHROME_EDGE_RC_SPEC = "chrome-edge-rc.spec.ts";

const FORBIDDEN_VITE_DEV_ORIGINS = new Set([
  "http://127.0.0.1:5173",
  "http://localhost:5173",
]);

function requiredEnv(env: NodeJS.Dict<string>, name: string): string {
  const value = env[name]?.trim();
  if (value === undefined || value.length === 0) {
    throw new Error(
      `${name} is required for Chrome/Edge RC evidence (T242/T320).`,
    );
  }
  return value;
}

function isChromeEdgeRcCell(value: string): value is ChromeEdgeRcCell {
  return (CHROME_EDGE_RC_CELLS as readonly string[]).includes(value);
}

/**
 * Viewport and input defaults from Playwright's desktop Chromium descriptor,
 * without `userAgent`. Spreading `devices["Desktop Chrome"]` into Edge cells
 * would advertise Chrome to pages and capability detection (CL-002 / FR-A11Y-011).
 */
function desktopContextWithoutUserAgent(): Omit<
  (typeof devices)["Desktop Chrome"],
  "userAgent"
> {
  const { userAgent, ...neutral } = devices["Desktop Chrome"];
  void userAgent;
  return neutral;
}

const HEADLESS_SANDBOX_ARGS = [
  "--no-sandbox",
  "--disable-dev-shm-usage",
] as const;

function optionalExecutable(env: NodeJS.Dict<string>, name: string): string | undefined {
  const value = env[name]?.trim();
  return value !== undefined && value.length > 0 ? value : undefined;
}

function chromeCurrentUse(
  env: NodeJS.Dict<string>,
  desktopChrome: (typeof devices)["Desktop Chrome"],
): NonNullable<PlaywrightTestConfig["use"]> {
  const executablePath = optionalExecutable(
    env,
    "LEWO_CHROME_CURRENT_MAJOR_EXECUTABLE",
  );
  if (executablePath !== undefined) {
    return {
      ...desktopChrome,
      launchOptions: {
        executablePath,
        args: [...HEADLESS_SANDBOX_ARGS],
      },
    };
  }
  return {
    ...desktopChrome,
    channel: "chrome",
    launchOptions: {
      args: [...HEADLESS_SANDBOX_ARGS],
    },
  };
}

function edgeCurrentUse(
  env: NodeJS.Dict<string>,
  edgeDesktop: ReturnType<typeof desktopContextWithoutUserAgent>,
): NonNullable<PlaywrightTestConfig["use"]> {
  const executablePath = optionalExecutable(
    env,
    "LEWO_EDGE_CURRENT_MAJOR_EXECUTABLE",
  );
  if (executablePath !== undefined) {
    return {
      ...edgeDesktop,
      launchOptions: {
        executablePath,
        args: [...HEADLESS_SANDBOX_ARGS],
      },
    };
  }
  return {
    ...edgeDesktop,
    channel: "msedge",
    launchOptions: {
      args: [...HEADLESS_SANDBOX_ARGS],
    },
  };
}

function cellUse(
  cell: ChromeEdgeRcCell,
  env: NodeJS.Dict<string>,
): NonNullable<PlaywrightTestConfig["use"]> {
  const desktopChrome = devices["Desktop Chrome"];
  const edgeDesktop = desktopContextWithoutUserAgent();
  switch (cell) {
    case "chrome-current-stable":
      return chromeCurrentUse(env, desktopChrome);
    case "chrome-previous-stable":
      return {
        ...desktopChrome,
        launchOptions: {
          executablePath: requiredEnv(
            env,
            "LEWO_CHROME_PREVIOUS_MAJOR_EXECUTABLE",
          ),
          args: [...HEADLESS_SANDBOX_ARGS],
        },
      };
    case "edge-current-stable":
      return edgeCurrentUse(env, edgeDesktop);
    case "edge-previous-stable":
      return {
        ...edgeDesktop,
        launchOptions: {
          executablePath: requiredEnv(
            env,
            "LEWO_EDGE_PREVIOUS_MAJOR_EXECUTABLE",
          ),
          args: [...HEADLESS_SANDBOX_ARGS],
        },
      };
  }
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

export function createChromeEdgeRcPlaywrightConfig(
  env: NodeJS.Dict<string>,
): PlaywrightTestConfig {
  const cell = requiredEnv(env, "LEWO_CHROME_EDGE_CELL");
  if (!isChromeEdgeRcCell(cell)) {
    throw new Error(
      `LEWO_CHROME_EDGE_CELL must be one of: ${CHROME_EDGE_RC_CELLS.join(", ")}.`,
    );
  }

  const rcOrigin = requiredEnv(env, "LEWO_RC_ORIGIN");
  assertRcOrigin(rcOrigin);
  const webServerCommand = requiredEnv(env, "LEWO_RC_WEBSERVER_COMMAND");
  assertRcWebServerCommand(webServerCommand);

  return {
    testDir: CHROME_EDGE_RC_TEST_DIR,
    testMatch: CHROME_EDGE_RC_SPEC,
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
        metadata: { evidenceRole: CHROME_EDGE_RC_EVIDENCE_ROLE },
        use: cellUse(cell, env),
      },
    ],
  };
}
