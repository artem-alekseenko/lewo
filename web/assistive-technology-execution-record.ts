import Ajv2020 from "ajv/dist/2020.js";
import addFormats from "ajv-formats";
import type { ErrorObject } from "ajv";

/**
 * Companion validator for T245 assistive-technology execution records
 * (an external human operator fills them after the T323 handoff).
 *
 * Compiles the Draft 2020-12 schema from
 * `artifacts/browser/assistive-technology-procedure.md` and additionally
 * requires every cell `rc_image_digest` to equal the top-level digest when
 * both are present, rejects Playwright / axe-core / WebKit product names, and
 * rejects empty, whitespace-only, case-insensitive, or whitespace-padded copies
 * of declared version placeholders (`_unexecuted_`, `generic`, `placeholder`)
 * on AT, browser, OS, and fixture versions. JSON Schema cannot express that
 * cross-field digest equality or case-insensitive product / placeholder bans
 * without non-standard keywords. The schema `pattern` already requires a
 * non-whitespace character; the companion still trims before the placeholder
 * comparison so padded copies cannot slip through.
 */

export const ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS = [
  {
    cell_id: "nvda-chrome-windows",
    at_product: "nvda",
    browser_product: "chrome",
  },
  {
    cell_id: "nvda-firefox-windows",
    at_product: "nvda",
    browser_product: "firefox",
  },
  {
    cell_id: "narrator-edge-windows",
    at_product: "narrator",
    browser_product: "edge",
  },
  {
    cell_id: "voiceover-safari-macos",
    at_product: "voiceover",
    browser_product: "safari",
  },
] as const;

export type AssistiveTechnologyExecutionRecordValidation =
  | { valid: true }
  | { valid: false; errors: string[] };

const SCHEMA_FENCE = /```json\n([\s\S]*?)\n```/;

const FORBIDDEN_AT_OR_BROWSER =
  /\b(playwright|axe(?:-core)?|webkit|chromium|chromevox|jaws|talkback|orca)\b/i;

const DECLARED_VERSION_PLACEHOLDERS = new Set([
  "_unexecuted_",
  "generic",
  "placeholder",
]);

const OBSERVED_VERSION_FIELDS = [
  "at_version",
  "browser_version",
  "os_version",
  "fixture_version",
] as const;

export function extractAssistiveTechnologyExecutionRecordSchema(
  procedureMarkdown: string,
): object {
  const match = SCHEMA_FENCE.exec(procedureMarkdown);
  if (match === null || match[1] === undefined) {
    throw new Error(
      "artifacts/browser/assistive-technology-procedure.md must contain a JSON Schema fence.",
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

function placeholderVersionErrors(record: unknown): string[] {
  if (!isRecord(record) || !Array.isArray(record.cells)) {
    return [];
  }
  const errors: string[] = [];
  for (const [index, cell] of record.cells.entries()) {
    if (!isRecord(cell)) {
      continue;
    }
    for (const field of OBSERVED_VERSION_FIELDS) {
      const value = cell[field];
      if (typeof value !== "string") {
        continue;
      }
      const trimmed = value.trim();
      if (trimmed.length === 0) {
        errors.push(
          `/cells/${index}/${field} must be the exact observed version, not empty or whitespace-only`,
        );
        continue;
      }
      if (DECLARED_VERSION_PLACEHOLDERS.has(trimmed.toLowerCase())) {
        errors.push(
          `/cells/${index}/${field} must be the exact observed version, not a placeholder or generic value`,
        );
      }
    }
  }
  return errors;
}

function forbiddenProductErrors(record: unknown): string[] {
  if (!isRecord(record) || !Array.isArray(record.cells)) {
    return [];
  }
  const errors: string[] = [];
  for (const [index, cell] of record.cells.entries()) {
    if (!isRecord(cell)) {
      continue;
    }
    if (
      typeof cell.at_name === "string" &&
      FORBIDDEN_AT_OR_BROWSER.test(cell.at_name)
    ) {
      errors.push(
        `/cells/${index}/at_name must be the recorded screen-reader product (NVDA, Narrator, or VoiceOver), not Playwright, axe-core, WebKit, Chromium, or another non-matrix AT`,
      );
    }
    if (
      typeof cell.browser_name === "string" &&
      FORBIDDEN_AT_OR_BROWSER.test(cell.browser_name)
    ) {
      errors.push(
        `/cells/${index}/browser_name must be a real matrix browser (Google Chrome, Mozilla Firefox, Microsoft Edge, or Safari), not Playwright, WebKit, or Chromium`,
      );
    }
  }
  return errors;
}

export function validateAssistiveTechnologyExecutionRecord(
  record: unknown,
  procedureMarkdown: string,
): AssistiveTechnologyExecutionRecordValidation {
  const schema = extractAssistiveTechnologyExecutionRecordSchema(
    procedureMarkdown,
  );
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
  errors.push(...forbiddenProductErrors(record));
  errors.push(...placeholderVersionErrors(record));
  if (errors.length > 0) {
    return { valid: false, errors };
  }
  return { valid: true };
}
