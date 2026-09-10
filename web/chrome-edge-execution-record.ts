import Ajv2020 from "ajv/dist/2020.js";
import addFormats from "ajv-formats";
import type { ErrorObject } from "ajv";

/**
 * Companion validator for T242 Chrome/Edge execution records (T320 fills them).
 *
 * Compiles the Draft 2020-12 schema from `artifacts/browser/chrome-edge-procedure.md`
 * and additionally requires every cell `rc_image_digest` to equal the top-level
 * digest when both are present. JSON Schema cannot express that cross-field
 * equality without non-standard keywords.
 */

export const CHROME_EDGE_REQUIRED_CELLS = [
  { product: "chrome", major_slot: "current-stable" },
  { product: "chrome", major_slot: "previous-stable" },
  { product: "edge", major_slot: "current-stable" },
  { product: "edge", major_slot: "previous-stable" },
] as const;

export type ChromeEdgeExecutionRecordValidation =
  | { valid: true }
  | { valid: false; errors: string[] };

const SCHEMA_FENCE = /```json\n([\s\S]*?)\n```/;

export function extractChromeEdgeExecutionRecordSchema(
  procedureMarkdown: string,
): object {
  const match = SCHEMA_FENCE.exec(procedureMarkdown);
  if (match === null || match[1] === undefined) {
    throw new Error(
      "artifacts/browser/chrome-edge-procedure.md must contain a JSON Schema fence.",
    );
  }
  return JSON.parse(match[1]) as object;
}

function formatAjvError(error: ErrorObject): string {
  const path = error.instancePath.length > 0 ? error.instancePath : "/";
  return `${path} ${error.message ?? "schema violation"}`;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function digestMismatchErrors(record: unknown): string[] {
  if (!isRecord(record)) {
    return [];
  }
  const topDigest = record.rc_image_digest;
  const cells = record.cells;
  if (typeof topDigest !== "string" || !Array.isArray(cells)) {
    return [];
  }
  const errors: string[] = [];
  for (const [index, cell] of cells.entries()) {
    if (!isRecord(cell)) {
      continue;
    }
    if (
      typeof cell.rc_image_digest === "string" &&
      cell.rc_image_digest !== topDigest
    ) {
      errors.push(
        `/cells/${index}/rc_image_digest must equal the top-level rc_image_digest`,
      );
    }
  }
  return errors;
}

export function validateChromeEdgeExecutionRecord(
  record: unknown,
  procedureMarkdown: string,
): ChromeEdgeExecutionRecordValidation {
  const schema = extractChromeEdgeExecutionRecordSchema(procedureMarkdown);
  const ajv = new Ajv2020({ allErrors: true, strict: true });
  addFormats(ajv);
  const validate = ajv.compile(schema);
  const schemaOk = validate(record);
  const errors: string[] = [];
  if (!schemaOk) {
    for (const error of validate.errors ?? []) {
      errors.push(formatAjvError(error));
    }
  }
  errors.push(...digestMismatchErrors(record));
  if (errors.length > 0) {
    return { valid: false, errors };
  }
  return { valid: true };
}
