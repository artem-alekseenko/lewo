import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import Ajv2020 from "ajv/dist/2020.js";
import addFormats from "ajv-formats";
import { describe, expect, it } from "vitest";
import playwrightConfig from "../../playwright.config";
import {
  ALLOWED_SAFARI_BROWSER_NAMES,
  SAFARI_REQUIRED_CELLS,
  extractSafariExecutionRecordSchema,
  validateSafariExecutionRecord,
} from "../../safari-execution-record";
import {
  RC_SYNTHETIC_TOKEN_ENV,
} from "../browser-matrix/rc-stack";

const DIGEST =
  "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER_DIGEST =
  "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

const procedure = readFileSync(
  join(
    dirname(fileURLToPath(import.meta.url)),
    "../../../artifacts/browser/safari-procedure.md",
  ),
  "utf8",
);

type FlowResult = "pass" | "fail";

function cell(overrides: {
  product: "safari";
  major_slot: "current-stable" | "previous-stable";
  result?: FlowResult;
  flows?: {
    guided: FlowResult;
    compact: FlowResult;
    safe_fallback: FlowResult;
  };
  rc_image_digest?: string;
  host_kind?: "macos" | "approved-provider";
  provider_name?: string;
  browser_name?: string;
  os_name?: string;
}): Record<string, unknown> {
  const result = overrides.result ?? "pass";
  const flows = overrides.flows ?? {
    guided: "pass" as const,
    compact: "pass" as const,
    safe_fallback: "pass" as const,
  };
  const hostKind = overrides.host_kind ?? "macos";
  return {
    product: overrides.product,
    major_slot: overrides.major_slot,
    host_kind: hostKind,
    provider_name:
      overrides.provider_name ??
      (hostKind === "macos" ? "local-macos" : "approved-safari-grid"),
    browser_name: overrides.browser_name ?? "Safari",
    browser_version: "18.0",
    os_name: overrides.os_name ?? "macOS",
    os_version: "15.0",
    rc_image_digest: overrides.rc_image_digest ?? DIGEST,
    fixture_version: "catalogue-v1",
    executed_on: "2026-09-10",
    result,
    flows,
    defects: result === "pass" ? [] : ["DEF-1"],
    approved_exceptions: [],
  };
}

function validRecord(
  cells: ReturnType<typeof cell>[] = SAFARI_REQUIRED_CELLS.map((required) =>
    cell(required),
  ),
): Record<string, unknown> {
  return {
    schema_version: "safari-execution/1",
    procedure_ref: "artifacts/browser/safari-procedure.md",
    rc_image_digest: DIGEST,
    executed_on: "2026-09-10",
    cells,
  };
}

function expectRejectedBrowserName(browserName: string): void {
  const cells = SAFARI_REQUIRED_CELLS.map((required) =>
    cell({ ...required, browser_name: browserName }),
  );
  const outcome = validateSafariExecutionRecord(validRecord(cells), procedure);
  expect(outcome.valid).toBe(false);
  if (outcome.valid) {
    throw new Error(`expected rejection of browser_name ${browserName}`);
  }
  expect(outcome.errors.join("\n")).toMatch(
    /must be real Apple Safari|must be equal to one of the allowed values|must match/i,
  );
}

describe("Safari execution record schema and companion validator", () => {
  it("accepts the two-cell product when every flow and digest matches", () => {
    const outcome = validateSafariExecutionRecord(validRecord(), procedure);
    expect(outcome).toEqual({ valid: true });
  });

  it("accepts Apple Safari as the browser_name", () => {
    const cells = SAFARI_REQUIRED_CELLS.map((required) =>
      cell({ ...required, browser_name: "Apple Safari" }),
    );
    expect(validateSafariExecutionRecord(validRecord(cells), procedure)).toEqual({
      valid: true,
    });
  });

  it("accepts approved-provider cells with a non-WebKit provider name", () => {
    const cells = SAFARI_REQUIRED_CELLS.map((required) =>
      cell({
        ...required,
        host_kind: "approved-provider",
        provider_name: "approved-safari-grid",
      }),
    );
    expect(validateSafariExecutionRecord(validRecord(cells), procedure)).toEqual({
      valid: true,
    });
  });

  it("accepts a cell fail when a required flow failed", () => {
    const cells = SAFARI_REQUIRED_CELLS.map((required) =>
      required.major_slot === "previous-stable"
        ? cell({
            ...required,
            result: "fail",
            flows: { guided: "pass", compact: "fail", safe_fallback: "pass" },
          })
        : cell(required),
    );
    expect(validateSafariExecutionRecord(validRecord(cells), procedure)).toEqual({
      valid: true,
    });
  });

  it("rejects two duplicate safari/current-stable cells", () => {
    const duplicate = cell({
      product: "safari",
      major_slot: "current-stable",
    });
    const outcome = validateSafariExecutionRecord(
      validRecord([duplicate, duplicate]),
      procedure,
    );
    expect(outcome.valid).toBe(false);
    if (outcome.valid) {
      throw new Error("expected schema rejection");
    }
    expect(
      outcome.errors.some(
        (error) =>
          /must NOT contain more than 1/i.test(error) ||
          /contains/i.test(error) ||
          /must contain at least/i.test(error),
      ),
    ).toBe(true);
  });

  it("rejects result pass when a required flow failed", () => {
    const cells = SAFARI_REQUIRED_CELLS.map((required) =>
      required.major_slot === "current-stable"
        ? cell({
            ...required,
            result: "pass",
            flows: { guided: "fail", compact: "pass", safe_fallback: "pass" },
          })
        : cell(required),
    );
    const outcome = validateSafariExecutionRecord(validRecord(cells), procedure);
    expect(outcome.valid).toBe(false);
  });

  it("rejects result fail when every required flow passed", () => {
    const cells = SAFARI_REQUIRED_CELLS.map((required) =>
      required.major_slot === "current-stable"
        ? cell({
            ...required,
            result: "fail",
            flows: { guided: "pass", compact: "pass", safe_fallback: "pass" },
          })
        : cell(required),
    );
    const outcome = validateSafariExecutionRecord(validRecord(cells), procedure);
    expect(outcome.valid).toBe(false);
  });

  it("rejects a cell rc_image_digest that does not match the top-level digest", () => {
    const cells = SAFARI_REQUIRED_CELLS.map((required) =>
      required.major_slot === "current-stable"
        ? cell({ ...required, rc_image_digest: OTHER_DIGEST })
        : cell(required),
    );
    const outcome = validateSafariExecutionRecord(validRecord(cells), procedure);
    expect(outcome.valid).toBe(false);
    if (outcome.valid) {
      throw new Error("expected digest mismatch rejection");
    }
    expect(outcome.errors.join("\n")).toMatch(/rc_image_digest must equal the top-level/);
  });

  it("rejects Chromium, Chrome, Edge, Firefox, WebKit, Playwright, Technology Preview, and arbitrary non-Safari browser_name values", () => {
    expect(ALLOWED_SAFARI_BROWSER_NAMES).toEqual(["Safari", "Apple Safari"]);
    const rejected = [
      "Chromium",
      "Chrome",
      "Google Chrome",
      "Edge",
      "Microsoft Edge",
      "Firefox",
      "Mozilla Firefox",
      "WebKit",
      "Playwright",
      "Playwright WebKit",
      "Technology Preview",
      "Safari Technology Preview",
      "Opera",
      "Brave",
      "Not Safari",
    ];
    for (const browserName of rejected) {
      expectRejectedBrowserName(browserName);
    }
  });

  it("rejects Playwright WebKit product names and non-macOS hosts", () => {
    const webkitCells = SAFARI_REQUIRED_CELLS.map((required) =>
      cell({ ...required, browser_name: "Playwright WebKit" }),
    );
    const webkitOutcome = validateSafariExecutionRecord(
      validRecord(webkitCells),
      procedure,
    );
    expect(webkitOutcome.valid).toBe(false);
    if (webkitOutcome.valid) {
      throw new Error("expected WebKit product rejection");
    }
    expect(webkitOutcome.errors.join("\n")).toMatch(/real Apple Safari/);

    const linuxCells = SAFARI_REQUIRED_CELLS.map((required) =>
      cell({ ...required, os_name: "Linux" }),
    );
    const linuxOutcome = validateSafariExecutionRecord(
      validRecord(linuxCells),
      procedure,
    );
    expect(linuxOutcome.valid).toBe(false);

    const macosWrongProvider = SAFARI_REQUIRED_CELLS.map((required) =>
      cell({ ...required, host_kind: "macos", provider_name: "browserstack" }),
    );
    expect(
      validateSafariExecutionRecord(validRecord(macosWrongProvider), procedure)
        .valid,
    ).toBe(false);
  });

  it("compiles the procedure schema with AJV independently of the digest companion check", () => {
    const schema = extractSafariExecutionRecordSchema(procedure);
    const ajv = new Ajv2020({ allErrors: true, strict: true });
    addFormats(ajv);
    const validate = ajv.compile(schema);
    expect(validate(validRecord())).toBe(true);

    const duplicates = cell({ product: "safari", major_slot: "current-stable" });
    expect(validate(validRecord([duplicates, duplicates]))).toBe(false);

    const passWithFailedFlow = SAFARI_REQUIRED_CELLS.map((required) =>
      required.major_slot === "current-stable"
        ? cell({
            ...required,
            result: "pass",
            flows: { guided: "fail", compact: "pass", safe_fallback: "pass" },
          })
        : cell(required),
    );
    expect(validate(validRecord(passWithFailedFlow))).toBe(false);

    const chromeCells = SAFARI_REQUIRED_CELLS.map((required) =>
      cell({ ...required, browser_name: "Chrome" }),
    );
    expect(validate(validRecord(chromeCells))).toBe(false);
  });
});

describe("Safari procedure is Safari.app keyboard, not Playwright", () => {
  it("does not add Safari release-evidence projects to the T241 supporting config", () => {
    const names = (playwrightConfig.projects ?? []).map((project) => project.name);
    expect(names).toEqual(["chromium", "firefox", "webkit"]);
    expect(names).not.toEqual(
      expect.arrayContaining(["safari-current-stable", "safari-previous-stable"]),
    );
    const supportingWebKit = playwrightConfig.projects?.find(
      (project) => project.name === "webkit",
    );
    expect(supportingWebKit?.metadata).toEqual({
      evidenceRole: "supporting-automation-only",
    });
    expect(supportingWebKit?.use?.channel).toBeUndefined();
    expect(supportingWebKit?.use?.connectOptions).toBeUndefined();
  });

  it("prescribes Safari.app keyboard execution and forbids a Playwright Safari route", () => {
    expect(procedure).toContain("Safari.app");
    expect(procedure).toContain("keyboard");
    expect(procedure).toContain("Playwright WebKit");
    expect(procedure).toContain("supporting automation only");
    expect(procedure).toContain("research.md §14");
    expect(procedure).toContain("validateSafariExecutionRecord");
    expect(procedure).toContain("minContains");
    expect(procedure).toContain("approved-provider");
    expect(procedure).toContain('"enum": ["Safari", "Apple Safari"]');
    expect(procedure).toContain(RC_SYNTHETIC_TOKEN_ENV.guided);
    expect(procedure).toContain(RC_SYNTHETIC_TOKEN_ENV.compact);
    expect(procedure).toContain(RC_SYNTHETIC_TOKEN_ENV.safeFallback);
    expect(procedure).toMatch(/"guided"/);
    expect(procedure).toMatch(/"compact"/);
    expect(procedure).toMatch(/"safe_fallback"/);
    expect(procedure).not.toContain("playwright.safari.rc.config.ts");
    expect(procedure).not.toContain("safari-rc-playwright.ts");
    expect(procedure).not.toContain("tests/browser-matrix/safari-rc.spec.ts");
    expect(procedure).toContain("Do not run\n`npx playwright test` against these cells");
    const playwrightInvocations = [
      ...procedure.matchAll(/```bash\n([\s\S]*?)```/g),
    ]
      .map((match) => match[1] ?? "")
      .filter((block) => /npx playwright test/.test(block));
    expect(playwrightInvocations).toEqual([]);
    expect(procedure).toContain("There is no Playwright Path A");
  });
});
