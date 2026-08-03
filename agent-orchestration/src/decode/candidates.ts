import type {
  BlockedImplementationReportCandidateEnvelope,
  CompletedImplementationReportCandidateEnvelope,
  ImplementationReportCandidateEnvelope,
} from "../contracts/candidates.js";
import {
  decodeArtifactBinding,
  decodeExecutionScopeKey,
} from "./artifacts.js";
import { assertObject, failDecode } from "./errors.js";
import {
  decodeBlockedExternalValidationImplementationSource,
  decodeExecutorBlockedImplementationSource,
  decodePassedValidationImplementationSource,
} from "./sources.js";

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

function decodeCandidateBaseFields(
  value: Record<string, unknown>,
  label: string,
): {
  report: ReturnType<typeof decodeArtifactBinding>;
  executionScopeKey: ReturnType<typeof decodeExecutionScopeKey>;
  sourceTaskKey: string;
  sourceRequestCorrelationId: string;
  logicalImplementationAttempt: number;
} {
  if (typeof value.sourceTaskKey !== "string") {
    failDecode(`${label}.sourceTaskKey: must be string`);
  }
  if (typeof value.sourceRequestCorrelationId !== "string") {
    failDecode(`${label}.sourceRequestCorrelationId: must be string`);
  }
  return {
    report: decodeArtifactBinding(value.report, `${label}.report`),
    executionScopeKey: decodeExecutionScopeKey(
      value.executionScopeKey,
      `${label}.executionScopeKey`,
    ),
    sourceTaskKey: value.sourceTaskKey,
    sourceRequestCorrelationId: value.sourceRequestCorrelationId,
    logicalImplementationAttempt: decodeLogicalAttempt(
      value.logicalImplementationAttempt,
      `${label}.logicalImplementationAttempt`,
    ),
  };
}

export function decodeCompletedImplementationReportCandidateEnvelope(
  value: unknown,
  label = "CompletedImplementationReportCandidateEnvelope",
): CompletedImplementationReportCandidateEnvelope {
  assertObject(value, label);
  if (value.status !== "completed") {
    failDecode(`${label}: status must be completed`);
  }
  const base = decodeCandidateBaseFields(value, label);
  const source = decodePassedValidationImplementationSource(
    value.source,
    `${label}.source`,
  );
  return {
    status: "completed",
    ...base,
    source,
  };
}

export function decodeBlockedImplementationReportCandidateEnvelope(
  value: unknown,
  label = "BlockedImplementationReportCandidateEnvelope",
): BlockedImplementationReportCandidateEnvelope {
  assertObject(value, label);
  if (value.status !== "blocked") {
    failDecode(`${label}: status must be blocked`);
  }
  const base = decodeCandidateBaseFields(value, label);
  assertObject(value.source, `${label}.source`);
  let source:
    | ReturnType<typeof decodeExecutorBlockedImplementationSource>
    | ReturnType<typeof decodeBlockedExternalValidationImplementationSource>;
  if (value.source.kind === "executor_blocked") {
    source = decodeExecutorBlockedImplementationSource(
      value.source,
      `${label}.source`,
    );
  } else if (
    value.source.kind === "validation" &&
    value.source.validationKind === "blocked_external"
  ) {
    source = decodeBlockedExternalValidationImplementationSource(
      value.source,
      `${label}.source`,
    );
  } else {
    failDecode(
      `${label}: blocked candidate requires executor_blocked or validation/blocked_external source`,
    );
  }
  return {
    status: "blocked",
    ...base,
    source,
  };
}

export function decodeImplementationReportCandidateEnvelope(
  value: unknown,
  label = "ImplementationReportCandidateEnvelope",
): ImplementationReportCandidateEnvelope {
  assertObject(value, label);
  if (value.status === "completed") {
    // Reject blocked source on completed candidate.
    assertObject(value.source, `${label}.source`);
    if (
      value.source.kind !== "validation" ||
      value.source.validationKind !== "passed"
    ) {
      failDecode(
        `${label}: completed candidate can only use passed-validation source`,
      );
    }
    return decodeCompletedImplementationReportCandidateEnvelope(value, label);
  }
  if (value.status === "blocked") {
    assertObject(value.source, `${label}.source`);
    if (
      value.source.kind === "validation" &&
      value.source.validationKind === "passed"
    ) {
      failDecode(
        `${label}: blocked candidate cannot use passed-validation source`,
      );
    }
    return decodeBlockedImplementationReportCandidateEnvelope(value, label);
  }
  failDecode(`${label}: unknown status discriminator`);
}
