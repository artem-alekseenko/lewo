import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import Ajv2020 from "ajv/dist/2020.js";
import addFormats from "ajv-formats";
import { describe, expect, it } from "vitest";
import playwrightConfig from "../../playwright.config";
import {
  ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS,
  extractAssistiveTechnologyExecutionRecordSchema,
  validateAssistiveTechnologyExecutionRecord,
} from "../../assistive-technology-execution-record";
import { RC_SYNTHETIC_TOKEN_ENV } from "../browser-matrix/rc-stack";

const DIGEST =
  "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER_DIGEST =
  "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

const procedure = readFileSync(
  join(
    dirname(fileURLToPath(import.meta.url)),
    "../../../artifacts/browser/assistive-technology-procedure.md",
  ),
  "utf8",
);

type FlowResult = "pass" | "fail";
type RequiredCell = (typeof ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS)[number];
type CellId = RequiredCell["cell_id"];
type AtProduct = RequiredCell["at_product"];
type BrowserProduct = RequiredCell["browser_product"];

function namesFor(cellId: CellId): {
  at_name: string;
  browser_name: string;
  os_name: "Windows" | "macOS";
} {
  switch (cellId) {
    case "nvda-chrome-windows":
      return {
        at_name: "NVDA",
        browser_name: "Google Chrome",
        os_name: "Windows",
      };
    case "nvda-firefox-windows":
      return {
        at_name: "NVDA",
        browser_name: "Mozilla Firefox",
        os_name: "Windows",
      };
    case "narrator-edge-windows":
      return {
        at_name: "Narrator",
        browser_name: "Microsoft Edge",
        os_name: "Windows",
      };
    case "voiceover-safari-macos":
      return {
        at_name: "VoiceOver",
        browser_name: "Safari",
        os_name: "macOS",
      };
  }
}

function cell(overrides: {
  cell_id: CellId;
  at_product: AtProduct;
  browser_product: BrowserProduct;
  result?: FlowResult;
  flows?: {
    guided: FlowResult;
    compact: FlowResult;
    safe_fallback: FlowResult;
  };
  rc_image_digest?: string;
  at_name?: string;
  at_version?: string;
  browser_name?: string;
  browser_version?: string;
  os_name?: string;
  os_version?: string;
  fixture_version?: string;
  defects?: string[];
}): Record<string, unknown> {
  const result = overrides.result ?? "pass";
  const flows = overrides.flows ?? {
    guided: "pass" as const,
    compact: "pass" as const,
    safe_fallback: "pass" as const,
  };
  const names = namesFor(overrides.cell_id);
  return {
    cell_id: overrides.cell_id,
    at_product: overrides.at_product,
    at_name: overrides.at_name ?? names.at_name,
    at_version: overrides.at_version ?? "2024.4",
    browser_product: overrides.browser_product,
    browser_name: overrides.browser_name ?? names.browser_name,
    browser_version: overrides.browser_version ?? "1.0.0",
    os_name: overrides.os_name ?? names.os_name,
    os_version: overrides.os_version ?? "1",
    rc_image_digest: overrides.rc_image_digest ?? DIGEST,
    fixture_version: overrides.fixture_version ?? "catalogue-v1",
    executed_on: "2026-09-10",
    result,
    flows,
    defects: overrides.defects ?? (result === "pass" ? [] : ["DEF-1"]),
    approved_exceptions: [],
  };
}

function requiredToCell(required: RequiredCell): Record<string, unknown> {
  return cell(required);
}

function validRecord(
  cells: Record<string, unknown>[] = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map(
    (required) => requiredToCell(required),
  ),
): Record<string, unknown> {
  return {
    schema_version: "assistive-technology-execution/1",
    procedure_ref: "artifacts/browser/assistive-technology-procedure.md",
    rc_image_digest: DIGEST,
    executed_on: "2026-09-10",
    cells,
  };
}

describe("Assistive-technology execution record schema and companion validator", () => {
  it("accepts the four recorded matrix cells when every flow and digest matches", () => {
    const outcome = validateAssistiveTechnologyExecutionRecord(
      validRecord(),
      procedure,
    );
    expect(outcome).toEqual({ valid: true });
  });

  it("accepts Microsoft Narrator and Apple Safari exact names", () => {
    const cells = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map((required) => {
      if (required.cell_id === "narrator-edge-windows") {
        return cell({ ...required, at_name: "Microsoft Narrator" });
      }
      if (required.cell_id === "voiceover-safari-macos") {
        return cell({
          ...required,
          at_name: "macOS VoiceOver",
          browser_name: "Apple Safari",
        });
      }
      return requiredToCell(required);
    });
    expect(
      validateAssistiveTechnologyExecutionRecord(validRecord(cells), procedure),
    ).toEqual({ valid: true });
  });

  it("accepts a cell fail when a required flow failed", () => {
    const cells = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map((required) =>
      required.cell_id === "nvda-firefox-windows"
        ? cell({
            ...required,
            result: "fail",
            flows: { guided: "pass", compact: "fail", safe_fallback: "pass" },
          })
        : requiredToCell(required),
    );
    expect(
      validateAssistiveTechnologyExecutionRecord(validRecord(cells), procedure),
    ).toEqual({ valid: true });
  });

  it("rejects four duplicate nvda-chrome-windows cells", () => {
    const duplicate = requiredToCell(ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS[0]);
    const outcome = validateAssistiveTechnologyExecutionRecord(
      validRecord([duplicate, duplicate, duplicate, duplicate]),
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
    const cells = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map((required) =>
      required.cell_id === "nvda-chrome-windows"
        ? cell({
            ...required,
            result: "pass",
            flows: { guided: "fail", compact: "pass", safe_fallback: "pass" },
          })
        : requiredToCell(required),
    );
    const outcome = validateAssistiveTechnologyExecutionRecord(
      validRecord(cells),
      procedure,
    );
    expect(outcome.valid).toBe(false);
  });

  it("rejects result fail when every required flow passed", () => {
    const cells = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map((required) =>
      required.cell_id === "nvda-chrome-windows"
        ? cell({
            ...required,
            result: "fail",
            flows: { guided: "pass", compact: "pass", safe_fallback: "pass" },
          })
        : requiredToCell(required),
    );
    const outcome = validateAssistiveTechnologyExecutionRecord(
      validRecord(cells),
      procedure,
    );
    expect(outcome.valid).toBe(false);
  });

  it("rejects a cell rc_image_digest that does not match the top-level digest", () => {
    const cells = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map((required) =>
      required.cell_id === "narrator-edge-windows"
        ? cell({ ...required, rc_image_digest: OTHER_DIGEST })
        : requiredToCell(required),
    );
    const outcome = validateAssistiveTechnologyExecutionRecord(
      validRecord(cells),
      procedure,
    );
    expect(outcome.valid).toBe(false);
    if (outcome.valid) {
      throw new Error("expected digest mismatch rejection");
    }
    expect(outcome.errors.join("\n")).toMatch(
      /rc_image_digest must equal the top-level/,
    );
  });

  it("rejects a swapped AT/browser pairing", () => {
    const cells = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map((required) =>
      required.cell_id === "nvda-chrome-windows"
        ? cell({
            ...required,
            at_product: "voiceover",
            at_name: "VoiceOver",
            browser_product: "safari",
            browser_name: "Safari",
            os_name: "macOS",
          })
        : requiredToCell(required),
    );
    const outcome = validateAssistiveTechnologyExecutionRecord(
      validRecord(cells),
      procedure,
    );
    expect(outcome.valid).toBe(false);
  });

  it("rejects missing exact AT version", () => {
    const cells = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map((required) =>
      required.cell_id === "nvda-chrome-windows"
        ? cell({ ...required, at_version: "" })
        : requiredToCell(required),
    );
    const outcome = validateAssistiveTechnologyExecutionRecord(
      validRecord(cells),
      procedure,
    );
    expect(outcome.valid).toBe(false);
  });

  it("rejects whitespace-only observed versions on every version field", () => {
    const whitespaceOnly: Array<{
      at_version?: string;
      browser_version?: string;
      os_version?: string;
      fixture_version?: string;
    }> = [
      { at_version: " " },
      { browser_version: " " },
      { os_version: " " },
      { fixture_version: " " },
      { at_version: "\t" },
      { browser_version: " \t " },
      { os_version: "\n" },
      { fixture_version: "  " },
    ];
    const schema = extractAssistiveTechnologyExecutionRecordSchema(procedure);
    const ajv = new Ajv2020({ allErrors: true, strict: true });
    addFormats(ajv);
    const validate = ajv.compile(schema);
    for (const whitespace of whitespaceOnly) {
      const cells = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map((required) =>
        required.cell_id === "nvda-chrome-windows"
          ? cell({ ...required, ...whitespace })
          : requiredToCell(required),
      );
      const record = validRecord(cells);
      expect(validate(record)).toBe(false);
      const outcome = validateAssistiveTechnologyExecutionRecord(
        record,
        procedure,
      );
      expect(outcome.valid).toBe(false);
      if (outcome.valid) {
        throw new Error(
          `expected rejection of whitespace-only versions ${JSON.stringify(whitespace)}`,
        );
      }
      expect(outcome.errors.join("\n")).toMatch(
        /must be the exact observed version|must match pattern|must NOT be valid/i,
      );
    }
  });

  it("rejects _unexecuted_ and other declared placeholder versions", () => {
    const placeholders: Array<{
      at_version?: string;
      browser_version?: string;
      os_version?: string;
      fixture_version?: string;
    }> = [
      { at_version: "_unexecuted_" },
      { browser_version: "_unexecuted_" },
      { os_version: "_unexecuted_" },
      { fixture_version: "_unexecuted_" },
      { at_version: "generic" },
      { browser_version: "placeholder" },
      { os_version: " _UNEXECUTED_ " },
      { fixture_version: "generic" },
      { fixture_version: "placeholder" },
      { fixture_version: " _UNEXECUTED_ " },
      { fixture_version: " Placeholder " },
    ];
    for (const placeholder of placeholders) {
      const cells = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map((required) =>
        required.cell_id === "nvda-chrome-windows"
          ? cell({ ...required, ...placeholder })
          : requiredToCell(required),
      );
      const outcome = validateAssistiveTechnologyExecutionRecord(
        validRecord(cells),
        procedure,
      );
      expect(outcome.valid).toBe(false);
      if (outcome.valid) {
        throw new Error(
          `expected rejection of placeholder versions ${JSON.stringify(placeholder)}`,
        );
      }
      expect(outcome.errors.join("\n")).toMatch(
        /must be the exact observed version|must NOT be valid|must match a schema in not/i,
      );
    }
  });

  it("rejects a failed cell containing an empty defects array", () => {
    const cells = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map((required) =>
      required.cell_id === "nvda-firefox-windows"
        ? cell({
            ...required,
            result: "fail",
            flows: { guided: "pass", compact: "fail", safe_fallback: "pass" },
            defects: [],
          })
        : requiredToCell(required),
    );
    const outcome = validateAssistiveTechnologyExecutionRecord(
      validRecord(cells),
      procedure,
    );
    expect(outcome.valid).toBe(false);
    if (outcome.valid) {
      throw new Error("expected empty-defects fail rejection");
    }
    expect(outcome.errors.join("\n")).toMatch(
      /must NOT have fewer than 1 items|minItems|must have required property 'defects'/i,
    );
  });

  it("rejects Playwright and axe-core as AT names", () => {
    for (const atName of ["Playwright", "axe-core"]) {
      const cells = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map((required) =>
        required.cell_id === "nvda-chrome-windows"
          ? cell({ ...required, at_name: atName })
          : requiredToCell(required),
      );
      const outcome = validateAssistiveTechnologyExecutionRecord(
        validRecord(cells),
        procedure,
      );
      expect(outcome.valid).toBe(false);
      if (outcome.valid) {
        throw new Error(`expected rejection of at_name ${atName}`);
      }
      expect(outcome.errors.join("\n")).toMatch(
        /must be the recorded screen-reader product|must be equal to constant|must be equal to one of the allowed values/i,
      );
    }
  });

  it("compiles the procedure schema with AJV independently of the digest companion check", () => {
    const schema = extractAssistiveTechnologyExecutionRecordSchema(procedure);
    const ajv = new Ajv2020({ allErrors: true, strict: true });
    addFormats(ajv);
    const validate = ajv.compile(schema);
    expect(validate(validRecord())).toBe(true);

    const duplicates = requiredToCell(ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS[0]);
    expect(
      validate(
        validRecord([duplicates, duplicates, duplicates, duplicates]),
      ),
    ).toBe(false);

    const passWithFailedFlow = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map(
      (required) =>
        required.cell_id === "nvda-chrome-windows"
          ? cell({
              ...required,
              result: "pass",
              flows: { guided: "fail", compact: "pass", safe_fallback: "pass" },
            })
          : requiredToCell(required),
    );
    expect(validate(validRecord(passWithFailedFlow))).toBe(false);

    const unexecutedAtVersion = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map(
      (required) =>
        required.cell_id === "nvda-chrome-windows"
          ? cell({ ...required, at_version: "_unexecuted_" })
          : requiredToCell(required),
    );
    expect(validate(validRecord(unexecutedAtVersion))).toBe(false);

    const unexecutedFixtureVersion = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map(
      (required) =>
        required.cell_id === "nvda-chrome-windows"
          ? cell({ ...required, fixture_version: "_unexecuted_" })
          : requiredToCell(required),
    );
    expect(validate(validRecord(unexecutedFixtureVersion))).toBe(false);

    for (const field of [
      "at_version",
      "browser_version",
      "os_version",
      "fixture_version",
    ] as const) {
      const whitespaceOnlyVersion = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map(
        (required) =>
          required.cell_id === "nvda-chrome-windows"
            ? cell({ ...required, [field]: " " })
            : requiredToCell(required),
      );
      expect(validate(validRecord(whitespaceOnlyVersion))).toBe(false);
    }

    const failWithEmptyDefects = ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map(
      (required) =>
        required.cell_id === "nvda-firefox-windows"
          ? cell({
              ...required,
              result: "fail",
              flows: { guided: "pass", compact: "fail", safe_fallback: "pass" },
              defects: [],
            })
          : requiredToCell(required),
    );
    expect(validate(validRecord(failWithEmptyDefects))).toBe(false);
  });
});

describe("Assistive-technology procedure is manual AT evidence, not Playwright", () => {
  it("does not add AT release-evidence projects to the T241 supporting config", () => {
    const names = (playwrightConfig.projects ?? []).map((project) => project.name);
    expect(names).toEqual(["chromium", "firefox", "webkit"]);
    expect(names).not.toEqual(
      expect.arrayContaining([
        "nvda-chrome-windows",
        "voiceover-safari-macos",
      ]),
    );
  });

  it("requires exact browser, OS, and AT names and forbids a Playwright AT route", () => {
    expect(procedure).toContain("exact");
    expect(procedure).toContain("at_name");
    expect(procedure).toContain("at_version");
    expect(procedure).toContain("browser_name");
    expect(procedure).toContain("browser_version");
    expect(procedure).toContain("os_name");
    expect(procedure).toContain("os_version");
    expect(procedure).toContain("fixture_version");
    expect(procedure).toContain("FR-A11Y-002");
    expect(procedure).toContain("FR-A11Y-003");
    expect(procedure).toContain("FR-A11Y-004");
    expect(procedure).toContain("FR-A11Y-005");
    expect(procedure).toContain("AC-US5-002");
    expect(procedure).toContain("quickstart.md` §9");
    expect(procedure).toContain("validateAssistiveTechnologyExecutionRecord");
    expect(procedure).toContain("minContains");
    expect(procedure).toContain("observedVersion");
    expect(procedure).toContain("There is no Playwright Path A");
    expect(procedure).toContain("not execution evidence");
    expect(procedure).toContain(RC_SYNTHETIC_TOKEN_ENV.guided);
    expect(procedure).toContain(RC_SYNTHETIC_TOKEN_ENV.compact);
    expect(procedure).toContain(RC_SYNTHETIC_TOKEN_ENV.safeFallback);
    expect(procedure).toMatch(/"guided"/);
    expect(procedure).toMatch(/"compact"/);
    expect(procedure).toMatch(/"safe_fallback"/);
    expect(procedure).not.toContain("playwright.assistive-technology.rc.config.ts");
    expect(procedure).not.toContain(
      "tests/browser-matrix/assistive-technology-rc.spec.ts",
    );
    expect(procedure).toContain(
      "Do not run\n`npx playwright test` against these cells",
    );
    const playwrightInvocations = [
      ...procedure.matchAll(/```bash\n([\s\S]*?)```/g),
    ]
      .map((match) => match[1] ?? "")
      .filter((block) => /npx playwright test/.test(block));
    expect(playwrightInvocations).toEqual([]);
  });
});
