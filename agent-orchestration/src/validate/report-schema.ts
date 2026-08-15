import Ajv2020, {
  type AnySchema,
  type ErrorObject,
  type ValidateFunction,
} from "ajv/dist/2020.js";
import { sha256 } from "@noble/hashes/sha256";
import type {
  ReviewProtocolDecoderCategory,
  ReviewResultProtocolInspection,
} from "../contracts/reviewer-protocol.js";
import { loadKnownRuleIds } from "./known-rule-ids.js";
import { agentSchemaPath, readJsonFile } from "./paths.js";
import {
  ReportValidationRejection,
  rejectReviewResultProtocol,
  rejectValidation,
} from "./errors.js";

const SUPPORTED_SCHEMA_VERSION = "1.0.0";

type ReportKind = "implementation" | "review";

let implValidator: ValidateFunction | undefined;
let reviewValidator: ValidateFunction | undefined;

function createAjv(): Ajv2020 {
  return new Ajv2020({
    allErrors: true,
    strict: true,
    validateSchema: true,
  });
}

function loadImplementationValidator(): ValidateFunction {
  if (implValidator) {
    return implValidator;
  }
  const ajv = createAjv();
  // Compile the committed schema exactly — no runtime overlays.
  // Schema path is realpath-confined under `.agent` (fail closed on escape).
  const schema = readJsonFile(
    agentSchemaPath("implementation-report.schema.json"),
  ) as AnySchema;
  implValidator = ajv.compile(schema);
  return implValidator;
}

function loadReviewValidator(): ValidateFunction {
  if (reviewValidator) {
    return reviewValidator;
  }
  const ajv = createAjv();
  const schema = readJsonFile(
    agentSchemaPath("review-result.schema.json"),
  ) as AnySchema;
  reviewValidator = ajv.compile(schema);
  return reviewValidator;
}

/** Test-only: clear compiled schema validators after authority-root overrides. */
export function resetReportSchemaValidatorsForTests(): void {
  implValidator = undefined;
  reviewValidator = undefined;
}

function formatAjvErrors(errors: ErrorObject[] | null | undefined): string {
  if (!errors || errors.length === 0) {
    return "schema validation failed";
  }
  // Bounded: first error only; never include instance data.
  const first = errors[0]!;
  const pathLabel = first.instancePath || "/";
  return `schema invalid at ${pathLabel}: ${first.message ?? "failed"}`;
}

/** Python verifier semantics: meaningful non-empty text uses strip(). */
function isMeaningfulNonEmptyString(value: unknown): value is string {
  return typeof value === "string" && value.trim().length > 0;
}

/**
 * Python mapping_is_required: required absent => required.
 */
function mappingIsRequired(mapping: Record<string, unknown>): boolean {
  const required = mapping.required;
  if (required === undefined || required === null) {
    return true;
  }
  return required === true;
}

export function parseUtf8JsonObject(
  bytes: Uint8Array,
  kind: ReportKind,
): Record<string, unknown> {
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    if (kind === "review") {
      rejectReviewResultProtocol({
        reviewBytes: bytes,
        failureClass: "malformed_json",
        categories: [],
        message: "review report: malformed UTF-8",
      });
    }
    rejectValidation(
      "implementation_report_invalid",
      "implementation report: malformed UTF-8",
    );
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(text) as unknown;
  } catch {
    if (kind === "review") {
      rejectReviewResultProtocol({
        reviewBytes: bytes,
        failureClass: "malformed_json",
        categories: [],
        message: "review report: malformed JSON",
      });
    }
    rejectValidation(
      "implementation_report_invalid",
      "implementation report: malformed JSON",
    );
  }
  if (
    parsed === null ||
    typeof parsed !== "object" ||
    Array.isArray(parsed)
  ) {
    if (kind === "review") {
      rejectReviewResultProtocol({
        reviewBytes: bytes,
        failureClass: "schema_invalid",
        categories: ["schema_envelope"],
        message: "review report: root must be a JSON object",
      });
    }
    rejectValidation(
      "implementation_report_invalid",
      "implementation report: root must be a JSON object",
    );
  }
  return parsed as Record<string, unknown>;
}

export interface ParsedImplementationReport {
  schemaVersion: string;
  taskId: string;
  status: "completed" | "blocked";
  raw: Record<string, unknown>;
}

export interface ParsedReviewResult {
  schemaVersion: string;
  taskId: string;
  policyVersion: string;
  verdict: "accepted" | "changes_required" | "blocked";
  blockingFindingCount: number;
  raw: Record<string, unknown>;
}

export function validateImplementationReportBytes(
  bytes: Uint8Array,
): ParsedImplementationReport {
  const raw = parseUtf8JsonObject(bytes, "implementation");
  const validate = loadImplementationValidator();
  if (!validate(raw)) {
    rejectValidation(
      "implementation_report_invalid",
      formatAjvErrors(validate.errors),
    );
  }
  const crossFieldError = checkImplementationCrossFields(raw);
  if (crossFieldError !== undefined) {
    rejectValidation("implementation_report_invalid", crossFieldError);
  }
  const schemaVersion = raw.schema_version;
  const taskId = raw.task_id;
  const status = raw.status;
  if (schemaVersion !== SUPPORTED_SCHEMA_VERSION) {
    rejectValidation(
      "implementation_report_invalid",
      `unsupported schema_version`,
    );
  }
  if (typeof taskId !== "string" || taskId.length === 0) {
    rejectValidation(
      "implementation_report_invalid",
      "task_id must be a non-empty string",
    );
  }
  if (status !== "completed" && status !== "blocked") {
    rejectValidation(
      "implementation_report_invalid",
      "status must be completed or blocked",
    );
  }
  return {
    schemaVersion,
    taskId,
    status,
    raw,
  };
}

export function validateReviewResultBytes(
  bytes: Uint8Array,
): ParsedReviewResult {
  const raw = parseUtf8JsonObject(bytes, "review");
  const validate = loadReviewValidator();
  if (!validate(raw)) {
    const categories = sortUniqueCategories(
      (validate.errors ?? []).map((err) => categoryFromAjvError(err)),
    );
    rejectReviewResultProtocol({
      reviewBytes: bytes,
      failureClass: "schema_invalid",
      categories: categories.length > 0 ? categories : ["unknown"],
      message: formatAjvErrors(validate.errors),
    });
  }
  const crossFieldError = checkReviewCrossFields(raw);
  if (crossFieldError !== undefined) {
    rejectReviewResultProtocol({
      reviewBytes: bytes,
      failureClass: "schema_invalid",
      categories: [categoryFromCrossFieldMessage(crossFieldError)],
      message: crossFieldError,
    });
  }
  const schemaVersion = raw.schema_version;
  const taskId = raw.task_id;
  const policyVersion = raw.policy_version;
  const verdict = raw.verdict;
  if (schemaVersion !== SUPPORTED_SCHEMA_VERSION) {
    rejectReviewResultProtocol({
      reviewBytes: bytes,
      failureClass: "schema_invalid",
      categories: ["schema_envelope"],
      message: "unsupported schema_version",
    });
  }
  if (typeof taskId !== "string" || taskId.length === 0) {
    rejectReviewResultProtocol({
      reviewBytes: bytes,
      failureClass: "schema_invalid",
      categories: ["task_identity"],
      message: "task_id must be a non-empty string",
    });
  }
  if (typeof policyVersion !== "string" || policyVersion.length === 0) {
    rejectReviewResultProtocol({
      reviewBytes: bytes,
      failureClass: "schema_invalid",
      categories: ["policy_version"],
      message: "policy_version must be a non-empty string",
    });
  }
  if (
    verdict !== "accepted" &&
    verdict !== "changes_required" &&
    verdict !== "blocked"
  ) {
    rejectReviewResultProtocol({
      reviewBytes: bytes,
      failureClass: "schema_invalid",
      categories: ["schema_envelope"],
      message: "invalid verdict",
    });
  }
  const findings = Array.isArray(raw.findings) ? raw.findings : [];
  let blockingFindingCount = 0;
  for (const finding of findings) {
    if (
      finding !== null &&
      typeof finding === "object" &&
      !Array.isArray(finding) &&
      (finding as { blocking?: unknown }).blocking === true
    ) {
      blockingFindingCount += 1;
    }
  }
  return {
    schemaVersion,
    taskId,
    policyVersion,
    verdict,
    blockingFindingCount,
    raw,
  };
}

function checkImplementationCrossFields(
  data: Record<string, unknown>,
): string | undefined {
  const status = data.status;
  const blockers = data.blockers;
  const commands = data.commands;
  const mappings = data.requirement_mapping;
  const git = data.git;
  const knownRuleIds = loadKnownRuleIds();

  if (!Array.isArray(blockers)) {
    return "blockers must be an array";
  }
  if (!Array.isArray(commands)) {
    return "commands must be an array";
  }
  if (!Array.isArray(mappings)) {
    return "requirement_mapping must be an array";
  }
  if (git === null || typeof git !== "object" || Array.isArray(git)) {
    return "git must be an object";
  }

  for (let index = 0; index < blockers.length; index += 1) {
    const blocker = blockers[index];
    if (blocker === null || typeof blocker !== "object" || Array.isArray(blocker)) {
      continue;
    }
    const ruleId = (blocker as { rule_id?: unknown }).rule_id;
    if (typeof ruleId === "string" && ruleId.length > 0 && !knownRuleIds.has(ruleId)) {
      return `blockers[${index}].rule_id is not a known rule ID`;
    }
  }

  const deviations = data.deviations;
  if (Array.isArray(deviations)) {
    for (let index = 0; index < deviations.length; index += 1) {
      const deviation = deviations[index];
      if (
        deviation === null ||
        typeof deviation !== "object" ||
        Array.isArray(deviation)
      ) {
        continue;
      }
      const ruleId = (deviation as { rule_id?: unknown }).rule_id;
      if (
        typeof ruleId === "string" &&
        ruleId.length > 0 &&
        !knownRuleIds.has(ruleId)
      ) {
        return `deviations[${index}].rule_id is not a known rule ID`;
      }
    }
  }

  const commandError = checkCommandEvidence(commands, "commands");
  if (commandError !== undefined) {
    return commandError;
  }

  const gitObj = git as Record<string, unknown>;
  if (gitObj.commit_created === true) {
    if (!isMeaningfulNonEmptyString(gitObj.commit_sha)) {
      return "git.commit_created is true but commit_sha is missing";
    }
  } else if (gitObj.commit_created === false) {
    if (
      gitObj.commit_sha !== null &&
      gitObj.commit_sha !== undefined &&
      gitObj.commit_sha !== ""
    ) {
      return "git.commit_created is false but commit_sha is present";
    }
  }

  if (status === "completed") {
    if (blockers.length > 0) {
      return "status completed requires blockers to be empty";
    }
    const term = checkRequiredCommandsPassed(commands, "commands", "status completed");
    if (term !== undefined) {
      return term;
    }
    for (const mapping of mappings) {
      if (mapping === null || typeof mapping !== "object" || Array.isArray(mapping)) {
        continue;
      }
      const m = mapping as Record<string, unknown>;
      if (m.satisfaction === "blocked" || m.satisfaction === "unsatisfied") {
        return "status completed forbids blocked/unsatisfied requirement_mapping";
      }
      // required absent => required (Python mapping_is_required)
      if (m.satisfaction === "partial" && mappingIsRequired(m)) {
        return "status completed forbids required partial requirement_mapping";
      }
    }
  }

  if (status === "blocked") {
    if (blockers.length < 1) {
      return "status blocked requires at least one blockers entry";
    }
    if (gitObj.commit_created !== false) {
      return "status blocked requires git.commit_created to remain false";
    }
  }

  return undefined;
}

function checkReviewCrossFields(
  data: Record<string, unknown>,
): string | undefined {
  const verdict = data.verdict;
  const findings = Array.isArray(data.findings) ? data.findings : [];
  const scopeViolations = Array.isArray(data.scope_violations)
    ? data.scope_violations
    : [];
  const externalBlockers = Array.isArray(data.external_blockers)
    ? data.external_blockers
    : [];
  const commands = Array.isArray(data.commands_reviewed)
    ? data.commands_reviewed
    : [];
  const knownRuleIds = loadKnownRuleIds();

  const commandError = checkCommandEvidence(commands, "commands_reviewed");
  if (commandError !== undefined) {
    return commandError;
  }

  let blockingCount = 0;
  for (let index = 0; index < findings.length; index += 1) {
    const finding = findings[index];
    if (
      finding !== null &&
      typeof finding === "object" &&
      !Array.isArray(finding)
    ) {
      const f = finding as Record<string, unknown>;
      if (f.blocking === true) {
        blockingCount += 1;
      }
      const ruleId = f.rule_id;
      if (typeof ruleId === "string" && ruleId.length > 0 && !knownRuleIds.has(ruleId)) {
        return `findings[${index}].rule_id is not a known rule ID`;
      }
    }
  }

  for (let index = 0; index < scopeViolations.length; index += 1) {
    const violation = scopeViolations[index];
    if (
      violation !== null &&
      typeof violation === "object" &&
      !Array.isArray(violation)
    ) {
      const ruleId = (violation as { rule_id?: unknown }).rule_id;
      if (typeof ruleId === "string" && ruleId.length > 0 && !knownRuleIds.has(ruleId)) {
        return `scope_violations[${index}].rule_id is not a known rule ID`;
      }
    }
  }

  for (let index = 0; index < externalBlockers.length; index += 1) {
    const blocker = externalBlockers[index];
    if (
      blocker !== null &&
      typeof blocker === "object" &&
      !Array.isArray(blocker)
    ) {
      const b = blocker as Record<string, unknown>;
      for (const field of ["description", "category", "rule_id"] as const) {
        if (!isMeaningfulNonEmptyString(b[field])) {
          return `external_blockers[${index}].${field} must be a non-empty string`;
        }
      }
      const ruleId = b.rule_id;
      if (typeof ruleId === "string" && ruleId.length > 0 && !knownRuleIds.has(ruleId)) {
        return `external_blockers[${index}].rule_id is not a known rule ID`;
      }
    }
  }

  const residualRisks = Array.isArray(data.residual_risks)
    ? data.residual_risks
    : [];
  for (let index = 0; index < residualRisks.length; index += 1) {
    const risk = residualRisks[index];
    if (risk === null || typeof risk !== "object" || Array.isArray(risk)) {
      continue;
    }
    const ruleId = (risk as { rule_id?: unknown }).rule_id;
    if (
      typeof ruleId === "string" &&
      ruleId.length > 0 &&
      !knownRuleIds.has(ruleId)
    ) {
      return `residual_risks[${index}].rule_id is not a known rule ID`;
    }
  }

  if (verdict === "accepted") {
    if (blockingCount > 0) {
      return "verdict accepted must not contain blocking findings";
    }
    if (scopeViolations.length > 0) {
      return "verdict accepted must not contain scope_violations";
    }
    if (externalBlockers.length > 0) {
      return "verdict accepted must not contain external_blockers";
    }
    return checkRequiredCommandsPassed(
      commands,
      "commands_reviewed",
      "verdict accepted",
    );
  }

  if (verdict === "changes_required") {
    if (blockingCount < 1) {
      return "verdict changes_required requires at least one blocking finding";
    }
    if (externalBlockers.length > 0) {
      return "verdict changes_required must not contain external_blockers";
    }
  }

  if (verdict === "blocked") {
    if (externalBlockers.length < 1) {
      return "verdict blocked requires a non-empty external_blockers array";
    }
  }

  return undefined;
}

function checkCommandEvidence(
  commands: unknown[],
  fieldName: string,
): string | undefined {
  for (let index = 0; index < commands.length; index += 1) {
    const command = commands[index];
    if (command === null || typeof command !== "object" || Array.isArray(command)) {
      return `${fieldName}[${index}] must be an object`;
    }
    const c = command as Record<string, unknown>;
    if (!("required" in c) || typeof c.required !== "boolean") {
      return `${fieldName}[${index}] field 'required' must be a boolean`;
    }
    const status = c.status;
    if (status === "passed") {
      if (c.exit_code !== 0) {
        return `${fieldName}[${index}] status passed requires exit_code 0`;
      }
      if (!isMeaningfulNonEmptyString(c.output_ref)) {
        return `${fieldName}[${index}] status passed requires non-empty output_ref`;
      }
    } else if (status === "failed") {
      if (typeof c.exit_code !== "number" || c.exit_code === 0) {
        return `${fieldName}[${index}] status failed requires non-zero exit_code`;
      }
      if (!isMeaningfulNonEmptyString(c.output_ref)) {
        return `${fieldName}[${index}] status failed requires non-empty output_ref`;
      }
    } else if (status === "not_run") {
      if (c.exit_code !== null) {
        return `${fieldName}[${index}] status not_run requires exit_code null`;
      }
      if (c.output_ref !== null) {
        return `${fieldName}[${index}] status not_run requires output_ref null`;
      }
      if (!isMeaningfulNonEmptyString(c.notes)) {
        return `${fieldName}[${index}] status not_run requires non-empty notes`;
      }
    }
  }
  return undefined;
}

function checkRequiredCommandsPassed(
  commands: unknown[],
  fieldName: string,
  context: string,
): string | undefined {
  if (commands.length < 1) {
    return `${context} requires ${fieldName} to contain at least one command`;
  }
  const requiredIndexes: number[] = [];
  for (let index = 0; index < commands.length; index += 1) {
    const command = commands[index];
    if (
      command !== null &&
      typeof command === "object" &&
      !Array.isArray(command) &&
      (command as { required?: unknown }).required === true
    ) {
      requiredIndexes.push(index);
    }
  }
  if (requiredIndexes.length === 0) {
    return `${context} requires at least one ${fieldName} entry with required: true`;
  }
  for (const index of requiredIndexes) {
    const command = commands[index] as Record<string, unknown>;
    if (command.status !== "passed") {
      return `${context} requires required ${fieldName}[${index}] to have status 'passed'`;
    }
  }
  return undefined;
}

function toSha256Hex(bytes: Uint8Array): string {
  const digest = sha256(bytes);
  let out = "";
  for (const b of digest) {
    out += b.toString(16).padStart(2, "0");
  }
  return out;
}

function categoryFromInstancePath(
  instancePath: string,
): ReviewProtocolDecoderCategory | null {
  if (instancePath.startsWith("/commands_reviewed")) {
    return "commands_reviewed";
  }
  if (instancePath.startsWith("/residual_risks")) {
    return "residual_risks";
  }
  if (instancePath.startsWith("/findings")) {
    return "findings";
  }
  if (instancePath.startsWith("/scope_violations")) {
    return "scope_violations";
  }
  if (instancePath.startsWith("/external_blockers")) {
    return "external_blockers";
  }
  if (instancePath.startsWith("/task_id")) {
    return "task_identity";
  }
  if (instancePath.startsWith("/policy_version")) {
    return "policy_version";
  }
  if (
    instancePath === "" ||
    instancePath === "/" ||
    instancePath.startsWith("/schema_version") ||
    instancePath.startsWith("/verdict") ||
    instancePath.startsWith("/summary")
  ) {
    return "schema_envelope";
  }
  return null;
}

function categoryFromAjvError(
  error: ErrorObject,
): ReviewProtocolDecoderCategory {
  const path = error.instancePath || "";
  // accepted → commands_reviewed must contain required:true
  if (
    error.keyword === "contains" &&
    path.startsWith("/commands_reviewed")
  ) {
    return "verdict_invariant";
  }
  // parent `if`/`then` for verdict-conditioned branches
  if (
    (error.keyword === "if" || error.keyword === "then") &&
    (path === "" || path === "/")
  ) {
    return "verdict_invariant";
  }
  const fromPath = categoryFromInstancePath(path);
  if (fromPath !== null) {
    return fromPath;
  }
  return "unknown";
}

function categoryFromCrossFieldMessage(
  message: string,
): ReviewProtocolDecoderCategory {
  if (
    message.startsWith("verdict ") ||
    message.includes("requires at least one commands_reviewed entry with required") ||
    message.includes("requires commands_reviewed to contain") ||
    message.includes("requires required commands_reviewed") ||
    message.includes("blocked implementation cannot be paired") ||
    message.includes("completed implementation cannot produce")
  ) {
    return "verdict_invariant";
  }
  if (message.startsWith("commands_reviewed") || message.includes("commands_reviewed[")) {
    return "commands_reviewed";
  }
  if (message.startsWith("residual_risks") || message.includes("residual_risks[")) {
    return "residual_risks";
  }
  if (message.startsWith("findings") || message.includes("findings[")) {
    return "findings";
  }
  if (
    message.startsWith("scope_violations") ||
    message.includes("scope_violations[")
  ) {
    return "scope_violations";
  }
  if (
    message.startsWith("external_blockers") ||
    message.includes("external_blockers[")
  ) {
    return "external_blockers";
  }
  if (message.includes("task_id")) {
    return "task_identity";
  }
  if (message.includes("policy_version") || message.includes("policyVersion")) {
    return "policy_version";
  }
  if (message.includes("schema_version") || message.includes("invalid verdict")) {
    return "schema_envelope";
  }
  return "unknown";
}

function sortUniqueCategories(
  categories: Iterable<ReviewProtocolDecoderCategory>,
): ReviewProtocolDecoderCategory[] {
  const order: ReviewProtocolDecoderCategory[] = [
    "schema_envelope",
    "task_identity",
    "policy_version",
    "findings",
    "scope_violations",
    "commands_reviewed",
    "residual_risks",
    "external_blockers",
    "verdict_invariant",
    "unknown",
  ];
  const set = new Set(categories);
  return order.filter((c) => set.has(c));
}

/**
 * Forensic inspection via the production review-result validator.
 *
 * Collects closed failure categories from AJV `allErrors` plus cross-field
 * checks. Does not weaken the schema; does not synthesize missing fields.
 * `firstRejectionMessage` is forensic-only and must not enter durable diagnostics.
 */
export function inspectReviewResultProtocol(
  bytes: Uint8Array,
): ReviewResultProtocolInspection {
  const byteLength = bytes.byteLength;
  const sha256Hex = toSha256Hex(bytes);

  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    return {
      byteLength,
      sha256Hex,
      jsonParse: "fail",
      productionValid: false,
      protocolFailureClass: "malformed_json",
      categories: [],
      firstRejectionMessage: "review report: malformed UTF-8",
    };
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(text) as unknown;
  } catch {
    return {
      byteLength,
      sha256Hex,
      jsonParse: "fail",
      productionValid: false,
      protocolFailureClass: "malformed_json",
      categories: [],
      firstRejectionMessage: "review report: malformed JSON",
    };
  }

  if (
    parsed === null ||
    typeof parsed !== "object" ||
    Array.isArray(parsed)
  ) {
    return {
      byteLength,
      sha256Hex,
      jsonParse: "ok",
      productionValid: false,
      protocolFailureClass: "schema_invalid",
      categories: ["schema_envelope"],
      firstRejectionMessage: "review report: JSON root must be an object",
    };
  }

  const raw = parsed as Record<string, unknown>;
  const categories = new Set<ReviewProtocolDecoderCategory>();
  let firstRejectionMessage: string | null = null;

  const validate = loadReviewValidator();
  const ajvOk = validate(raw);
  if (!ajvOk) {
    firstRejectionMessage = formatAjvErrors(validate.errors);
    for (const err of validate.errors ?? []) {
      categories.add(categoryFromAjvError(err));
    }
  }

  const crossFieldError = checkReviewCrossFields(raw);
  if (crossFieldError !== undefined) {
    categories.add(categoryFromCrossFieldMessage(crossFieldError));
    if (firstRejectionMessage === null) {
      firstRejectionMessage = crossFieldError;
    }
  }

  // Mirror post-AJV scalar checks from validateReviewResultBytes when AJV passed.
  if (ajvOk) {
    if (raw.schema_version !== SUPPORTED_SCHEMA_VERSION) {
      categories.add("schema_envelope");
      if (firstRejectionMessage === null) {
        firstRejectionMessage = "unsupported schema_version";
      }
    }
    if (typeof raw.task_id !== "string" || raw.task_id.length === 0) {
      categories.add("task_identity");
      if (firstRejectionMessage === null) {
        firstRejectionMessage = "task_id must be a non-empty string";
      }
    }
    if (
      typeof raw.policy_version !== "string" ||
      raw.policy_version.length === 0
    ) {
      categories.add("policy_version");
      if (firstRejectionMessage === null) {
        firstRejectionMessage = "policy_version must be a non-empty string";
      }
    }
    if (
      raw.verdict !== "accepted" &&
      raw.verdict !== "changes_required" &&
      raw.verdict !== "blocked"
    ) {
      categories.add("schema_envelope");
      if (firstRejectionMessage === null) {
        firstRejectionMessage = "invalid verdict";
      }
    }
  }

  const sorted = sortUniqueCategories(categories);
  const productionValid = sorted.length === 0;
  if (productionValid) {
    try {
      validateReviewResultBytes(bytes);
    } catch (err) {
      if (err instanceof ReportValidationRejection) {
        return {
          byteLength,
          sha256Hex,
          jsonParse: "ok",
          productionValid: false,
          protocolFailureClass: "schema_invalid",
          categories: ["unknown"],
          firstRejectionMessage: err.message,
        };
      }
      throw err;
    }
  }

  return {
    byteLength,
    sha256Hex,
    jsonParse: "ok",
    productionValid,
    protocolFailureClass: productionValid ? null : "schema_invalid",
    categories: sorted,
    firstRejectionMessage: productionValid ? null : firstRejectionMessage,
  };
}
