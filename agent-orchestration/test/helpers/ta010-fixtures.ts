import type { ValidateImplementationReportInput } from "../../src/contracts/candidates.js";
import type { AgentPolicyVersion } from "../../src/contracts/enums.js";
import type {
  ReviewSnapshotRef,
  RunReviewerInput,
} from "../../src/contracts/review.js";
import type {
  ReviewerEvidenceSet,
  ValidatedImplementationReport,
} from "../../src/contracts/validation.js";
import type { AgentReportTaskId } from "../../src/contracts/identifiers.js";
import fs from "node:fs";
import path from "node:path";
import { brandCandidateAgentPolicyVersion } from "../../src/decode/candidates.js";
import { digestReviewerEvidenceSetPayload } from "../../src/validate/evidence-set.js";
import { validateImplementationReport } from "../../src/validate/implementation-report.js";
import { ReviewerService } from "../../src/reviewer/service.js";
import { FakeReviewerModel } from "../../src/reviewer/model.js";
import type { ReviewerRuntimeConfig } from "../../src/reviewer/config.js";
import type { FilesystemArtifactStore } from "../../src/storage/filesystem-artifact-store.js";
import { runRootSegments } from "../../src/storage/layout.js";
import { hashToSafeFileStem } from "../../src/storage/opaque-id.js";
import { resolveOwnedWorkspacePath } from "../../src/workspace/owned-workspace-path.js";
import { measureTrustedTreeRevision } from "../../src/workspace/git-workspace.js";
import {
  acceptedReviewResult,
  completedImplementationReport,
  validationResultBytes,
} from "./ta006-fixtures.js";
import {
  makeGitRepo,
  makeWorkspaceService,
  writeWorktreeFile,
} from "./ta007-fixtures.js";
import { prepareOwnedWorkspace } from "./ta008-fixtures.js";
import {
  reviewerCapabilitiesFromLayout,
  type DevCapabilityLayout,
} from "./ta013-capabilities.js";

export const TA010_TASK_KEY = "demo-task";
export const TA010_REPORT_TASK_ID = "T010" as AgentReportTaskId;
export const TA010_POLICY = "1.0.0" as AgentPolicyVersion;

type ReviewerFixture = Awaited<ReturnType<typeof prepareReviewerFixture>>;

export function reviewerAttemptClaimPath(
  f: ReviewerFixture,
  key: string,
): string {
  return path.join(
    f.layout.roots["reviewer-attempts"],
    ...runRootSegments(f.scope),
    "reviewer-attempts",
    `${hashToSafeFileStem(key)}.json`,
  );
}

export function reviewerClaimExists(f: ReviewerFixture, key: string): boolean {
  return fs.existsSync(reviewerAttemptClaimPath(f, key));
}

export function workspaceArtifactPath(f: ReviewerFixture, ref: string): string {
  return path.join(
    f.layout.roots["artifacts.workspace"],
    ...runRootSegments(f.scope),
    "artifacts",
    hashToSafeFileStem(ref),
  );
}

export function reviewerArtifactPath(f: ReviewerFixture, ref: string): string {
  return path.join(
    f.layout.roots["artifacts.reviewer"],
    ...runRootSegments(f.scope),
    "artifacts",
    hashToSafeFileStem(ref),
  );
}

export function reviewerIdempotencyPath(f: ReviewerFixture, key: string): string {
  return path.join(
    f.layout.roots["idempotency.reviewer"],
    ...runRootSegments(f.scope),
    "idempotency",
    `${hashToSafeFileStem(key)}.json`,
  );
}

export function snapshotObjectPath(f: ReviewerFixture, objectId: string): string {
  return path.join(
    f.layout.roots["snapshot-objects"],
    "snapshots",
    "objects",
    objectId,
  );
}

export function snapshotAuthorizationPath(
  f: ReviewerFixture,
  snapshotId: string,
): string {
  return path.join(
    f.layout.roots["snapshot-authorizations"],
    ...runRootSegments(f.scope),
    "snapshot-authorizations",
    `${hashToSafeFileStem(snapshotId)}.json`,
  );
}

export function reviewerViewsRunPath(f: ReviewerFixture): string {
  return path.join(
    f.layout.roots["reviewer-views"],
    ...runRootSegments(f.scope),
    "reviewer-views",
  );
}

export function reviewerOutputsDir(f: ReviewerFixture, key: string): string {
  return path.join(
    f.layout.roots["reviewer-views"],
    ...runRootSegments(f.scope),
    "reviewer-outputs",
    hashToSafeFileStem(key),
  );
}

export function makeReviewerConfig(input: {
  layout: DevCapabilityLayout;
  backend?: "codex" | "cursor" | "claude";
}): ReviewerRuntimeConfig {
  return {
    capabilities: reviewerCapabilitiesFromLayout(input.layout),
    backend: input.backend ?? "codex",
    codexModel: "test-review-model",
    cursorModel: "test-cursor-review-model",
    processTimeoutMs: 15_000,
    maxStdoutBytes: 64_000,
    maxStderrBytes: 64_000,
    codexExecutable: "codex",
    cursorAgentExecutable: "agent",
    claudeExecutable: "claude",
    ...(input.backend === "claude"
      ? {
          claudeModel: "claude-opus-5-5",
          claudeInvocationModel: "claude-opus-5-5",
          reasoningEffort: "high",
        }
      : {}),
  };
}

export async function prepareReviewerFixture(input?: {
  reportTaskId?: AgentReportTaskId;
  reviewText?: string;
}): Promise<{
  storageRoot: string;
  repoRoot: string;
  workspaceService: ReturnType<typeof makeWorkspaceService>["service"];
  worktreeAbs: string;
  correlation: string;
  workflowId: string;
  scope: ReturnType<typeof prepareOwnedWorkspace>["scope"];
  workspaceRef: { __brand: "WorkspaceRef"; id: string };
  treeRevision: string;
  implementation: ValidatedImplementationReport;
  reviewSnapshotRef: ReviewSnapshotRef;
  fakeModel: FakeReviewerModel;
  reviewer: ReviewerService;
  runInput: RunReviewerInput;
  artifactStore: FilesystemArtifactStore;
  layout: DevCapabilityLayout;
}> {
  const reportTaskId = input?.reportTaskId ?? TA010_REPORT_TASK_ID;
  const { repoRoot, headCommit } = makeGitRepo();
  const { storageRoot, layout, service: workspaceService } =
    makeWorkspaceService(repoRoot);
  const prepared = prepareOwnedWorkspace({
    workspaceService,
    headCommit,
  });
  const worktreeAbs = resolveOwnedWorkspacePath({
    workspacesRoot: workspaceService.storageRoot,
    executionScopeKey: prepared.scope,
    repositoryRoot: repoRoot,
  });
  writeWorktreeFile(worktreeAbs, "note.txt", "ta010 review subject\n");
  const treeRevision = measureTrustedTreeRevision(worktreeAbs);

  const artifactStore = workspaceService.artifactStore;
  const validationBytes = new TextEncoder().encode(
    validationResultBytes("passed"),
  );
  const validationResult = artifactStore.publish({
    executionScopeKey: prepared.scope,
    logicalIdentity: "ta010:validation:passed",
    bytes: validationBytes,
  });
  const reportBytes = new TextEncoder().encode(
    completedImplementationReport(reportTaskId),
  );
  const report = artifactStore.publish({
    executionScopeKey: prepared.scope,
    logicalIdentity: "ta010:implementation:completed",
    bytes: reportBytes,
  });

  const source = {
    kind: "validation" as const,
    validationKind: "passed" as const,
    validationResult,
    treeRevision,
  };
  const validateInput: ValidateImplementationReportInput = {
    candidate: {
      status: "completed",
      report,
      executionScopeKey: prepared.scope,
      sourceTaskKey: TA010_TASK_KEY,
      sourceRequestCorrelationId: prepared.correlation,
      logicalImplementationAttempt: 0,
      policyVersion: brandCandidateAgentPolicyVersion(TA010_POLICY),
      source,
    },
    expectedSource: structuredClone(source),
    expectedExecutionScopeKey: prepared.scope,
    expectedTreeRevision: treeRevision,
    expectedTaskKey: TA010_TASK_KEY,
    expectedReportTaskId: reportTaskId,
    expectedRequestCorrelationId: prepared.correlation,
    expectedLogicalImplementationAttempt: 0,
    expectedAgentPolicyVersion: TA010_POLICY,
  };
  const implementation = await validateImplementationReport(validateInput, {
    async read(ref) {
      return artifactStore.read({
        executionScopeKey: prepared.scope,
        ref,
      });
    },
  });

  const reviewSnapshotRef = workspaceService.prepareReviewSnapshot({
    workspaceRef: prepared.workspaceRef,
    treeRevision,
    implementationReport: implementation.report,
    executionScopeKey: prepared.scope,
    taskKey: TA010_TASK_KEY,
    requestCorrelationId: prepared.correlation,
    logicalReviewAttempt: 0,
  });

  const reviewText = input?.reviewText ?? acceptedReviewResult(reportTaskId);
  const fakeModel = new FakeReviewerModel(reviewText);
  const reviewer = new ReviewerService({
    config: makeReviewerConfig({ layout }),
    reviewerModel: fakeModel,
    modelInvocationProvenanceMode: "test_harness_exempt",
  });

  const runInput: RunReviewerInput = {
    implementation,
    reviewSnapshotRef,
    evidenceSet: implementation.reviewerEvidenceSet,
    executionScopeKey: prepared.scope,
    taskKey: TA010_TASK_KEY,
    requestCorrelationId: prepared.correlation,
    logicalReviewAttempt: 0,
    renderAttempt: 0,
  };

  return {
    storageRoot,
    layout,
    repoRoot,
    workspaceService,
    worktreeAbs,
    correlation: prepared.correlation,
    workflowId: prepared.workflowId,
    scope: prepared.scope,
    workspaceRef: prepared.workspaceRef,
    treeRevision,
    implementation,
    reviewSnapshotRef,
    fakeModel,
    reviewer,
    runInput,
    artifactStore,
  };
}

export function reviewerHooks(
  scope: ReturnType<typeof prepareOwnedWorkspace>["scope"],
) {
  return { trustedExecutionScopeKey: scope };
}

/** Reordered evidence set with a freshly computed digest (internally valid). */
export function reorderEvidenceSet(
  evidence: ReviewerEvidenceSet,
): ReviewerEvidenceSet {
  const items = [...evidence.payload.items];
  if (items.length < 2) {
    throw new Error("need at least two evidence items to reorder");
  }
  const reordered = [items[1]!, items[0]!, ...items.slice(2)] as unknown as
    ReviewerEvidenceSet["payload"]["items"];
  return digestReviewerEvidenceSetPayload({
    schemaVersion: "reviewer-evidence-set/1",
    items: reordered,
  });
}
