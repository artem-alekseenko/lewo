import type { ArtifactBinding } from "../../src/contracts/artifacts.js";
import type { NonEmptyExternalBlockCodes } from "../../src/contracts/enums.js";
import type {
  ExecutionScopeKey,
  TreeRevision,
  WorkspaceRef,
} from "../../src/contracts/identifiers.js";
import type {
  ReviewSnapshotRef,
  ValidatedAcceptedReview,
  ValidatedBlockedReview,
  ValidatedChangesRequiredReview,
} from "../../src/contracts/review.js";
import type {
  ValidatedBlockedImplementationReport,
  ValidatedCompletedImplementationReport,
} from "../../src/contracts/validation.js";
import {
  brandExecutionScopeKey,
  decodeArtifactRef,
} from "../../src/decode/artifacts.js";
import {
  brandArtifactDigest,
  brandAuthorizationDigest,
  brandSnapshotContentDigest,
  decodeEvidenceSetDigest,
} from "../../src/decode/digests.js";
import { decodeAgentReportTaskId } from "../../src/pure/keys.js";

export const TA011_TREE =
  "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" as TreeRevision;
export const TA011_REPORT_TASK_ID = decodeAgentReportTaskId("T011");

function hexDigest(hexByte: string): `sha256:${string}` {
  return `sha256:${hexByte.repeat(32)}`;
}

export function digest(hexByte: string) {
  return brandArtifactDigest(hexDigest(hexByte));
}

export function evidenceDigest(hexByte: string) {
  return decodeEvidenceSetDigest(hexDigest(hexByte));
}

/** Build a structurally valid opaque ArtifactBinding for tests. */
export function binding(label: string, hexByte = "11"): ArtifactBinding {
  const stem = Buffer.from(label).toString("hex").padEnd(64, "0").slice(0, 64);
  return {
    ref: decodeArtifactRef(`ar1.${stem}`),
    digest: digest(hexByte),
  };
}

export function brandScope(scope: string): ExecutionScopeKey {
  return brandExecutionScopeKey(scope);
}

export function workspaceRef(id: string): WorkspaceRef {
  return { id } as WorkspaceRef;
}

export function completedImplementation(input: {
  scope: ExecutionScopeKey;
  taskKey: string;
  correlation: string;
  logicalImplementationAttempt: number;
  report?: ArtifactBinding;
  validationResult?: ArtifactBinding;
}): ValidatedCompletedImplementationReport {
  const report = input.report ?? binding("impl-report", "a1");
  const validationResult =
    input.validationResult ?? binding("validation-passed", "b1");
  const evidenceItem = binding("evidence-1", "c1");
  return {
    status: "completed",
    report,
    executionScopeKey: input.scope,
    taskKey: input.taskKey,
    reportTaskId: TA011_REPORT_TASK_ID,
    requestCorrelationId: input.correlation,
    logicalImplementationAttempt: input.logicalImplementationAttempt,
    source: {
      kind: "validation",
      validationKind: "passed",
      validationResult,
      treeRevision: TA011_TREE,
    },
    validatedTreeRevision: TA011_TREE,
    reviewerEvidenceSet: {
      payload: {
        schemaVersion: "reviewer-evidence-set/1",
        items: [evidenceItem],
      },
      digest: evidenceDigest("d1"),
    },
    policyVersion: "1.0.0",
    schemaVersion: "1.0.0",
  };
}

export function blockedImplementation(input: {
  scope: ExecutionScopeKey;
  taskKey: string;
  correlation: string;
  logicalImplementationAttempt: number;
  codes: NonEmptyExternalBlockCodes;
}): ValidatedBlockedImplementationReport {
  const report = binding("impl-blocked", "a2");
  const validationResult = binding("validation-blocked", "b2");
  const evidenceItem = binding("evidence-blocked", "c2");
  return {
    status: "blocked",
    report,
    executionScopeKey: input.scope,
    taskKey: input.taskKey,
    reportTaskId: TA011_REPORT_TASK_ID,
    requestCorrelationId: input.correlation,
    logicalImplementationAttempt: input.logicalImplementationAttempt,
    source: {
      kind: "validation",
      validationKind: "blocked_external",
      validationResult,
      treeRevision: TA011_TREE,
      externalBlockCodes: input.codes,
    },
    validatedTreeRevision: TA011_TREE,
    reviewerEvidenceSet: {
      payload: {
        schemaVersion: "reviewer-evidence-set/1",
        items: [evidenceItem],
      },
      digest: evidenceDigest("d2"),
    },
    policyVersion: "1.0.0",
    schemaVersion: "1.0.0",
    declaredExternalBlockCodes: input.codes,
  };
}

export function acceptedReview(input: {
  implementation: ValidatedCompletedImplementationReport;
  logicalReviewAttempt: number;
  renderAttempt: number;
  /** When provided, snapshot provenance fields are derived from this exact ref. */
  reviewSnapshotRef?: ReviewSnapshotRef;
}): ValidatedAcceptedReview {
  const snap = input.reviewSnapshotRef;
  return {
    verdict: "accepted",
    review: binding(
      `review-${input.logicalReviewAttempt}-${input.renderAttempt}`,
      "e1",
    ),
    executionScopeKey: input.implementation.executionScopeKey,
    reviewedEvidenceSetDigest: input.implementation.reviewerEvidenceSet.digest,
    reviewedImplementationReport: input.implementation.report,
    reviewedTreeRevision: input.implementation.validatedTreeRevision,
    reviewedSnapshotId:
      snap?.authorization.snapshotId ?? `snap.${"1".repeat(64)}`,
    reviewedSnapshotContentDigest:
      snap?.authorization.objectRef.contentDigest ??
      brandSnapshotContentDigest(hexDigest("f1")),
    reviewedSnapshotAuthorizationDigest:
      snap?.authorizationDigest ?? brandAuthorizationDigest(hexDigest("f2")),
    taskKey: input.implementation.taskKey,
    requestCorrelationId: input.implementation.requestCorrelationId,
    logicalReviewAttempt: input.logicalReviewAttempt,
    renderAttempt: input.renderAttempt,
    policyVersion: "1.0.0",
    schemaVersion: "1.0.0",
    blockingFindingCount: 0,
  };
}

export function changesRequiredReview(input: {
  implementation: ValidatedCompletedImplementationReport;
  logicalReviewAttempt: number;
  renderAttempt: number;
}): ValidatedChangesRequiredReview {
  return {
    ...acceptedReview(input),
    verdict: "changes_required",
    blockingFindingCount: 1,
  };
}

export function blockedReview(input: {
  implementation: ValidatedBlockedImplementationReport;
  logicalReviewAttempt: number;
  renderAttempt: number;
  reviewSnapshotRef?: ReviewSnapshotRef;
}): ValidatedBlockedReview {
  const snap = input.reviewSnapshotRef;
  return {
    verdict: "blocked",
    review: binding("review-blocked", "e2"),
    executionScopeKey: input.implementation.executionScopeKey,
    reviewedEvidenceSetDigest: input.implementation.reviewerEvidenceSet.digest,
    reviewedImplementationReport: input.implementation.report,
    reviewedTreeRevision: input.implementation.validatedTreeRevision,
    reviewedSnapshotId:
      snap?.authorization.snapshotId ?? `snap.${"2".repeat(64)}`,
    reviewedSnapshotContentDigest:
      snap?.authorization.objectRef.contentDigest ??
      brandSnapshotContentDigest(hexDigest("f3")),
    reviewedSnapshotAuthorizationDigest:
      snap?.authorizationDigest ?? brandAuthorizationDigest(hexDigest("f4")),
    taskKey: input.implementation.taskKey,
    requestCorrelationId: input.implementation.requestCorrelationId,
    logicalReviewAttempt: input.logicalReviewAttempt,
    renderAttempt: input.renderAttempt,
    policyVersion: "1.0.0",
    schemaVersion: "1.0.0",
    blockingFindingCount: 0,
    externalBlockCodes: input.implementation.declaredExternalBlockCodes,
  };
}

export function snapshotRef(input: {
  scope: ExecutionScopeKey;
  taskKey: string;
  correlation: string;
  logicalReviewAttempt: number;
  implementationReport: ArtifactBinding;
  workspaceRef: WorkspaceRef;
}): ReviewSnapshotRef {
  return {
    authorization: {
      schemaVersion: "review-snapshot-authorization/2",
      sourceRepositoryKey: "demo-repo",
      sourceBaseRevision: "a".repeat(40),
      snapshotId: `snap.${String(input.logicalReviewAttempt)}${"a".repeat(63)}`,
      objectRef: {
        objectId: `obj.${"b".repeat(64)}`,
        treeRevision: TA011_TREE,
        contentDigest: brandSnapshotContentDigest(hexDigest("aa")),
      },
      sourceWorkspaceRef: input.workspaceRef,
      sourceImplementationReport: input.implementationReport,
      createdForExecutionScopeKey: input.scope,
      createdForTaskKey: input.taskKey,
      createdForRequestCorrelationId: input.correlation,
      createdForLogicalReviewAttempt: input.logicalReviewAttempt,
    },
    authorizationDigest: brandAuthorizationDigest(hexDigest("bb")),
  };
}
