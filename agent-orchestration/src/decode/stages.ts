import type {
  ExecutionStageResult,
  ValidationStageResult,
} from "../contracts/stages.js";
import type { TreeRevision } from "../contracts/identifiers.js";
import { decodeArtifactBinding } from "./artifacts.js";
import { decodeNonEmptyExternalBlockCodes } from "./block-codes.js";
import { assertObject, failDecode } from "./errors.js";
import { decodeExecutorRenderProtocolDiagnostic } from "./executor-protocol-diagnostic.js";
import { decodeModelInvocationResourceUsage } from "./resource-usage.js";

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
    for (const key of keys) {
      if (
        key !== "kind" &&
        key !== "protocolDiagnostic" &&
        key !== "resourceUsage"
      ) {
        failDecode(`${label}: render_invalid unknown field ${key}`);
      }
    }
    const resourceUsage =
      "resourceUsage" in value && value.resourceUsage !== undefined
        ? decodeModelInvocationResourceUsage(
            value.resourceUsage,
            `${label}.resourceUsage`,
          )
        : undefined;
    if (!("protocolDiagnostic" in value) || value.protocolDiagnostic === undefined) {
      return {
        kind: "render_invalid",
        ...(resourceUsage !== undefined ? { resourceUsage } : {}),
      };
    }
    return {
      kind: "render_invalid",
      protocolDiagnostic: decodeExecutorRenderProtocolDiagnostic(
        value.protocolDiagnostic,
        `${label}.protocolDiagnostic`,
      ),
      ...(resourceUsage !== undefined ? { resourceUsage } : {}),
    };
  }

  if (kind === "draft_ready") {
    const resourceUsage =
      "resourceUsage" in value && value.resourceUsage !== undefined
        ? decodeModelInvocationResourceUsage(
            value.resourceUsage,
            `${label}.resourceUsage`,
          )
        : undefined;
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
      ...(resourceUsage !== undefined ? { resourceUsage } : {}),
    };
  }

  const blockedUsage =
    "resourceUsage" in value && value.resourceUsage !== undefined
      ? decodeModelInvocationResourceUsage(
          value.resourceUsage,
          `${label}.resourceUsage`,
        )
      : undefined;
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
    ...(blockedUsage !== undefined ? { resourceUsage: blockedUsage } : {}),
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
