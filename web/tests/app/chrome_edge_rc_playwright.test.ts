import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { devices } from "@playwright/test";
import { describe, expect, it } from "vitest";
import {
  CHROME_EDGE_RC_CELLS,
  CHROME_EDGE_RC_EVIDENCE_ROLE,
  CHROME_EDGE_RC_SPEC,
  CHROME_EDGE_RC_TEST_DIR,
  createChromeEdgeRcPlaywrightConfig,
} from "../../chrome-edge-rc-playwright";
import playwrightConfig from "../../playwright.config";
import {
  RC_UNSUPPORTED_DOCUMENT_SCHEMA_VERSION,
  RC_SYNTHETIC_TOKEN_ENV,
  requiredRcSyntheticToken,
  withUnsupportedDocumentSchemaVersion,
} from "../browser-matrix/rc-stack";

const RC_ORIGIN = "http://127.0.0.1:18080";
const RC_WEBSERVER = "true";

function isChromeUserAgent(userAgent: string | undefined): boolean {
  if (userAgent === undefined || userAgent.length === 0) {
    return false;
  }
  return /Chrome\//.test(userAgent) && !/Edg\//.test(userAgent);
}

function expectChromeUserAgentRejected(
  use: { userAgent?: string } | undefined,
): void {
  expect(use?.userAgent).toBeUndefined();
  expect(isChromeUserAgent(use?.userAgent)).toBe(false);
  expect(use?.userAgent).not.toBe(devices["Desktop Chrome"].userAgent);
}

function envFor(
  cell: (typeof CHROME_EDGE_RC_CELLS)[number],
  extra: NodeJS.Dict<string> = {},
): NodeJS.Dict<string> {
  return {
    LEWO_CHROME_EDGE_CELL: cell,
    LEWO_RC_ORIGIN: RC_ORIGIN,
    LEWO_RC_WEBSERVER_COMMAND: RC_WEBSERVER,
    ...extra,
  };
}

describe("isolated Chrome/Edge RC Playwright launcher", () => {
  it("does not add Chrome or Edge projects to the T241 supporting config", () => {
    const names = (playwrightConfig.projects ?? []).map((project) => project.name);
    expect(names).toEqual(["chromium", "firefox", "webkit"]);
    expect(names).not.toEqual(
      expect.arrayContaining([...CHROME_EDGE_RC_CELLS]),
    );
    expect(playwrightConfig.use?.baseURL).toBe("http://127.0.0.1:5173");
    expect(playwrightConfig.webServer).toEqual(
      expect.objectContaining({ command: "npm run dev" }),
    );
  });

  it("binds current-stable cells with use.channel and the RC origin", () => {
    const chrome = createChromeEdgeRcPlaywrightConfig(
      envFor("chrome-current-stable"),
    );
    const edge = createChromeEdgeRcPlaywrightConfig(
      envFor("edge-current-stable"),
    );

    expect(chrome.projects).toEqual([
      expect.objectContaining({
        name: "chrome-current-stable",
        metadata: { evidenceRole: CHROME_EDGE_RC_EVIDENCE_ROLE },
        use: expect.objectContaining({
          ...devices["Desktop Chrome"],
          channel: "chrome",
        }),
      }),
    ]);
    expect(chrome.projects?.[0]?.use?.launchOptions?.executablePath).toBeUndefined();
    expect(edge.projects?.[0]?.use?.channel).toBe("msedge");
    expect(edge.projects?.[0]?.use?.userAgent).toBeUndefined();
    expectChromeUserAgentRejected(edge.projects?.[0]?.use);
    expect(chrome.use?.baseURL).toBe(RC_ORIGIN);
    expect(chrome.testDir).toBe(CHROME_EDGE_RC_TEST_DIR);
    expect(chrome.testMatch).toBe(CHROME_EDGE_RC_SPEC);
    expect(chrome.testDir).not.toBe("./tests/e2e");
    expect(chrome.webServer).toEqual(
      expect.objectContaining({
        command: RC_WEBSERVER,
        url: RC_ORIGIN,
        reuseExistingServer: true,
      }),
    );
  });

  it("lets current-stable cells use executablePath when T320 cannot bind Playwright channels", () => {
    const chrome = createChromeEdgeRcPlaywrightConfig(
      envFor("chrome-current-stable", {
        LEWO_CHROME_CURRENT_MAJOR_EXECUTABLE: "/opt/chrome/current/chrome",
      }),
    );
    const edge = createChromeEdgeRcPlaywrightConfig(
      envFor("edge-current-stable", {
        LEWO_EDGE_CURRENT_MAJOR_EXECUTABLE: "/opt/msedge/current/msedge",
      }),
    );

    expect(chrome.projects?.[0]?.use?.channel).toBeUndefined();
    expect(chrome.projects?.[0]?.use?.launchOptions?.executablePath).toBe(
      "/opt/chrome/current/chrome",
    );
    expect(chrome.projects?.[0]?.use?.launchOptions?.args).toEqual(
      expect.arrayContaining(["--no-sandbox", "--disable-dev-shm-usage"]),
    );
    expect(edge.projects?.[0]?.use?.channel).toBeUndefined();
    expect(edge.projects?.[0]?.use?.launchOptions?.executablePath).toBe(
      "/opt/msedge/current/msedge",
    );
    expect(edge.projects?.[0]?.use?.userAgent).toBeUndefined();
    expectChromeUserAgentRejected(edge.projects?.[0]?.use);
  });

  it("binds previous-stable cells with launchOptions.executablePath and no channel", () => {
    const chrome = createChromeEdgeRcPlaywrightConfig(
      envFor("chrome-previous-stable", {
        LEWO_CHROME_PREVIOUS_MAJOR_EXECUTABLE: "/opt/chrome/previous/chrome",
      }),
    );
    const edge = createChromeEdgeRcPlaywrightConfig(
      envFor("edge-previous-stable", {
        LEWO_EDGE_PREVIOUS_MAJOR_EXECUTABLE: "/opt/msedge/previous/msedge",
      }),
    );

    expect(chrome.projects?.[0]?.use?.channel).toBeUndefined();
    expect(chrome.projects?.[0]?.use?.launchOptions?.executablePath).toBe(
      "/opt/chrome/previous/chrome",
    );
    expect(edge.projects?.[0]?.use?.channel).toBeUndefined();
    expect(edge.projects?.[0]?.use?.launchOptions?.executablePath).toBe(
      "/opt/msedge/previous/msedge",
    );
    expect(edge.projects?.[0]?.use?.userAgent).toBeUndefined();
    expectChromeUserAgentRejected(edge.projects?.[0]?.use);
  });

  it("rejects a Chrome user agent on both Edge cell configurations", () => {
    const current = createChromeEdgeRcPlaywrightConfig(
      envFor("edge-current-stable"),
    );
    const previous = createChromeEdgeRcPlaywrightConfig(
      envFor("edge-previous-stable", {
        LEWO_EDGE_PREVIOUS_MAJOR_EXECUTABLE: "/opt/msedge/previous/msedge",
      }),
    );

    expectChromeUserAgentRejected(current.projects?.[0]?.use);
    expectChromeUserAgentRejected(previous.projects?.[0]?.use);
    expect(current.projects?.[0]?.use).not.toEqual(
      expect.objectContaining({ userAgent: devices["Desktop Chrome"].userAgent }),
    );
    expect(previous.projects?.[0]?.use).not.toEqual(
      expect.objectContaining({ userAgent: devices["Desktop Chrome"].userAgent }),
    );
  });

  it("rejects Vite dev origin, Vite webServer, missing previous-major paths, and unknown cells", () => {
    expect(() =>
      createChromeEdgeRcPlaywrightConfig(
        envFor("chrome-current-stable", {
          LEWO_RC_ORIGIN: "http://127.0.0.1:5173",
        }),
      ),
    ).toThrow(/not Vite/);
    expect(() =>
      createChromeEdgeRcPlaywrightConfig(
        envFor("chrome-current-stable", {
          LEWO_RC_WEBSERVER_COMMAND: "npm run dev",
        }),
      ),
    ).toThrow(/not Vite/);
    expect(() =>
      createChromeEdgeRcPlaywrightConfig(envFor("chrome-previous-stable")),
    ).toThrow(/LEWO_CHROME_PREVIOUS_MAJOR_EXECUTABLE/);
    expect(() =>
      createChromeEdgeRcPlaywrightConfig(
        envFor("chrome-current-stable", {
          LEWO_CHROME_EDGE_CELL: "chromium",
        }),
      ),
    ).toThrow(/LEWO_CHROME_EDGE_CELL/);
  });
});

describe("Chrome/Edge RC browser-matrix specs stay off guided_server", () => {
  const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
  const spec = readFileSync(
    join(root, "web/tests/browser-matrix/chrome-edge-rc.spec.ts"),
    "utf8",
  );
  const helper = readFileSync(
    join(root, "web/tests/browser-matrix/rc-stack.ts"),
    "utf8",
  );
  const procedure = readFileSync(
    join(root, "artifacts/browser/chrome-edge-procedure.md"),
    "utf8",
  );

  it("does not import or start the host-local guided_server", () => {
    for (const source of [spec, helper]) {
      expect(source).not.toMatch(/startGuidedServer/);
      expect(source).not.toMatch(/guided-server/);
      expect(source).not.toMatch(/GUIDED_SERVER_COMMAND/);
      expect(source).not.toMatch(/loadPersistedLanguageSetVersionOne/);
      expect(source).not.toMatch(/LEWO_GUIDED_TEST_BEARER/);
    }
  });

  it("covers guided, compact, and safe-fallback against RC fixture tokens", () => {
    expect(spec).toContain("compact_language_profile_selector");
    expect(spec).toContain("continue-safe-local-fallback");
    expect(spec).toContain("compatibility_fallback");
    expect(helper).toContain("LEWO_RC_SYNTHETIC_TOKEN_GUIDED");
    expect(helper).toContain("LEWO_RC_SYNTHETIC_TOKEN_COMPACT");
    expect(helper).toContain("LEWO_RC_SYNTHETIC_TOKEN_SAFE_FALLBACK");
    expect(helper).toContain("LEWO_RC_SYNTHETIC_TOKEN_LOCALIZATION");
    expect(spec).toContain("RC_SYNTHETIC_TOKEN_ENV.guided");
    expect(spec).toContain("RC_SYNTHETIC_TOKEN_ENV.compact");
    expect(spec).toContain("RC_SYNTHETIC_TOKEN_ENV.safeFallback");
    expect(spec).toContain("RC_SYNTHETIC_TOKEN_ENV.localization");
    expect(spec).toContain("installUnsupportedDocumentSchemaCapabilities(page)");
    expect(() => requiredRcSyntheticToken({}, RC_SYNTHETIC_TOKEN_ENV.guided)).toThrow(
      /LEWO_RC_SYNTHETIC_TOKEN_GUIDED/,
    );
  });

  it("keeps the resolve request intact while declaring an unsupported document schema", () => {
    const request = {
      operationId: "018f47dc-0000-7000-8000-000000000001",
      capabilities: {
        contractMajor: 1,
        documentSchemaVersions: ["1"],
        supportedComponents: ["role_explanation"],
      },
    };

    expect(withUnsupportedDocumentSchemaVersion(request)).toEqual({
      ...request,
      capabilities: {
        ...request.capabilities,
        documentSchemaVersions: [RC_UNSUPPORTED_DOCUMENT_SCHEMA_VERSION],
      },
    });
    expect(request.capabilities.documentSchemaVersions).toEqual(["1"]);
  });

  it("prescribes the RC browser-matrix spec in every cell command", () => {
    expect(procedure).toContain("tests/browser-matrix/chrome-edge-rc.spec.ts");
    expect(procedure).toContain(RC_SYNTHETIC_TOKEN_ENV.guided);
    expect(procedure).toContain(RC_SYNTHETIC_TOKEN_ENV.compact);
    expect(procedure).toContain(RC_SYNTHETIC_TOKEN_ENV.safeFallback);
    const cellCommands = [
      ...procedure.matchAll(/```bash\n([\s\S]*?)```/g),
    ]
      .map((match) => match[1] ?? "")
      .filter((block) => block.includes("npx playwright test"));
    expect(cellCommands).toHaveLength(4);
    for (const command of cellCommands) {
      expect(command).toContain("tests/browser-matrix/chrome-edge-rc.spec.ts");
      expect(command).not.toMatch(/onboarding-online\.spec\.ts/);
      expect(command).not.toMatch(/localization\.spec\.ts/);
      expect(command).not.toMatch(/offline\.spec\.ts/);
    }
    expect(procedure).toMatch(/"guided"/);
    expect(procedure).toMatch(/"compact"/);
    expect(procedure).toMatch(/"safe_fallback"/);
    expect(procedure).toContain("native user agent");
    expect(procedure).toContain("validateChromeEdgeExecutionRecord");
    expect(procedure).toContain("minContains");
  });
});
