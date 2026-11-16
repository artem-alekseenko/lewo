import type { RunReviewerInput } from "../contracts/review.js";
import { assertValidTaskKey, assertValidUuidV4 } from "../pure/keys.js";
import { decodeArtifactBinding, decodeExecutionScopeKey } from "./artifacts.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import {
  decodeReviewSnapshotRef,
  decodeReviewerEvidenceSet,
} from "./review.js";
import { decodeValidatedImplementationReport } from "./validation.js";

function decodeLogicalAttempt(value: unknown, label: string): number {
  if (
    typeof value !== "number" ||
    !Number.isInteger(value) ||
    !Number.isSafeInteger(value) ||
    value < 0
  ) {
    failDecode(`${label}: must be a non-negative safe integer`);
  }
  return value;
}

const RUN_REVIEWER_INPUT_KEYS = [
  "implementation",
  "reviewSnapshotRef",
  "evidenceSet",
  "executionScopeKey",
  "taskKey",
  "requestCorrelationId",
  "logicalReviewAttempt",
  "renderAttempt",
] as const;

const RUN_REVIEWER_OPTIONAL_KEYS = [
  "finalReviewRound",
  "priorReviewResult",
] as const;

/**
 * Exact runtime decoder for RunReviewerInput.
 * Rejects unknown fields (including authority-injection keys), bare ArtifactRef
 * evidence, and duplicate evidence bindings. Does not trust TypeScript casts.
 */
export function decodeRunReviewerInput(
  value: unknown,
  label = "RunReviewerInput",
): RunReviewerInput {
  assertObject(value, label);
  const optionalKeys = RUN_REVIEWER_OPTIONAL_KEYS.filter((key) => key in value);
  assertExactKeys(value, [...RUN_REVIEWER_INPUT_KEYS, ...optionalKeys], label);
  if ("finalReviewRound" in value && value.finalReviewRound !== true) {
    failDecode(`${label}.finalReviewRound: must be true when present`);
  }

  if (typeof value.taskKey !== "string") {
    failDecode(`${label}.taskKey: must be string`);
  }
  if (typeof value.requestCorrelationId !== "string") {
    failDecode(`${label}.requestCorrelationId: must be string`);
  }
  assertValidTaskKey(value.taskKey);
  assertValidUuidV4(value.requestCorrelationId);

  // Reject bare evidence arrays / ArtifactRef lists before nested decode.
  if (Array.isArray(value.evidenceSet)) {
    failDecode(
      `${label}.evidenceSet: bare ArtifactRef/ArtifactBinding arrays are forbidden; ReviewerEvidenceSet required`,
    );
  }

  // Reject plausible authority-injection fields even if somehow present under
  // a future schema drift (assertExactKeys already rejects unknowns).
  for (const banned of [
    "cwd",
    "workspacePath",
    "artifactStorePath",
    "executable",
    "args",
    "env",
    "model",
    "provider",
    "backend",
    "reasoningEffort",
    "invocationModel",
    "expectedExternalBlockCodes",
  ] as const) {
    if (banned in value) {
      failDecode(`${label}: must not contain authority field ${banned}`);
    }
  }

  return {
    implementation: decodeValidatedImplementationReport(
      value.implementation,
      `${label}.implementation`,
    ),
    reviewSnapshotRef: decodeReviewSnapshotRef(
      value.reviewSnapshotRef,
      `${label}.reviewSnapshotRef`,
    ),
    evidenceSet: decodeReviewerEvidenceSet(
      value.evidenceSet,
      `${label}.evidenceSet`,
    ),
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    taskKey: value.taskKey,
    requestCorrelationId: value.requestCorrelationId,
    logicalReviewAttempt: decodeLogicalAttempt(
      value.logicalReviewAttempt,
      `${label}.logicalReviewAttempt`,
    ),
    renderAttempt: decodeLogicalAttempt(
      value.renderAttempt,
      `${label}.renderAttempt`,
    ),
    ...(value.finalReviewRound === true ? { finalReviewRound: true as const } : {}),
    ...("priorReviewResult" in value
      ? {
          priorReviewResult: decodeArtifactBinding(
            value.priorReviewResult,
            `${label}.priorReviewResult`,
          ),
        }
      : {}),
  };
}
