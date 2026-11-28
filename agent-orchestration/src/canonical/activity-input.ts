import type { ArtifactBinding } from "../contracts/artifacts.js";
import type {
  CommitAcceptedRevisionInput,
  CommitExecutionAuthorityV1,
} from "../contracts/commit.js";
import type { ActivityInputDigest } from "../contracts/digests.js";
import type {
  RunCorrectionInput,
  RunExecutorInput,
} from "../contracts/executor.js";
import type {
  AssembleImplementationReportInput,
  RunValidationInput,
} from "../contracts/validation-activity.js";
import type {
  CleanupCancellationSnapshotAuthorizationsInput,
  CleanupWorkspaceInput,
  MeasureWorkspaceRevisionInput,
  PrepareWorkspaceInput,
} from "../contracts/workspace.js";
import type {
  CorrectionTrigger,
  PrepareReviewSnapshotInput,
  ReviewSnapshotRef,
  RunReviewerInput,
  ValidatedAcceptedReview,
} from "../contracts/review.js";
import type { LoadTaskContextInput } from "../contracts/task-context.js";
import type { WorkspaceRef } from "../contracts/identifiers.js";
import type { ImplementationSourceProvenance } from "../contracts/sources.js";
import type {
  ReviewerEvidenceSet,
  ValidatedImplementationReport,
} from "../contracts/validation.js";
import type { TrustedTaskExecutionAuthority } from "../plan/execution-authority.js";
import { canonicalizeImplementationSourceProvenance } from "./implementation-source.js";
import { brandActivityInputDigest } from "../decode/digests.js";
import { sha256HexDigest } from "../validate/hash.js";

function canonicalizeTrustedTaskExecutionAuthority(
  authority: TrustedTaskExecutionAuthority,
): unknown {
  return {
    schemaVersion: authority.schemaVersion,
    planDigest: authority.planDigest,
    sourceRepositoryKey: authority.sourceRepositoryKey,
    planSourceRevision: authority.planSourceRevision,
    sourcePlanLocator: authority.sourcePlanLocator,
    taskKey: authority.taskKey,
    definitionDigest: authority.definitionDigest,
  };
}

/**
 * Production ActivityInputDigest = sha256(versioned canonical semantic input).
 * Semantic identity only — never classified as artifact_digest_mismatch.
 */
export function sha256ActivityInputDigest(
  canonicalUtf8: string,
): ActivityInputDigest {
  return brandActivityInputDigest(
    sha256HexDigest(new TextEncoder().encode(canonicalUtf8)),
  );
}

export function canonicalizePrepareWorkspaceInput(
  input: PrepareWorkspaceInput,
): string {
  return JSON.stringify({
    schemaVersion: "activity-input/prepare-workspace/1",
    ...(input.taskDefinitionAuthority === undefined ? {} : {
      taskDefinitionAuthority: canonicalizeTrustedTaskExecutionAuthority(input.taskDefinitionAuthority),
    }),
    repositoryKey: input.repositoryKey,
    baseRevision: input.baseRevision,
    executionScopeKey: input.executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
  });
}

export function digestPrepareWorkspaceInput(
  input: PrepareWorkspaceInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(canonicalizePrepareWorkspaceInput(input));
}

export function canonicalizeMeasureWorkspaceRevisionInput(
  input: MeasureWorkspaceRevisionInput,
): string {
  return JSON.stringify({
    schemaVersion: "activity-input/measure-workspace-revision/1",
    ...(input.taskDefinitionAuthority === undefined ? {} : {
      taskDefinitionAuthority: canonicalizeTrustedTaskExecutionAuthority(input.taskDefinitionAuthority),
    }),
    workspaceRef: canonicalizeWorkspaceRef(input.workspaceRef),
    executionScopeKey: input.executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
    logicalImplementationAttempt: input.logicalImplementationAttempt,
  });
}

export function digestMeasureWorkspaceRevisionInput(
  input: MeasureWorkspaceRevisionInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(
    canonicalizeMeasureWorkspaceRevisionInput(input),
  );
}

export function canonicalizePrepareReviewSnapshotInput(
  input: PrepareReviewSnapshotInput,
): string {
  return JSON.stringify({
    schemaVersion: "activity-input/prepare-review-snapshot/1",
    workspaceRef: canonicalizeWorkspaceRef(input.workspaceRef),
    treeRevision: input.treeRevision,
    implementationReport: canonicalizeArtifactBinding(
      input.implementationReport,
    ),
    executionScopeKey: input.executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
    logicalReviewAttempt: input.logicalReviewAttempt,
  });
}

export function digestPrepareReviewSnapshotInput(
  input: PrepareReviewSnapshotInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(
    canonicalizePrepareReviewSnapshotInput(input),
  );
}

export function canonicalizeCleanupWorkspaceInput(
  input: CleanupWorkspaceInput,
): string {
  return JSON.stringify({
    schemaVersion: "activity-input/cleanup-workspace/1",
    workspaceRef: canonicalizeWorkspaceRef(input.workspaceRef),
    executionScopeKey: input.executionScopeKey,
    requestCorrelationId: input.requestCorrelationId,
  });
}

export function digestCleanupWorkspaceInput(
  input: CleanupWorkspaceInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(canonicalizeCleanupWorkspaceInput(input));
}

export function canonicalizeCleanupCancellationSnapshotAuthorizationsInput(
  input: CleanupCancellationSnapshotAuthorizationsInput,
): string {
  return JSON.stringify({
    schemaVersion: "activity-input/cleanup-cancellation-snapshot-auth/1",
    executionScopeKey: input.executionScopeKey,
    requestCorrelationId: input.requestCorrelationId,
  });
}

export function digestCleanupCancellationSnapshotAuthorizationsInput(
  input: CleanupCancellationSnapshotAuthorizationsInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(
    canonicalizeCleanupCancellationSnapshotAuthorizationsInput(input),
  );
}

export function canonicalizeRunExecutorInput(input: RunExecutorInput): string {
  const body: Record<string, unknown> = {
    schemaVersion: "activity-input/run-executor/1",
    workspaceRef: canonicalizeWorkspaceRef(input.workspaceRef),
    executionScopeKey: input.executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
    logicalImplementationAttempt: input.logicalImplementationAttempt,
    renderAttempt: input.renderAttempt,
    agentPolicyVersion: input.agentPolicyVersion,
  };
  if (input.taskDefinitionAuthority !== undefined) {
    body.taskDefinitionAuthority = canonicalizeTrustedTaskExecutionAuthority(
      input.taskDefinitionAuthority,
    );
  }
  if (input.recoveryContext !== undefined) {
    body.recoveryContext = input.recoveryContext;
  }
  return JSON.stringify(body);
}

export function digestRunExecutorInput(
  input: RunExecutorInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(canonicalizeRunExecutorInput(input));
}

function canonicalizeCorrectionTrigger(trigger: CorrectionTrigger): unknown {
  if (trigger.kind === "validation_failed") {
    return {
      kind: "validation_failed",
      validationResult: canonicalizeArtifactBinding(trigger.validationResult),
      priorDraft: canonicalizeArtifactBinding(trigger.priorDraft),
    };
  }
  return {
    kind: "changes_required",
    implementationReport: canonicalizeArtifactBinding(
      trigger.implementationReport,
    ),
    reviewResult: canonicalizeArtifactBinding(trigger.reviewResult),
  };
}

export function canonicalizeRunCorrectionInput(
  input: RunCorrectionInput,
): string {
  const body: Record<string, unknown> = {
    schemaVersion: "activity-input/run-correction/1",
    workspaceRef: canonicalizeWorkspaceRef(input.workspaceRef),
    executionScopeKey: input.executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
    logicalImplementationAttempt: input.logicalImplementationAttempt,
    renderAttempt: input.renderAttempt,
    agentPolicyVersion: input.agentPolicyVersion,
    trigger: canonicalizeCorrectionTrigger(input.trigger),
  };
  if (input.taskDefinitionAuthority !== undefined) {
    body.taskDefinitionAuthority = canonicalizeTrustedTaskExecutionAuthority(
      input.taskDefinitionAuthority,
    );
  }
  if (input.recoveryContext !== undefined) {
    body.recoveryContext = input.recoveryContext;
  }
  return JSON.stringify(body);
}

export function digestRunCorrectionInput(
  input: RunCorrectionInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(canonicalizeRunCorrectionInput(input));
}

export function canonicalizeLoadTaskContextInput(
  input: LoadTaskContextInput,
): string {
  const body: Record<string, unknown> = {
    schemaVersion: "activity-input/load-task-context/1",
    repositoryKey: input.repositoryKey,
    taskKey: input.taskKey,
    executionScopeKey: input.executionScopeKey,
    requestCorrelationId: input.requestCorrelationId,
    agentPolicyVersion: input.agentPolicyVersion,
  };
  if (input.taskDefinitionAuthority !== undefined) {
    body.taskDefinitionAuthority = canonicalizeTrustedTaskExecutionAuthority(
      input.taskDefinitionAuthority,
    );
  }
  if (input.verificationAuthority !== undefined) {
    body.verificationAuthority = input.verificationAuthority;
  }
  return JSON.stringify(body);
}

export function digestLoadTaskContextInput(
  input: LoadTaskContextInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(canonicalizeLoadTaskContextInput(input));
}

export function canonicalizeRunValidationInput(
  input: RunValidationInput,
): string {
  const body: Record<string, unknown> = {
    schemaVersion: "activity-input/run-validation/1",
    workspaceRef: canonicalizeWorkspaceRef(input.workspaceRef),
    executionScopeKey: input.executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
    logicalImplementationAttempt: input.logicalImplementationAttempt,
    executionDraft: canonicalizeArtifactBinding(input.executionDraft),
    workspaceChange: canonicalizeArtifactBinding(input.workspaceChange),
    taskNamedCommands: [...input.taskNamedCommands],
  };
  if (input.verificationAuthority !== undefined) {
    body.verificationAuthority = input.verificationAuthority;
  }
  return JSON.stringify(body);
}

export function digestRunValidationInput(
  input: RunValidationInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(canonicalizeRunValidationInput(input));
}

export function canonicalizeAssembleImplementationReportInput(
  input: AssembleImplementationReportInput,
): string {
  return JSON.stringify({
    schemaVersion: "activity-input/assemble-implementation-report/1",
    executionScopeKey: input.executionScopeKey,
    taskKey: input.taskKey,
    reportTaskId: input.reportTaskId,
    requestCorrelationId: input.requestCorrelationId,
    logicalImplementationAttempt: input.logicalImplementationAttempt,
    source: canonicalizeSourceForActivityInput(input.source),
    executionDraft:
      input.executionDraft === null
        ? null
        : canonicalizeArtifactBinding(input.executionDraft),
    workspaceChange:
      input.workspaceChange === null
        ? null
        : canonicalizeArtifactBinding(input.workspaceChange),
    observedPolicyVersion: input.observedPolicyVersion,
  });
}

export function digestAssembleImplementationReportInput(
  input: AssembleImplementationReportInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(
    canonicalizeAssembleImplementationReportInput(input),
  );
}

export function canonicalizeRunReviewerInput(input: RunReviewerInput): string {
  const body: Record<string, unknown> = {
    schemaVersion: "activity-input/run-reviewer/1",
    implementation: canonicalizeValidatedImplementationReport(
      input.implementation,
    ),
    reviewSnapshotRef: canonicalizeReviewSnapshotRef(input.reviewSnapshotRef),
    evidenceSet: canonicalizeReviewerEvidenceSet(input.evidenceSet),
    executionScopeKey: input.executionScopeKey,
    taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId,
    logicalReviewAttempt: input.logicalReviewAttempt,
    renderAttempt: input.renderAttempt,
  };
  if (input.finalReviewRound === true) {
    body.finalReviewRound = true;
  }
  if (input.priorReviewResult !== undefined) {
    body.priorReviewResult = canonicalizeArtifactBinding(input.priorReviewResult);
  }
  return JSON.stringify(body);
}

export function digestRunReviewerInput(
  input: RunReviewerInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(canonicalizeRunReviewerInput(input));
}

export function canonicalizeCommitAcceptedRevisionInput(
  input: CommitAcceptedRevisionInput,
): string {
  return JSON.stringify(commitAcceptedRevisionInputShape(input));
}

export function digestCommitAcceptedRevisionInput(
  input: CommitAcceptedRevisionInput,
): ActivityInputDigest {
  return sha256ActivityInputDigest(
    canonicalizeCommitAcceptedRevisionInput(input),
  );
}

export function canonicalizeCommitExecutionAuthority(
  authority: CommitExecutionAuthorityV1,
): unknown {
  return {
    schemaVersion: authority.schemaVersion,
    repositoryKey: authority.repositoryKey,
    targetRef: authority.targetRef,
    authorName: authority.authorName,
    authorEmail: authority.authorEmail,
    committerName: authority.committerName,
    committerEmail: authority.committerEmail,
    trustedCommitMessage: authority.trustedCommitMessage,
  };
}

/**
 * Canonical commit Activity identity: accepted-revision input + trusted
 * execution authority (repositoryKey/targetRef/author/committer/message).
 */
export function canonicalizeCommitAcceptedRevisionInvocation(input: {
  input: CommitAcceptedRevisionInput;
  authority: CommitExecutionAuthorityV1;
}): string {
  return JSON.stringify({
    schemaVersion: "activity-input/commit-accepted-revision-invocation/1",
    acceptedRevisionInput: commitAcceptedRevisionInputShape(input.input),
    authority: canonicalizeCommitExecutionAuthority(input.authority),
  });
}

export function digestCommitAcceptedRevisionInvocation(input: {
  input: CommitAcceptedRevisionInput;
  authority: CommitExecutionAuthorityV1;
}): ActivityInputDigest {
  return sha256ActivityInputDigest(
    canonicalizeCommitAcceptedRevisionInvocation(input),
  );
}

function commitAcceptedRevisionInputShape(
  input: CommitAcceptedRevisionInput,
): unknown {
  return {
    schemaVersion: "activity-input/commit-accepted-revision/1",
    sourceWorkflowId: input.sourceWorkflowId,
    sourceFirstExecutionRunId: input.sourceFirstExecutionRunId,
    commitTimestampUnixSeconds: input.commitTimestampUnixSeconds,
    ...(input.commitMessageFormat === undefined ? {} : { commitMessageFormat: input.commitMessageFormat }),
    ...(input.taskDefinitionAuthority === undefined ? {} : {
      taskDefinitionAuthority: canonicalizeTrustedTaskExecutionAuthority(input.taskDefinitionAuthority),
    }),
    readyForCommit: {
      outcome: input.readyForCommit.outcome,
      executionScopeKey: input.readyForCommit.executionScopeKey,
      taskKey: input.readyForCommit.taskKey,
      requestCorrelationId: input.readyForCommit.requestCorrelationId,
      attempts: input.readyForCommit.attempts,
      acceptedRevision: input.readyForCommit.acceptedRevision,
      implementation: canonicalizeValidatedImplementationReport(
        input.readyForCommit.implementation,
      ),
      review: canonicalizeValidatedAcceptedReview(input.readyForCommit.review),
    },
  };
}

function canonicalizeValidatedAcceptedReview(
  review: ValidatedAcceptedReview,
): unknown {
  return {
    verdict: review.verdict,
    review: canonicalizeArtifactBinding(review.review),
    executionScopeKey: review.executionScopeKey,
    reviewedEvidenceSetDigest: review.reviewedEvidenceSetDigest,
    reviewedImplementationReport: canonicalizeArtifactBinding(
      review.reviewedImplementationReport,
    ),
    reviewedTreeRevision: review.reviewedTreeRevision,
    reviewedSnapshotId: review.reviewedSnapshotId,
    reviewedSnapshotContentDigest: review.reviewedSnapshotContentDigest,
    reviewedSnapshotAuthorizationDigest:
      review.reviewedSnapshotAuthorizationDigest,
    taskKey: review.taskKey,
    requestCorrelationId: review.requestCorrelationId,
    logicalReviewAttempt: review.logicalReviewAttempt,
    renderAttempt: review.renderAttempt,
    policyVersion: review.policyVersion,
    schemaVersion: review.schemaVersion,
    blockingFindingCount: review.blockingFindingCount,
  };
}

function canonicalizeValidatedImplementationReport(
  report: ValidatedImplementationReport,
): unknown {
  const base = {
    status: report.status,
    report: canonicalizeArtifactBinding(report.report),
    executionScopeKey: report.executionScopeKey,
    taskKey: report.taskKey,
    reportTaskId: report.reportTaskId,
    requestCorrelationId: report.requestCorrelationId,
    logicalImplementationAttempt: report.logicalImplementationAttempt,
    source: canonicalizeSourceForActivityInput(report.source),
    validatedTreeRevision: report.validatedTreeRevision,
    reviewerEvidenceSet: canonicalizeReviewerEvidenceSet(
      report.reviewerEvidenceSet,
    ),
    policyVersion: report.policyVersion,
    schemaVersion: report.schemaVersion,
  };
  if (report.status === "blocked") {
    return {
      ...base,
      declaredExternalBlockCodes: [...report.declaredExternalBlockCodes],
    };
  }
  return base;
}

function canonicalizeReviewSnapshotRef(ref: ReviewSnapshotRef): unknown {
  const a = ref.authorization;
  return {
    authorization: {
      schemaVersion: a.schemaVersion,
      snapshotId: a.snapshotId,
      objectRef: {
        objectId: a.objectRef.objectId,
        treeRevision: a.objectRef.treeRevision,
        contentDigest: a.objectRef.contentDigest,
      },
      sourceWorkspaceRef: { id: a.sourceWorkspaceRef.id },
      sourceImplementationReport: canonicalizeArtifactBinding(
        a.sourceImplementationReport,
      ),
      createdForExecutionScopeKey: a.createdForExecutionScopeKey,
      createdForTaskKey: a.createdForTaskKey,
      createdForRequestCorrelationId: a.createdForRequestCorrelationId,
      createdForLogicalReviewAttempt: a.createdForLogicalReviewAttempt,
    },
    authorizationDigest: ref.authorizationDigest,
  };
}

function canonicalizeReviewerEvidenceSet(set: ReviewerEvidenceSet): unknown {
  return {
    payload: {
      schemaVersion: set.payload.schemaVersion,
      items: set.payload.items.map((item) => canonicalizeArtifactBinding(item)),
    },
    digest: set.digest,
  };
}

function canonicalizeSourceForActivityInput(
  source: ImplementationSourceProvenance,
): unknown {
  // Reuse the versioned source canonicalization so ActivityInputDigest is
  // stable across structurally equal provenance values.
  return JSON.parse(canonicalizeImplementationSourceProvenance(source));
}

function canonicalizeWorkspaceRef(ref: WorkspaceRef): { id: string } {
  return { id: ref.id };
}

function canonicalizeArtifactBinding(binding: ArtifactBinding): {
  ref: string;
  digest: string;
} {
  return { ref: binding.ref, digest: binding.digest };
}
