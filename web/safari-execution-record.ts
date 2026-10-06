import Ajv2020 from "ajv/dist/2020.js";
import addFormats from "ajv-formats";
import type { ErrorObject } from "ajv";

/**
 * Companion validator for T244 Safari execution records (an external operator fills them after the T322 handoff).
 *
 * Compiles the Draft 2020-12 schema from `artifacts/browser/safari-procedure.md`
 * and additionally requires every cell `rc_image_digest` to equal the top-level
 * digest when both are present, requires `browser_name` to be real Apple Safari,
 * and rejects WebKit/Playwright provider names. JSON Schema cannot express that
 * cross-field digest equality or case-insensitive product bans without
 * non-standard keywords.
 */

export const SAFARI_REQUIRED_CELLS = [
  { product: "safari", major_slot: "current-stable" },
  { product: "safari", major_slot: "previous-stable" },
] as const;

export const ALLOWED_SAFARI_BROWSER_NAMES = ["Safari", "Apple Safari"] as const;

export type SafariExecutionRecordValidation =
  | { valid: true }
  | { valid: false; errors: string[] };

const SCHEMA_FENCE = /```json\n([\s\S]*?)\n```/;

const REAL_APPLE_SAFARI_BROWSER_NAME = /^(apple\s+)?safari$/i;

const FORBIDDEN_NON_SAFARI_BROWSER =
  /\b(chromium|chrome|msedge|edge|firefox|webkit|playwright|technology\s*preview)\b/i;

const FORBIDDEN_SAFARI_PROVIDER = /webkit|playwright|technology preview/i;

export function extractSafariExecutionRecordSchema(
  procedureMarkdown: string,
): object {
  const match = SCHEMA_FENCE.exec(procedureMarkdown);
  if (match === null || match[1] === undefined) {
    throw new Error(
      "artifacts/browser/safari-procedure.md must contain a JSON Schema fence.",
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

function isRealAppleSafariBrowserName(name: string): boolean {
  const trimmed = name.trim();
  if (!REAL_APPLE_SAFARI_BROWSER_NAME.test(trimmed)) {
    return false;
  }
  return !FORBIDDEN_NON_SAFARI_BROWSER.test(trimmed);
}

function safariProductErrors(record: unknown): string[] {
  if (!isRecord(record) || !Array.isArray(record.cells)) {
    return [];
  }
  const errors: string[] = [];
  for (const [index, cell] of record.cells.entries()) {
    if (!isRecord(cell)) {
      continue;
    }
    if (typeof cell.browser_name === "string") {
      if (!isRealAppleSafariBrowserName(cell.browser_name)) {
        errors.push(
          `/cells/${index}/browser_name must be real Apple Safari (Safari or Apple Safari), not Chromium, Chrome, Edge, Firefox, WebKit, Playwright, Technology Preview, or another non-Safari product`,
        );
      }
    }
    if (
      typeof cell.provider_name === "string" &&
      FORBIDDEN_SAFARI_PROVIDER.test(cell.provider_name)
    ) {
      errors.push(
        `/cells/${index}/provider_name must not name WebKit or Playwright as the Safari host`,
      );
    }
  }
  return errors;
}

export function validateSafariExecutionRecord(
  record: unknown,
  procedureMarkdown: string,
): SafariExecutionRecordValidation {
  const schema = extractSafariExecutionRecordSchema(procedureMarkdown);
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
  errors.push(...safariProductErrors(record));
  if (errors.length > 0) {
    return { valid: false, errors };
  }
  return { valid: true };
}
