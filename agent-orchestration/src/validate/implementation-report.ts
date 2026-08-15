import type { ValidateImplementationReportInput } from "../contracts/candidates.js";
import type {
  ValidatedBlockedImplementationReport,
  ValidatedCompletedImplementationReport,
  ValidatedImplementationReport,
} from "../contracts/validation.js";
import {
  classifyTerminalFailure,
  type TerminalFailureSignals,
} from "../pure/failure-classifier.js";
import type { ArtifactByteReader } from "./artifact-byte-reader.js";
import { verifyArtifactBinding } from "./artifact-binding.js";
import { composeReviewerEvidenceSet } from "./evidence-set.js";
import { ReportValidationRejection, rejectValidation } from "./errors.js";
import { validateImplementationReportBytes } from "./report-schema.js";
import {
  applicableImplementationBindings,
  compareImplementationSources,
  sourceTreeRevision,
} from "./source-equality.js";

/**
 * Production validateImplementationReport core.
 * Trusted expected fields come from input — never from candidate metadata alone.
 *
 * AgentPolicyVersion authority:
 *   raw `.agent` implementation JSON → no policyVersion authority
 *   candidate.policyVersion (CandidateAgentPolicyVersion SemVer)
 *     → compared to expectedAgentPolicyVersion (closed AgentPolicyVersion)
 *   → ValidatedImplementationReport.policyVersion =
 *        expectedAgentPolicyVersion (after equality succeeds)
 */
export async function validateImplementationReport(
  input: ValidateImplementationReportInput,
  reader: ArtifactByteReader,
): Promise<ValidatedImplementationReport> {
  const { candidate } = input;
  const signals: TerminalFailureSignals = {
    artifactDigestMismatch: false,
    reviewRevisionMismatch: false,
    orchestrationInvariantFailed: false,
  };

  // --- Scope / context (candidate must not become validated-scope authority) ---
  if (candidate.executionScopeKey !== input.expectedExecutionScopeKey) {
    signals.orchestrationInvariantFailed = true;
  }
  if (candidate.sourceTaskKey !== input.expectedTaskKey) {
    signals.orchestrationInvariantFailed = true;
  }
  if (candidate.sourceRequestCorrelationId !== input.expectedRequestCorrelationId) {
    signals.orchestrationInvariantFailed = true;
  }
  if (
    candidate.logicalImplementationAttempt !==
    input.expectedLogicalImplementationAttempt
  ) {
    signals.orchestrationInvariantFailed = true;
  }

  if (candidate.source.kind === "executor_blocked") {
    if (
      candidate.source.workspaceMeasurement.executionScopeKey !==
      input.expectedExecutionScopeKey
    ) {
      signals.orchestrationInvariantFailed = true;
    }
  }

  // --- Source structural equality ---
  const sourceSignals = compareImplementationSources(
    candidate.source,
    input.expectedSource,
  );
  signals.artifactDigestMismatch =
    signals.artifactDigestMismatch || sourceSignals.artifactDigestMismatch;
  signals.reviewRevisionMismatch =
    signals.reviewRevisionMismatch || sourceSignals.reviewRevisionMismatch;
  signals.orchestrationInvariantFailed =
    signals.orchestrationInvariantFailed ||
    sourceSignals.orchestrationInvariantFailed;

  const candidateTree = sourceTreeRevision(candidate.source);
  if (candidateTree !== input.expectedTreeRevision) {
    signals.reviewRevisionMismatch = true;
  }

  // Completed source must not carry external block codes (typed + runtime).
  if (
    candidate.status === "completed" &&
    "externalBlockCodes" in candidate.source &&
    candidate.source.externalBlockCodes !== undefined
  ) {
    signals.orchestrationInvariantFailed = true;
  }

  // --- Byte verification for every applicable binding (no silent skip) ---
  const bindings = applicableImplementationBindings({
    report: candidate.report,
    source: candidate.source,
  });
  const labels = bindingLabels(candidate.source.kind, candidate.source);
  let reportBytes: Uint8Array | undefined;
  for (let i = 0; i < bindings.length; i += 1) {
    const binding = bindings[i]!;
    const label = labels[i] ?? `binding[${i}]`;
    try {
      const bytes = await verifyArtifactBinding(binding, reader, label);
      if (i === 0) {
        reportBytes = bytes;
      }
    } catch (err) {
      if (
        err instanceof ReportValidationRejection &&
        err.code === "artifact_digest_mismatch"
      ) {
        signals.artifactDigestMismatch = true;
      } else {
        // Reader/infrastructure failures propagate unchanged.
        throw err;
      }
    }
  }

  // Precedence among digest/revision/invariant before report-content checks.
  if (
    signals.artifactDigestMismatch ||
    signals.reviewRevisionMismatch ||
    signals.orchestrationInvariantFailed
  ) {
    rejectValidation(
      classifyTerminalFailure(signals),
      "implementation candidate rejected by trusted validation predicates",
    );
  }

  if (reportBytes === undefined) {
    rejectValidation(
      "orchestration_invariant_failed",
      "implementation report bytes unavailable after binding verification",
    );
  }

  // --- Raw report parse + schema + cross-field (no policy_version in raw) ---
  const parsed = validateImplementationReportBytes(reportBytes);

  if (parsed.status !== candidate.status) {
    rejectValidation(
      "orchestration_invariant_failed",
      "raw report status does not match candidate status",
    );
  }
  if (parsed.taskId !== input.expectedReportTaskId) {
    rejectValidation(
      "orchestration_invariant_failed",
      "raw report task_id does not match expectedReportTaskId",
    );
  }

  // Status/source branch mapping.
  if (candidate.status === "completed") {
    if (
      candidate.source.kind !== "validation" ||
      candidate.source.validationKind !== "passed"
    ) {
      rejectValidation(
        "orchestration_invariant_failed",
        "completed candidate requires validation/passed source",
      );
    }
  } else if (
    !(
      candidate.source.kind === "executor_blocked" ||
      (candidate.source.kind === "validation" &&
        candidate.source.validationKind === "blocked_external")
    )
  ) {
    rejectValidation(
      "orchestration_invariant_failed",
      "blocked candidate requires blocked source branch",
    );
  }

  // Policy version: trusted envelope SemVer vs closed expected (never raw JSON).
  if (candidate.policyVersion !== input.expectedAgentPolicyVersion) {
    rejectValidation(
      "agent_policy_version_mismatch",
      "implementation candidate policyVersion does not match expectedAgentPolicyVersion",
    );
  }

  const reviewerEvidenceSet = composeReviewerEvidenceSet({
    report: candidate.report,
    source: candidate.source,
  });

  const validatedTreeRevision = sourceTreeRevision(candidate.source);
  const base = {
    report: candidate.report,
    executionScopeKey: input.expectedExecutionScopeKey,
    taskKey: input.expectedTaskKey,
    // Trusted only after raw report.task_id === expectedReportTaskId.
    reportTaskId: input.expectedReportTaskId,
    requestCorrelationId: input.expectedRequestCorrelationId,
    logicalImplementationAttempt: input.expectedLogicalImplementationAttempt,
    source: candidate.source,
    validatedTreeRevision,
    reviewerEvidenceSet,
    // Equality already proved candidate compatibility — copy closed expected.
    policyVersion: input.expectedAgentPolicyVersion,
    schemaVersion: parsed.schemaVersion,
  };

  if (candidate.status === "completed") {
    const completed: ValidatedCompletedImplementationReport = {
      status: "completed",
      ...base,
      source: candidate.source,
    };
    return completed;
  }

  const blocked: ValidatedBlockedImplementationReport = {
    status: "blocked",
    ...base,
    source: candidate.source,
    declaredExternalBlockCodes: candidate.source.externalBlockCodes,
  };
  return blocked;
}

function bindingLabels(
  kind: string,
  source: ValidateImplementationReportInput["candidate"]["source"],
): string[] {
  if (kind === "executor_blocked") {
    return [
      "candidate.report",
      "source.blockerEvidence",
      "source.workspaceMeasurement.measurement",
    ];
  }
  if (
    source.kind === "validation" &&
    source.validationKind === "blocked_external"
  ) {
    return ["candidate.report", "source.validationResult"];
  }
  return ["candidate.report", "source.validationResult"];
}
