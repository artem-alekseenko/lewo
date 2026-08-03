import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { ExternalWorkflowBlockCode } from "../contracts/enums.js";
import type {
  ExecutorBlockedImplementationSource,
  ImplementationSourceProvenance,
  WorkspaceRevisionMeasurement,
} from "../contracts/sources.js";
import { artifactBindingsEqual } from "./artifact-binding.js";

export function externalBlockCodesEqual(
  left: readonly ExternalWorkflowBlockCode[],
  right: readonly ExternalWorkflowBlockCode[],
): boolean {
  if (left.length !== right.length) {
    return false;
  }
  for (let i = 0; i < left.length; i += 1) {
    if (left[i] !== right[i]) {
      return false;
    }
  }
  return true;
}

export function sourceTreeRevision(
  source: ImplementationSourceProvenance,
): string {
  if (source.kind === "executor_blocked") {
    return source.workspaceMeasurement.treeRevision;
  }
  return source.treeRevision;
}

export interface SourceEqualitySignals {
  artifactDigestMismatch: boolean;
  reviewRevisionMismatch: boolean;
  orchestrationInvariantFailed: boolean;
}

/**
 * Compare candidate source against expected trusted source.
 * Binding metadata mismatches (ref/digest identity) are invariant failures
 * until byte re-verification separately proves digest mismatch.
 */
export function compareImplementationSources(
  candidate: ImplementationSourceProvenance,
  expected: ImplementationSourceProvenance,
): SourceEqualitySignals {
  const signals: SourceEqualitySignals = {
    artifactDigestMismatch: false,
    reviewRevisionMismatch: false,
    orchestrationInvariantFailed: false,
  };

  if (candidate.kind !== expected.kind) {
    signals.orchestrationInvariantFailed = true;
    return signals;
  }

  if (candidate.kind === "executor_blocked") {
    const exp = expected as ExecutorBlockedImplementationSource;
    if (!artifactBindingsEqual(candidate.blockerEvidence, exp.blockerEvidence)) {
      signals.orchestrationInvariantFailed = true;
    }
    if (
      !externalBlockCodesEqual(
        candidate.externalBlockCodes,
        exp.externalBlockCodes,
      )
    ) {
      signals.orchestrationInvariantFailed = true;
    }
    compareWorkspaceMeasurements(
      candidate.workspaceMeasurement,
      exp.workspaceMeasurement,
      signals,
    );
    return signals;
  }

  // validation source
  if (expected.kind !== "validation") {
    signals.orchestrationInvariantFailed = true;
    return signals;
  }
  if (candidate.validationKind !== expected.validationKind) {
    signals.orchestrationInvariantFailed = true;
    return signals;
  }
  if (
    !artifactBindingsEqual(candidate.validationResult, expected.validationResult)
  ) {
    signals.orchestrationInvariantFailed = true;
  }
  if (candidate.treeRevision !== expected.treeRevision) {
    signals.reviewRevisionMismatch = true;
  }
  if (
    candidate.validationKind === "blocked_external" &&
    expected.validationKind === "blocked_external"
  ) {
    if (
      !externalBlockCodesEqual(
        candidate.externalBlockCodes,
        expected.externalBlockCodes,
      )
    ) {
      signals.orchestrationInvariantFailed = true;
    }
  }
  return signals;
}

function compareWorkspaceMeasurements(
  candidate: WorkspaceRevisionMeasurement,
  expected: WorkspaceRevisionMeasurement,
  signals: SourceEqualitySignals,
): void {
  if (!artifactBindingsEqual(candidate.measurement, expected.measurement)) {
    signals.orchestrationInvariantFailed = true;
  }
  if (candidate.workspaceRef.id !== expected.workspaceRef.id) {
    signals.orchestrationInvariantFailed = true;
  }
  if (candidate.treeRevision !== expected.treeRevision) {
    signals.reviewRevisionMismatch = true;
  }
  if (candidate.executionScopeKey !== expected.executionScopeKey) {
    signals.orchestrationInvariantFailed = true;
  }
  if (candidate.taskKey !== expected.taskKey) {
    signals.orchestrationInvariantFailed = true;
  }
  if (candidate.requestCorrelationId !== expected.requestCorrelationId) {
    signals.orchestrationInvariantFailed = true;
  }
  if (
    candidate.logicalImplementationAttempt !==
    expected.logicalImplementationAttempt
  ) {
    signals.orchestrationInvariantFailed = true;
  }
}

export function applicableImplementationBindings(input: {
  report: ArtifactBinding;
  source: ImplementationSourceProvenance;
}): ArtifactBinding[] {
  const { report, source } = input;
  if (source.kind === "executor_blocked") {
    return [
      report,
      source.blockerEvidence,
      source.workspaceMeasurement.measurement,
    ];
  }
  return [report, source.validationResult];
}
