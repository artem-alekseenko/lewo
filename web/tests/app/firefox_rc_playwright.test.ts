import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { devices } from "@playwright/test";
import { describe, expect, it } from "vitest";
import {
  FIREFOX_RC_BIDI_CHANNEL,
  FIREFOX_RC_CELLS,
  FIREFOX_RC_EVIDENCE_ROLE,
  FIREFOX_RC_SPEC,
  FIREFOX_RC_TEST_DIR,
  createFirefoxRcPlaywrightConfig,
} from "../../firefox-rc-playwright";
import playwrightConfig from "../../playwright.config";
import {
  RC_SYNTHETIC_TOKEN_ENV,
  requiredRcSyntheticToken,
} from "../browser-matrix/rc-stack";

const RC_ORIGIN = "http://127.0.0.1:18080";
const RC_WEBSERVER = "true";

function isPlaywrightFirefoxUserAgent(userAgent: string | undefined): boolean {
  if (userAgent === undefined || userAgent.length === 0) {
    return false;
  }
  return userAgent === devices["Desktop Firefox"].userAgent;
}

function expectFirefoxUserAgentRejected(
  use: { userAgent?: string; channel?: string } | undefined,
): void {
  expect(use?.userAgent).toBeUndefined();
  expect(isPlaywrightFirefoxUserAgent(use?.userAgent)).toBe(false);
  expect(use?.userAgent).not.toBe(devices["Desktop Firefox"].userAgent);
}

function expectReleaseEvidenceBidiChannel(
  use:
    | { userAgent?: string; channel?: string; launchOptions?: { executablePath?: string } }
    | undefined,
  executablePath: string,
): void {
  expect(use?.channel).toBe(FIREFOX_RC_BIDI_CHANNEL);
  expect(use?.launchOptions?.executablePath).toBe(executablePath);
  expectFirefoxUserAgentRejected(use);
}

function envFor(
  cell: (typeof FIREFOX_RC_CELLS)[number],
  extra: NodeJS.Dict<string> = {},
): NodeJS.Dict<string> {
  const executableEnv =
    cell === "firefox-current-stable"
      ? { LEWO_FIREFOX_CURRENT_MAJOR_EXECUTABLE: "/opt/firefox/current/firefox" }
      : {
          LEWO_FIREFOX_PREVIOUS_MAJOR_EXECUTABLE:
            "/opt/firefox/previous/firefox",
        };
  return {
    LEWO_FIREFOX_CELL: cell,
    LEWO_RC_ORIGIN: RC_ORIGIN,
    LEWO_RC_WEBSERVER_COMMAND: RC_WEBSERVER,
    ...executableEnv,
    ...extra,
  };
}

describe("isolated Firefox RC Playwright launcher", () => {
  it("does not add Firefox release-evidence projects to the T241 supporting config", () => {
    const names = (playwrightConfig.projects ?? []).map((project) => project.name);
    expect(names).toEqual(["chromium", "firefox", "webkit"]);
    expect(names).not.toEqual(expect.arrayContaining([...FIREFOX_RC_CELLS]));
    const supportingFirefox = playwrightConfig.projects?.find(
      (project) => project.name === "firefox",
    );
    expect(supportingFirefox?.use?.channel).toBeUndefined();
    expect(supportingFirefox?.use?.launchOptions?.executablePath).toBeUndefined();
    expect(playwrightConfig.use?.baseURL).toBe("http://127.0.0.1:5173");
    expect(playwrightConfig.webServer).toEqual(
      expect.objectContaining({ command: "npm run dev" }),
    );
  });

  it("binds both cells with executablePath, the WebDriver BiDi channel, and the RC origin", () => {
    const current = createFirefoxRcPlaywrightConfig(
      envFor("firefox-current-stable"),
    );
    const previous = createFirefoxRcPlaywrightConfig(
      envFor("firefox-previous-stable"),
    );

    expect(current.projects).toEqual([
      expect.objectContaining({
        name: "firefox-current-stable",
        metadata: { evidenceRole: FIREFOX_RC_EVIDENCE_ROLE },
      }),
    ]);
    expectReleaseEvidenceBidiChannel(
      current.projects?.[0]?.use,
      "/opt/firefox/current/firefox",
    );
    expect(current.projects?.[0]?.use?.defaultBrowserType).toBe("firefox");

    expect(previous.projects?.[0]?.name).toBe("firefox-previous-stable");
    expectReleaseEvidenceBidiChannel(
      previous.projects?.[0]?.use,
      "/opt/firefox/previous/firefox",
    );

    expect(current.use?.baseURL).toBe(RC_ORIGIN);
    expect(current.testDir).toBe(FIREFOX_RC_TEST_DIR);
    expect(current.testMatch).toBe(FIREFOX_RC_SPEC);
    expect(current.testDir).not.toBe("./tests/e2e");
    expect(current.webServer).toEqual(
      expect.objectContaining({
        command: RC_WEBSERVER,
        url: RC_ORIGIN,
        reuseExistingServer: true,
      }),
    );
  });

  it("rejects a Playwright bundled Firefox user agent on both cell configurations", () => {
    const current = createFirefoxRcPlaywrightConfig(
      envFor("firefox-current-stable"),
    );
    const previous = createFirefoxRcPlaywrightConfig(
      envFor("firefox-previous-stable"),
    );

    expectFirefoxUserAgentRejected(current.projects?.[0]?.use);
    expectFirefoxUserAgentRejected(previous.projects?.[0]?.use);
    expect(current.projects?.[0]?.use).not.toEqual(
      expect.objectContaining({
        userAgent: devices["Desktop Firefox"].userAgent,
      }),
    );
    expect(previous.projects?.[0]?.use).not.toEqual(
      expect.objectContaining({
        userAgent: devices["Desktop Firefox"].userAgent,
      }),
    );
  });

  it("rejects Vite dev origin, Vite webServer, missing executable paths, and unknown cells", () => {
    expect(() =>
      createFirefoxRcPlaywrightConfig(
        envFor("firefox-current-stable", {
          LEWO_RC_ORIGIN: "http://127.0.0.1:5173",
        }),
      ),
    ).toThrow(/not Vite/);
    expect(() =>
      createFirefoxRcPlaywrightConfig(
        envFor("firefox-current-stable", {
          LEWO_RC_WEBSERVER_COMMAND: "npm run dev",
        }),
      ),
    ).toThrow(/not Vite/);
    expect(() =>
      createFirefoxRcPlaywrightConfig({
        LEWO_FIREFOX_CELL: "firefox-current-stable",
        LEWO_RC_ORIGIN: RC_ORIGIN,
        LEWO_RC_WEBSERVER_COMMAND: RC_WEBSERVER,
      }),
    ).toThrow(/LEWO_FIREFOX_CURRENT_MAJOR_EXECUTABLE/);
    expect(() =>
      createFirefoxRcPlaywrightConfig({
        LEWO_FIREFOX_CELL: "firefox-previous-stable",
        LEWO_RC_ORIGIN: RC_ORIGIN,
        LEWO_RC_WEBSERVER_COMMAND: RC_WEBSERVER,
      }),
    ).toThrow(/LEWO_FIREFOX_PREVIOUS_MAJOR_EXECUTABLE/);
    expect(() =>
      createFirefoxRcPlaywrightConfig(
        envFor("firefox-current-stable", {
          LEWO_FIREFOX_CELL: "firefox",
        }),
      ),
    ).toThrow(/LEWO_FIREFOX_CELL/);
  });
});

describe("Firefox RC browser-matrix specs stay off guided_server", () => {
  const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
  const spec = readFileSync(
    join(root, "web/tests/browser-matrix/firefox-rc.spec.ts"),
    "utf8",
  );
  const sharedJourneys = readFileSync(
    join(root, "web/tests/browser-matrix/chrome-edge-rc.spec.ts"),
    "utf8",
  );
  const helper = readFileSync(
    join(root, "web/tests/browser-matrix/rc-stack.ts"),
    "utf8",
  );
  const procedure = readFileSync(
    join(root, "artifacts/browser/firefox-procedure.md"),
    "utf8",
  );
  const isolatedConfig = readFileSync(
    join(root, "web/playwright.firefox.rc.config.ts"),
    "utf8",
  );

  it("does not import or start the host-local guided_server", () => {
    for (const source of [spec, sharedJourneys, helper]) {
      expect(source).not.toMatch(/startGuidedServer/);
      expect(source).not.toMatch(/guided-server/);
      expect(source).not.toMatch(/GUIDED_SERVER_COMMAND/);
      expect(source).not.toMatch(/loadPersistedLanguageSetVersionOne/);
      expect(source).not.toMatch(/LEWO_GUIDED_TEST_BEARER/);
    }
  });

  it("covers guided, compact, and safe-fallback against RC fixture tokens", () => {
    expect(spec).toContain('import "./chrome-edge-rc.spec.ts"');
    expect(sharedJourneys).toContain("compact_language_profile_selector");
    expect(sharedJourneys).toContain("continue-safe-local-fallback");
    expect(sharedJourneys).toContain("compatibility_fallback");
    expect(sharedJourneys).toContain("function assertPersistedLanguageChoices");
    expect(
      sharedJourneys.match(/assertPersistedLanguageChoices\(/g)?.length,
    ).toBeGreaterThanOrEqual(3);
    expect(sharedJourneys).toContain("learningLanguage");
    expect(sharedJourneys).toContain("targetLanguages");
    expect(helper).toContain("LEWO_RC_SYNTHETIC_TOKEN_GUIDED");
    expect(helper).toContain("LEWO_RC_SYNTHETIC_TOKEN_COMPACT");
    expect(helper).toContain("LEWO_RC_SYNTHETIC_TOKEN_SAFE_FALLBACK");
    expect(helper).toContain("LEWO_RC_SYNTHETIC_TOKEN_LOCALIZATION");
    expect(sharedJourneys).toContain("RC_SYNTHETIC_TOKEN_ENV.guided");
    expect(sharedJourneys).toContain("RC_SYNTHETIC_TOKEN_ENV.compact");
    expect(sharedJourneys).toContain("RC_SYNTHETIC_TOKEN_ENV.safeFallback");
    expect(sharedJourneys).toContain("RC_SYNTHETIC_TOKEN_ENV.localization");
    expect(sharedJourneys).toContain(
      "installUnsupportedDocumentSchemaCapabilities(page)",
    );
    expect(() => requiredRcSyntheticToken({}, RC_SYNTHETIC_TOKEN_ENV.guided)).toThrow(
      /LEWO_RC_SYNTHETIC_TOKEN_GUIDED/,
    );
  });

  it("prescribes the RC browser-matrix spec in every cell command", () => {
    expect(procedure).toContain("tests/browser-matrix/firefox-rc.spec.ts");
    expect(procedure).toContain(RC_SYNTHETIC_TOKEN_ENV.guided);
    expect(procedure).toContain(RC_SYNTHETIC_TOKEN_ENV.compact);
    expect(procedure).toContain(RC_SYNTHETIC_TOKEN_ENV.safeFallback);
    const cellCommands = [
      ...procedure.matchAll(/```bash\n([\s\S]*?)```/g),
    ]
      .map((match) => match[1] ?? "")
      .filter((block) => block.includes("npx playwright test"));
    expect(cellCommands).toHaveLength(2);
    for (const command of cellCommands) {
      expect(command).toContain("tests/browser-matrix/firefox-rc.spec.ts");
      expect(command).toContain("playwright.firefox.rc.config.ts");
      expect(command).not.toMatch(/onboarding-online\.spec\.ts/);
      expect(command).not.toMatch(/localization\.spec\.ts/);
      expect(command).not.toMatch(/offline\.spec\.ts/);
      expect(command).not.toMatch(/--browser\s+firefox/);
      expect(command).not.toMatch(/--channel/);
      expect(command).not.toMatch(/--executablePath/);
    }
    expect(procedure).toMatch(/"guided"/);
    expect(procedure).toMatch(/"compact"/);
    expect(procedure).toMatch(/"safe_fallback"/);
    expect(procedure).toContain("native user agent");
    expect(procedure).toContain('channel = "moz-firefox"');
    expect(procedure).toContain("WebDriver BiDi");
    expect(procedure).toContain("validateFirefoxExecutionRecord");
    expect(procedure).toContain("minContains");
    expect(procedure).toContain("Playwright bundled Firefox");
  });

  it("loads the factory from the isolated config without a second channel wrapper", () => {
    expect(isolatedConfig).toContain(
      "export default defineConfig(createFirefoxRcPlaywrightConfig(process.env));",
    );
    expect(isolatedConfig).not.toContain("withStockFirefoxBidi");
    expect(isolatedConfig).not.toMatch(/channel:\s*"moz-firefox"/);
  });
});
