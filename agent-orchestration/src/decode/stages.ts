import type {
  ExecutionStageResult,
  ValidationStageResult,
} from "../contracts/stages.js";
import type { TreeRevision } from "../contracts/identifiers.js";
import { decodeArtifactBinding } from "./artifacts.js";
import { decodeNonEmptyExternalBlockCodes } from "./block-codes.js";
import { assertObject, failDecode } from "./errors.js";

const TREE_REVISION_PATTERN = /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/;

export function decodeTreeRevision(
  value: unknown,
  label = "TreeRevision",
): TreeRevision {
  if (typeof value !== "string" || !TREE_REVISION_PATTERN.test(value)) {
    failDecode(
      `${label}: must be lowercase full Git object id (40 or 64 hex chars)`,
    );
  }
  return value;
}

export function decodeExecutionStageResult(
  value: unknown,
  label = "ExecutionStageResult",
): ExecutionStageResult {
  assertObject(value, label);
  const kind = value.kind;
  if (kind !== "draft_ready" && kind !== "blocked" && kind !== "render_invalid") {
    failDecode(`${label}: unknown kind discriminator`);
  }

  // Executor results must never carry TreeRevision authority.
  for (const banned of [
    "treeRevision",
    "validatedTreeRevision",
    "measuredTreeRevision",
  ] as const) {
    if (banned in value) {
      failDecode(`${label}: executor result must not contain ${banned}`);
    }
  }

  if (kind === "render_invalid") {
    const keys = Object.keys(value);
    if (keys.length !== 1 || keys[0] !== "kind") {
      failDecode(`${label}: render_invalid must only carry kind`);
    }
    return { kind: "render_invalid" };
  }

  if (kind === "draft_ready") {
    return {
      kind: "draft_ready",
      executionDraft: decodeArtifactBinding(
        value.executionDraft,
        `${label}.executionDraft`,
      ),
      workspaceChange: decodeArtifactBinding(
        value.workspaceChange,
        `${label}.workspaceChange`,
      ),
    };
  }

  return {
    kind: "blocked",
    blockerEvidence: decodeArtifactBinding(
      value.blockerEvidence,
      `${label}.blockerEvidence`,
    ),
    externalBlockCodes: decodeNonEmptyExternalBlockCodes(
      value.externalBlockCodes,
      `${label}.externalBlockCodes`,
    ),
  };
}

export function decodeValidationStageResult(
  value: unknown,
  label = "ValidationStageResult",
): ValidationStageResult {
  assertObject(value, label);
  const kind = value.kind;
  switch (kind) {
    case "passed":
      return {
        kind: "passed",
        validationResult: decodeArtifactBinding(
          value.validationResult,
          `${label}.validationResult`,
        ),
        validatedTreeRevision: decodeTreeRevision(
          value.validatedTreeRevision,
          `${label}.validatedTreeRevision`,
        ),
      };
    case "failed_domain":
      return {
        kind: "failed_domain",
        validationResult: decodeArtifactBinding(
          value.validationResult,
          `${label}.validationResult`,
        ),
      };
    case "blocked_external":
      return {
        kind: "blocked_external",
        validationResult: decodeArtifactBinding(
          value.validationResult,
          `${label}.validationResult`,
        ),
        measuredTreeRevision: decodeTreeRevision(
          value.measuredTreeRevision,
          `${label}.measuredTreeRevision`,
        ),
        externalBlockCodes: decodeNonEmptyExternalBlockCodes(
          value.externalBlockCodes,
          `${label}.externalBlockCodes`,
        ),
      };
    case "failed_technical":
      return {
        kind: "failed_technical",
        validationResult: decodeArtifactBinding(
          value.validationResult,
          `${label}.validationResult`,
        ),
      };
    default:
      failDecode(`${label}: unknown kind discriminator`);
  }
}
