import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import Ajv2020 from "ajv/dist/2020.js";
import addFormats from "ajv-formats";
import { describe, expect, it } from "vitest";
import {
  CHROME_EDGE_REQUIRED_CELLS,
  extractChromeEdgeExecutionRecordSchema,
  validateChromeEdgeExecutionRecord,
} from "../../chrome-edge-execution-record";

const DIGEST =
  "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER_DIGEST =
  "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

const procedure = readFileSync(
  join(
    dirname(fileURLToPath(import.meta.url)),
    "../../../artifacts/browser/chrome-edge-procedure.md",
  ),
  "utf8",
);

type FlowResult = "pass" | "fail";

function cell(overrides: {
  product: "chrome" | "edge";
  major_slot: "current-stable" | "previous-stable";
  result?: FlowResult;
  flows?: {
    guided: FlowResult;
    compact: FlowResult;
    safe_fallback: FlowResult;
  };
  rc_image_digest?: string;
}): Record<string, unknown> {
  const result = overrides.result ?? "pass";
  const flows = overrides.flows ?? {
    guided: "pass" as const,
    compact: "pass" as const,
    safe_fallback: "pass" as const,
  };
  return {
    product: overrides.product,
    major_slot: overrides.major_slot,
    browser_name: overrides.product === "chrome" ? "Google Chrome" : "Microsoft Edge",
    browser_version: "1.0.0.0",
    os_name: "Linux",
    os_version: "1",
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
  cells: ReturnType<typeof cell>[] = CHROME_EDGE_REQUIRED_CELLS.map((required) =>
    cell(required),
  ),
): Record<string, unknown> {
  return {
    schema_version: "chrome-edge-execution/1",
    procedure_ref: "artifacts/browser/chrome-edge-procedure.md",
    rc_image_digest: DIGEST,
    executed_on: "2026-09-10",
    cells,
  };
}

describe("Chrome/Edge execution record schema and companion validator", () => {
  it("accepts the four-cell Cartesian product when every flow and digest matches", () => {
    const outcome = validateChromeEdgeExecutionRecord(validRecord(), procedure);
    expect(outcome).toEqual({ valid: true });
  });

  it("accepts a cell fail when a required flow failed", () => {
    const cells = CHROME_EDGE_REQUIRED_CELLS.map((required) =>
      required.product === "edge" && required.major_slot === "previous-stable"
        ? cell({
            ...required,
            result: "fail",
            flows: { guided: "pass", compact: "fail", safe_fallback: "pass" },
          })
        : cell(required),
    );
    expect(validateChromeEdgeExecutionRecord(validRecord(cells), procedure)).toEqual({
      valid: true,
    });
  });

  it("rejects four duplicate chrome/current-stable cells", () => {
    const duplicate = cell({
      product: "chrome",
      major_slot: "current-stable",
    });
    const outcome = validateChromeEdgeExecutionRecord(
      validRecord([duplicate, duplicate, duplicate, duplicate]),
      procedure,
    );
    expect(outcome.valid).toBe(false);
    if (outcome.valid) {
      throw new Error("expected schema rejection");
    }
    expect(outcome.errors.some((error) => /must NOT contain more than 1/i.test(error) || /contains/i.test(error) || /must contain at least/i.test(error))).toBe(
      true,
    );
  });

  it("rejects result pass when a required flow failed", () => {
    const cells = CHROME_EDGE_REQUIRED_CELLS.map((required) =>
      required.product === "chrome" && required.major_slot === "current-stable"
        ? cell({
            ...required,
            result: "pass",
            flows: { guided: "fail", compact: "pass", safe_fallback: "pass" },
          })
        : cell(required),
    );
    const outcome = validateChromeEdgeExecutionRecord(validRecord(cells), procedure);
    expect(outcome.valid).toBe(false);
  });

  it("rejects result fail when every required flow passed", () => {
    const cells = CHROME_EDGE_REQUIRED_CELLS.map((required) =>
      required.product === "chrome" && required.major_slot === "current-stable"
        ? cell({
            ...required,
            result: "fail",
            flows: { guided: "pass", compact: "pass", safe_fallback: "pass" },
          })
        : cell(required),
    );
    const outcome = validateChromeEdgeExecutionRecord(validRecord(cells), procedure);
    expect(outcome.valid).toBe(false);
  });

  it("rejects a cell rc_image_digest that does not match the top-level digest", () => {
    const cells = CHROME_EDGE_REQUIRED_CELLS.map((required) =>
      required.product === "edge" && required.major_slot === "current-stable"
        ? cell({ ...required, rc_image_digest: OTHER_DIGEST })
        : cell(required),
    );
    const outcome = validateChromeEdgeExecutionRecord(validRecord(cells), procedure);
    expect(outcome.valid).toBe(false);
    if (outcome.valid) {
      throw new Error("expected digest mismatch rejection");
    }
    expect(outcome.errors.join("\n")).toMatch(/rc_image_digest must equal the top-level/);
  });

  it("accepts the filled T320 execution record in artifacts/browser/chrome-edge-execution.md", () => {
    const executionMarkdown = readFileSync(
      join(
        dirname(fileURLToPath(import.meta.url)),
        "../../../artifacts/browser/chrome-edge-execution.md",
      ),
      "utf8",
    );
    const match = /```json\n([\s\S]*?)\n```/.exec(executionMarkdown);
    expect(match).not.toBeNull();
    const record = JSON.parse(match?.[1] ?? "null") as Record<string, unknown>;
    expect(record.schema_version).toBe("chrome-edge-execution/1");
    expect(executionMarkdown).not.toMatch(/_unexecuted_/);
    expect(validateChromeEdgeExecutionRecord(record, procedure)).toEqual({
      valid: true,
    });
  });

  it("compiles the procedure schema with AJV independently of the digest companion check", () => {
    const schema = extractChromeEdgeExecutionRecordSchema(procedure);
    const ajv = new Ajv2020({ allErrors: true, strict: true });
    addFormats(ajv);
    const validate = ajv.compile(schema);
    expect(validate(validRecord())).toBe(true);

    const duplicates = cell({ product: "chrome", major_slot: "current-stable" });
    expect(
      validate(validRecord([duplicates, duplicates, duplicates, duplicates])),
    ).toBe(false);

    const passWithFailedFlow = CHROME_EDGE_REQUIRED_CELLS.map((required) =>
      required.product === "chrome" && required.major_slot === "current-stable"
        ? cell({
            ...required,
            result: "pass",
            flows: { guided: "fail", compact: "pass", safe_fallback: "pass" },
          })
        : cell(required),
    );
    expect(validate(validRecord(passWithFailedFlow))).toBe(false);
  });
});
