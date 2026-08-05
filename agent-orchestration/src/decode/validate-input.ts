import type { ValidateImplementationReportInput } from "../contracts/candidates.js";
import {
  SUPPORTED_AGENT_POLICY_VERSION,
  type AgentPolicyVersion,
} from "../contracts/enums.js";
import type { ValidateReviewResultInput } from "../contracts/review.js";
import {
  assertValidTaskKey,
  decodeAgentReportTaskId,
} from "../pure/keys.js";
import { decodeArtifactBinding, decodeExecutionScopeKey } from "./artifacts.js";
import { decodeNonEmptyExternalBlockCodes } from "./block-codes.js";
import { decodeImplementationReportCandidateEnvelope } from "./candidates.js";
import { decodeEvidenceSetDigest } from "./digests.js";
import { assertObject, failDecode } from "./errors.js";
import {
  decodeReviewCandidateEnvelope,
  decodeReviewSnapshotRef,
} from "./review.js";
import { decodeImplementationSourceProvenance } from "./sources.js";
import { decodeTreeRevision } from "./stages.js";

function decodeAgentPolicyVersion(
  value: unknown,
  label: string,
): AgentPolicyVersion {
  if (typeof value !== "string" || value.length === 0) {
    failDecode(`${label}: must be non-empty string`);
  }
  if (value !== SUPPORTED_AGENT_POLICY_VERSION) {
    failDecode(
      `${label}: unsupported AgentPolicyVersion (supported=${SUPPORTED_AGENT_POLICY_VERSION})`,
    );
  }
  return SUPPORTED_AGENT_POLICY_VERSION;
}

function decodeLogicalAttempt(value: unknown, label: string): number {
  if (
    typeof value !== "number" ||
    !Number.isInteger(value) ||
    value < 0 ||
    !Number.isFinite(value)
  ) {
    failDecode(`${label}: must be a non-negative integer`);
  }
  return value;
}

export function decodeValidateImplementationReportInput(
  value: unknown,
  label = "ValidateImplementationReportInput",
): ValidateImplementationReportInput {
  assertObject(value, label);
  if (typeof value.expectedTaskKey !== "string") {
    failDecode(`${label}.expectedTaskKey: must be string`);
  }
  if (typeof value.expectedRequestCorrelationId !== "string") {
    failDecode(`${label}.expectedRequestCorrelationId: must be string`);
  }
  assertValidTaskKey(value.expectedTaskKey);
  const expectedReportTaskId = decodeAgentReportTaskId(
    value.expectedReportTaskId,
    `${label}.expectedReportTaskId`,
  );
  return {
    candidate: decodeImplementationReportCandidateEnvelope(
      value.candidate,
      `${label}.candidate`,
    ),
    expectedSource: decodeImplementationSourceProvenance(
      value.expectedSource,
      `${label}.expectedSource`,
    ),
    expectedExecutionScopeKey: decodeExecutionScopeKey(
      value.expectedExecutionScopeKey,
      `${label}.expectedExecutionScopeKey`,
    ),
    expectedTreeRevision: decodeTreeRevision(
      value.expectedTreeRevision,
      `${label}.expectedTreeRevision`,
    ),
    expectedTaskKey: value.expectedTaskKey,
    expectedReportTaskId,
    expectedRequestCorrelationId: value.expectedRequestCorrelationId,
    expectedLogicalImplementationAttempt: decodeLogicalAttempt(
      value.expectedLogicalImplementationAttempt,
      `${label}.expectedLogicalImplementationAttempt`,
    ),
    expectedAgentPolicyVersion: decodeAgentPolicyVersion(
      value.expectedAgentPolicyVersion,
      `${label}.expectedAgentPolicyVersion`,
    ),
  };
}

export function decodeValidateReviewResultInput(
  value: unknown,
  label = "ValidateReviewResultInput",
): ValidateReviewResultInput {
  assertObject(value, label);
  if (typeof value.expectedTaskKey !== "string") {
    failDecode(`${label}.expectedTaskKey: must be string`);
  }
  if (typeof value.expectedRequestCorrelationId !== "string") {
    failDecode(`${label}.expectedRequestCorrelationId: must be string`);
  }
  if (
    typeof value.expectedPolicyVersion !== "string" ||
    value.expectedPolicyVersion.length === 0
  ) {
    failDecode(`${label}.expectedPolicyVersion: must be non-empty string`);
  }
  assertValidTaskKey(value.expectedTaskKey);
  const expectedReportTaskId = decodeAgentReportTaskId(
    value.expectedReportTaskId,
    `${label}.expectedReportTaskId`,
  );
  const expectedExternalBlockCodes =
    value.expectedExternalBlockCodes === undefined
      ? undefined
      : decodeNonEmptyExternalBlockCodes(
          value.expectedExternalBlockCodes,
          `${label}.expectedExternalBlockCodes`,
        );
  return {
    candidate: decodeReviewCandidateEnvelope(
      value.candidate,
      `${label}.candidate`,
    ),
    expectedImplementationReport: decodeArtifactBinding(
      value.expectedImplementationReport,
      `${label}.expectedImplementationReport`,
    ),
    expectedEvidenceSetDigest: decodeEvidenceSetDigest(
      value.expectedEvidenceSetDigest,
      `${label}.expectedEvidenceSetDigest`,
    ),
    expectedReviewSnapshotRef: decodeReviewSnapshotRef(
      value.expectedReviewSnapshotRef,
      `${label}.expectedReviewSnapshotRef`,
    ),
    expectedExecutionScopeKey: decodeExecutionScopeKey(
      value.expectedExecutionScopeKey,
      `${label}.expectedExecutionScopeKey`,
    ),
    expectedTreeRevision: decodeTreeRevision(
      value.expectedTreeRevision,
      `${label}.expectedTreeRevision`,
    ),
    expectedPolicyVersion: value.expectedPolicyVersion,
    expectedTaskKey: value.expectedTaskKey,
    expectedReportTaskId,
    expectedRequestCorrelationId: value.expectedRequestCorrelationId,
    expectedLogicalReviewAttempt: decodeLogicalAttempt(
      value.expectedLogicalReviewAttempt,
      `${label}.expectedLogicalReviewAttempt`,
    ),
    expectedRenderAttempt: decodeLogicalAttempt(
      value.expectedRenderAttempt,
      `${label}.expectedRenderAttempt`,
    ),
    ...(expectedExternalBlockCodes !== undefined
      ? { expectedExternalBlockCodes }
      : {}),
  };
}
