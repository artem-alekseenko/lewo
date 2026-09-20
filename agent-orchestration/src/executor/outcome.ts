import fs from "node:fs";
import path from "node:path";
import type { NonEmptyExternalBlockCodes } from "../contracts/enums.js";
import { decodeNonEmptyExternalBlockCodes } from "../decode/block-codes.js";
import { decodeExecutorDraftReportContent } from "../decode/executor-draft.js";
import { assertObject, DecodeError, failDecode } from "../decode/errors.js";
import { failBoundary } from "../storage/errors.js";
import { isInsideRoot } from "../storage/safe-path.js";
import { sha256HexDigest } from "../validate/hash.js";
import type { ExecutorDraftReportContentV1 } from "./draft-report-content.js";
import { EMPTY_DRAFT_REPORT_CONTENT } from "./draft-report-content.js";
import type {
  ExecutorProtocolDecoderCategory,
  ExecutorProtocolFailureClass,
} from "../contracts/executor-protocol.js";
import type { BoundedStreamCapture } from "./process.js";

const OUTCOME_MAX_BYTES = 512 * 1024;

/** Narrow reserved executor control namespace at the owned worktree root. */
export const RESERVED_OUTCOME_LEAF_PATTERN =
  /^\.lewo-executor-outcome-v1-\d+-\d+\.json$/;

export type AgentOutcomeParsed =
  | {
      outcome: "draft_ready";
      summary: string;
      draftMarkdown: string;
      /**
       * Provider-neutral structured ordinary report material.
       * Bound/decoded before publish; never supplies trusted authority fields.
       */
      reportContent: ExecutorDraftReportContentV1;
    }
  | {
      outcome: "blocked";
      summary: string;
      draftMarkdown: string;
      externalBlockCodes: NonEmptyExternalBlockCodes;
    };

/**
 * Trusted per-attempt reserved outcome leaf at the owned worktree root.
 * Never a nested agent-controlled directory.
 */
export function executorOutcomeLeafName(input: {
  logicalImplementationAttempt: number;
  renderAttempt: number;
}): string {
  assertNonNegativeInt(
    input.logicalImplementationAttempt,
    "logicalImplementationAttempt",
  );
  assertNonNegativeInt(input.renderAttempt, "renderAttempt");
  return `.lewo-executor-outcome-v1-${input.logicalImplementationAttempt}-${input.renderAttempt}.json`;
}

/**
 * Before spawn: the exact reserved leaf must not already exist.
 */
export function assertReservedOutcomeAbsent(input: {
  workspaceAbsPath: string;
  relativeLeafName: string;
}): void {
  const leafAbs = resolveOutcomeLeafAbs(input);
  let st: fs.Stats;
  try {
    st = fs.lstatSync(leafAbs);
  } catch (error) {
    if (isEnoent(error)) {
      return;
    }
    failBoundary(
      "orchestration_invariant_failed",
      "executor outcome leaf preflight failed",
    );
  }
  void st;
  failBoundary(
    "orchestration_invariant_failed",
    "executor reserved outcome leaf already exists",
  );
}

/**
 * Soft protocol read failure details (TA022). Closed classification only —
 * never carries raw outcome JSON, DecodeError messages, or secrets.
 */
export interface AgentOutcomeProtocolInvalid {
  protocolFailureClass: ExecutorProtocolFailureClass;
  outcomeByteLength: number | null;
  outcomeSha256Hex: string | null;
  decoderCategory: ExecutorProtocolDecoderCategory | null;
}

/**
 * Soft protocol read result. Security/invariant failures still throw via
 * {@link failBoundary}; only malformed/missing agent protocol maps to invalid.
 */
export type AgentOutcomeReadResult =
  | { kind: "ok"; outcome: AgentOutcomeParsed }
  | ({ kind: "protocol_invalid" } & AgentOutcomeProtocolInvalid);

/**
 * Cursor's JSON print mode carries the final assistant text in `result`.
 * Accept it only when the worktree outcome leaf is genuinely absent, the CLI
 * output is complete and successful, and the inner text passes the same strict
 * executor outcome decoder as the file protocol. No prose or code fences.
 */
export function readCursorFinalOutcome(
  stdout: BoundedStreamCapture,
): AgentOutcomeParsed | null {
  if (stdout.truncated || stdout.bytes.byteLength > OUTCOME_MAX_BYTES) {
    return null;
  }
  let envelope: unknown;
  try {
    envelope = JSON.parse(
      new TextDecoder("utf-8", { fatal: true }).decode(stdout.bytes),
    ) as unknown;
  } catch {
    return null;
  }
  if (typeof envelope !== "object" || envelope === null || Array.isArray(envelope)) {
    return null;
  }
  const record = envelope as Record<string, unknown>;
  const cursorResult = record.result;
  if (
    record.type !== "result" ||
    record.subtype !== "success" ||
    record.is_error !== false ||
    typeof cursorResult !== "string"
  ) {
    return null;
  }
  try {
    const parsed = JSON.parse(cursorResult) as unknown;
    return decodeAgentOutcome(parsed);
  } catch (error) {
    if (error instanceof SyntaxError || error instanceof DecodeError) {
      return null;
    }
    throw error;
  }
}

/**
 * Read/decode agent-written outcome from the exact reserved leaf.
 * Does not remove the leaf — caller removes in a trusted finally path.
 *
 * Missing / malformed JSON / schema-invalid structured output → protocol_invalid
 * (Workflow render regeneration). Symlink / path escape / oversized → failBoundary.
 */
export function readAgentOutcomeResult(input: {
  workspaceAbsPath: string;
  relativeLeafName: string;
}): AgentOutcomeReadResult {
  const leafAbs = resolveOutcomeLeafAbs(input);
  const workspaceReal = realpathOrFail(
    input.workspaceAbsPath,
    "owned workspace unavailable",
  );

  let st: fs.Stats;
  try {
    st = fs.lstatSync(leafAbs);
  } catch (error) {
    if (isEnoent(error)) {
      return {
        kind: "protocol_invalid",
        protocolFailureClass: "outcome_missing",
        outcomeByteLength: null,
        outcomeSha256Hex: null,
        decoderCategory: null,
      };
    }
    throw error;
  }

  if (st.isSymbolicLink()) {
    failBoundary(
      "orchestration_invariant_failed",
      "executor outcome path must not be a symlink",
    );
  }
  if (!st.isFile()) {
    failBoundary(
      "orchestration_invariant_failed",
      "executor outcome path is not a regular file",
    );
  }
  if (st.size > OUTCOME_MAX_BYTES) {
    failBoundary(
      "orchestration_invariant_failed",
      "executor outcome file exceeds size bound",
    );
  }

  // Prove resolved path remains under the exact owned workspace (no escape).
  let leafReal: string;
  try {
    leafReal = fs.realpathSync(leafAbs);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "executor outcome path unavailable",
    );
  }
  if (!isInsideRoot(leafReal, workspaceReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "executor outcome path escapes owned workspace",
    );
  }
  if (path.dirname(leafReal) !== workspaceReal) {
    failBoundary(
      "orchestration_invariant_failed",
      "executor outcome leaf must remain at worktree root",
    );
  }

  const bytes = fs.readFileSync(leafAbs);
  const outcomeByteLength = bytes.byteLength;
  const outcomeSha256Hex = sha256HexDigest(bytes).slice("sha256:".length);
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    return {
      kind: "protocol_invalid",
      protocolFailureClass: "malformed_json",
      outcomeByteLength,
      outcomeSha256Hex,
      decoderCategory: null,
    };
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(text) as unknown;
  } catch {
    return {
      kind: "protocol_invalid",
      protocolFailureClass: "malformed_json",
      outcomeByteLength,
      outcomeSha256Hex,
      decoderCategory: null,
    };
  }

  try {
    return { kind: "ok", outcome: decodeAgentOutcome(parsed) };
  } catch (error) {
    if (error instanceof DecodeError) {
      return {
        kind: "protocol_invalid",
        protocolFailureClass: "schema_invalid",
        outcomeByteLength,
        outcomeSha256Hex,
        decoderCategory: classifyProtocolDecoderCategory(error.message),
      };
    }
    throw error;
  }
}

/**
 * Map DecodeError messages to a closed category using orchestration-owned
 * label prefixes only. Never persists the message itself (may include model keys).
 */
export function classifyProtocolDecoderCategory(
  decodeMessage: string,
): ExecutorProtocolDecoderCategory {
  if (decodeMessage.includes(".requirementMapping")) {
    return "requirement_mapping";
  }
  if (decodeMessage.includes(".deviations")) {
    return "deviations";
  }
  if (decodeMessage.includes(".generatedArtifacts")) {
    return "generated_artifacts";
  }
  if (decodeMessage.includes(".commandsAttempted")) {
    return "commands_attempted";
  }
  if (decodeMessage.includes(".initialGitObservation")) {
    return "initial_git_observation";
  }
  if (decodeMessage.includes(".reportContent") || decodeMessage.includes("reportContent")) {
    return "report_content";
  }
  if (decodeMessage.startsWith("executorAgentOutcome")) {
    return "outcome_envelope";
  }
  return "unknown";
}

/**
 * Read/decode agent-written outcome from the exact reserved leaf.
 * Protocol-invalid outcomes throw OrchestrationBoundaryError for callers that
 * still expect hard failure (legacy); prefer {@link readAgentOutcomeResult}.
 */
export function readAgentOutcome(input: {
  workspaceAbsPath: string;
  relativeLeafName: string;
}): AgentOutcomeParsed {
  const result = readAgentOutcomeResult(input);
  if (result.kind === "protocol_invalid") {
    failBoundary(
      "orchestration_invariant_failed",
      `executor outcome protocol_invalid:${result.protocolFailureClass}`,
    );
  }
  return result.outcome;
}

/**
 * Remove the reserved outcome leaf if present. Best-effort on ENOENT;
 * fail closed on unexpected removal errors. Never follows symlinks.
 */
export function removeReservedOutcomeLeaf(input: {
  workspaceAbsPath: string;
  relativeLeafName: string;
}): void {
  unlinkReservedRootLeaf(input.workspaceAbsPath, input.relativeLeafName);
}

/**
 * List worktree-root filenames in the reserved executor-outcome namespace.
 * Uses directory entries only — never follows symlinks.
 */
export function listReservedOutcomeLeaves(workspaceAbsPath: string): string[] {
  const workspaceAbs = path.resolve(workspaceAbsPath);
  let entries: fs.Dirent[];
  try {
    entries = fs.readdirSync(workspaceAbs, { withFileTypes: true });
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "executor outcome namespace inspect failed",
    );
  }
  const matched: string[] = [];
  for (const entry of entries) {
    if (!RESERVED_OUTCOME_LEAF_PATTERN.test(entry.name)) {
      continue;
    }
    // Root leaf names only (readdir already excludes path separators).
    matched.push(entry.name);
  }
  return matched.sort();
}

/**
 * After the current-attempt leaf has been removed: if any reserved
 * executor-outcome leaves remain, unlink those root leaves (never follow
 * symlinks) and fail closed. Successful publication requires a clean namespace.
 */
export function assertReservedOutcomeNamespaceClean(
  workspaceAbsPath: string,
): void {
  const remaining = listReservedOutcomeLeaves(workspaceAbsPath);
  if (remaining.length === 0) {
    return;
  }
  for (const name of remaining) {
    unlinkReservedRootLeaf(workspaceAbsPath, name);
  }
  failBoundary(
    "orchestration_invariant_failed",
    "executor reserved outcome namespace not clean after agent termination",
  );
}

/**
 * Best-effort removal of every reserved executor-outcome root leaf.
 * Used on failure paths so control artifacts do not survive into measurement.
 */
export function removeAllReservedOutcomeLeaves(workspaceAbsPath: string): void {
  for (const name of listReservedOutcomeLeaves(workspaceAbsPath)) {
    try {
      unlinkReservedRootLeaf(workspaceAbsPath, name);
    } catch {
      // Prefer caller's original error when used from catch paths.
    }
  }
}

/**
 * Unlink a reserved root leaf by name. Uses lstat + unlink of the leaf itself
 * — never follows a symlink to an outside target.
 */
function unlinkReservedRootLeaf(
  workspaceAbsPath: string,
  relativeLeafName: string,
): void {
  const leafAbs = resolveOutcomeLeafAbs({
    workspaceAbsPath,
    relativeLeafName,
  });
  try {
    const st = fs.lstatSync(leafAbs);
    if (st.isSymbolicLink() || st.isFile()) {
      fs.unlinkSync(leafAbs);
      return;
    }
    failBoundary(
      "orchestration_invariant_failed",
      "executor outcome cleanup refused non-file path",
    );
  } catch (error) {
    if (isEnoent(error)) {
      return;
    }
    if (
      error !== null &&
      typeof error === "object" &&
      "name" in error &&
      (error as { name: unknown }).name === "OrchestrationBoundaryError"
    ) {
      throw error;
    }
    failBoundary(
      "orchestration_invariant_failed",
      "executor outcome leaf cleanup failed",
    );
  }
}

export function decodeAgentOutcome(value: unknown): AgentOutcomeParsed {
  assertObject(value, "executorAgentOutcome");
  const label = "executorAgentOutcome";
  const required = [
    "schemaVersion",
    "outcome",
    "summary",
    "draftMarkdown",
    "externalBlockCodes",
  ] as const;
  for (const key of Object.keys(value)) {
    if (
      !(required as readonly string[]).includes(key) &&
      key !== "reportContent"
    ) {
      failDecode(`${label}: unknown field ${key}`);
    }
  }
  for (const key of required) {
    if (!(key in value)) {
      failDecode(`${label}: missing field ${key}`);
    }
  }
  const schemaVersion = value.schemaVersion;
  if (
    schemaVersion !== "executor-agent-outcome/1" &&
    schemaVersion !== "executor-agent-outcome/2"
  ) {
    throw new DecodeError("executorAgentOutcome.schemaVersion unsupported");
  }
  if (typeof value.summary !== "string") {
    throw new DecodeError("executorAgentOutcome.summary must be string");
  }
  if (typeof value.draftMarkdown !== "string") {
    throw new DecodeError("executorAgentOutcome.draftMarkdown must be string");
  }
  if (value.outcome === "draft_ready") {
    if (
      !Array.isArray(value.externalBlockCodes) ||
      value.externalBlockCodes.length !== 0
    ) {
      throw new DecodeError(
        "executorAgentOutcome.externalBlockCodes must be [] for draft_ready",
      );
    }
    if (value.draftMarkdown.trim().length === 0) {
      throw new DecodeError(
        "executorAgentOutcome.draftMarkdown required for draft_ready",
      );
    }
    const reportContent = decodeDraftReadyReportContent({
      schemaVersion,
      value,
      label,
    });
    return {
      outcome: "draft_ready",
      summary: value.summary,
      draftMarkdown: value.draftMarkdown,
      reportContent,
    };
  }
  if (value.outcome === "blocked") {
    if ("reportContent" in value && value.reportContent !== undefined) {
      failDecode(`${label}: reportContent is not allowed for blocked outcomes`);
    }
    const codes = decodeNonEmptyExternalBlockCodes(
      value.externalBlockCodes,
      "executorAgentOutcome.externalBlockCodes",
    );
    return {
      outcome: "blocked",
      summary: value.summary,
      draftMarkdown: value.draftMarkdown,
      externalBlockCodes: codes,
    };
  }
  throw new DecodeError("executorAgentOutcome.outcome invalid");
}

/**
 * v2 draft_ready requires reportContent (fail closed).
 * v1 draft_ready keeps legacy optional reportContent → EMPTY default.
 */
function decodeDraftReadyReportContent(input: {
  schemaVersion: "executor-agent-outcome/1" | "executor-agent-outcome/2";
  value: Record<string, unknown>;
  label: string;
}): ExecutorDraftReportContentV1 {
  if (input.schemaVersion === "executor-agent-outcome/2") {
    if (
      !("reportContent" in input.value) ||
      input.value.reportContent === undefined
    ) {
      failDecode(
        `${input.label}.reportContent: required for executor-agent-outcome/2 draft_ready`,
      );
    }
    return decodeExecutorDraftReportContent(
      input.value.reportContent,
      `${input.label}.reportContent`,
    );
  }
  // Legacy v1: optional structured content for persisted/local compatibility.
  if (
    "reportContent" in input.value &&
    input.value.reportContent !== undefined
  ) {
    return decodeExecutorDraftReportContent(
      input.value.reportContent,
      `${input.label}.reportContent`,
    );
  }
  return EMPTY_DRAFT_REPORT_CONTENT;
}

function resolveOutcomeLeafAbs(input: {
  workspaceAbsPath: string;
  relativeLeafName: string;
}): string {
  assertSafeOutcomeLeafName(input.relativeLeafName);
  const workspaceAbs = path.resolve(input.workspaceAbsPath);
  const leafAbs = path.resolve(workspaceAbs, input.relativeLeafName);
  if (path.dirname(leafAbs) !== workspaceAbs) {
    failBoundary(
      "orchestration_invariant_failed",
      "executor outcome leaf must be a worktree-root relative name",
    );
  }
  return leafAbs;
}

function assertSafeOutcomeLeafName(name: string): void {
  if (
    !RESERVED_OUTCOME_LEAF_PATTERN.test(name) ||
    name.includes("/") ||
    name.includes("\\") ||
    name.includes("\0")
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "executor outcome leaf name invalid",
    );
  }
}

function assertNonNegativeInt(value: number, label: string): void {
  if (
    typeof value !== "number" ||
    !Number.isInteger(value) ||
    value < 0 ||
    !Number.isSafeInteger(value)
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} must be a non-negative integer`,
    );
  }
}

function realpathOrFail(absPath: string, message: string): string {
  try {
    return fs.realpathSync(absPath);
  } catch {
    failBoundary("orchestration_invariant_failed", message);
  }
}

function isEnoent(error: unknown): boolean {
  return (
    error !== null &&
    typeof error === "object" &&
    "code" in error &&
    (error as { code: unknown }).code === "ENOENT"
  );
}
