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
import { brandCandidateAgentPolicyVersion } from "../../src/decode/candidates.js";
import { digestReviewerEvidenceSetPayload } from "../../src/validate/evidence-set.js";
import { validateImplementationReport } from "../../src/validate/implementation-report.js";
import { ReviewerService } from "../../src/reviewer/service.js";
import { FakeReviewerModel } from "../../src/reviewer/model.js";
import type { ReviewerRuntimeConfig } from "../../src/reviewer/config.js";
import { FilesystemArtifactStore } from "../../src/storage/filesystem-artifact-store.js";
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

export const TA010_TASK_KEY = "demo-task";
export const TA010_REPORT_TASK_ID = "T010" as AgentReportTaskId;
export const TA010_POLICY = "1.0.0" as AgentPolicyVersion;

export function makeReviewerConfig(input: {
  storageRoot: string;
  backend?: "codex" | "cursor";
}): ReviewerRuntimeConfig {
  return {
    storageRoot: input.storageRoot,
    backend: input.backend ?? "codex",
    codexModel: "test-review-model",
    cursorModel: "test-cursor-review-model",
    processTimeoutMs: 15_000,
    maxStdoutBytes: 64_000,
    maxStderrBytes: 64_000,
    codexExecutable: "codex",
    cursorAgentExecutable: "agent",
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
}> {
  const reportTaskId = input?.reportTaskId ?? TA010_REPORT_TASK_ID;
  const { repoRoot, headCommit } = makeGitRepo();
  const { storageRoot, service: workspaceService } =
    makeWorkspaceService(repoRoot);
  const prepared = prepareOwnedWorkspace({
    workspaceService,
    headCommit,
  });
  const worktreeAbs = resolveOwnedWorkspacePath({
    storageRoot,
    executionScopeKey: prepared.scope,
    repositoryRoot: repoRoot,
  });
  writeWorktreeFile(worktreeAbs, "note.txt", "ta010 review subject\n");
  const treeRevision = measureTrustedTreeRevision(worktreeAbs);

  const artifactStore = new FilesystemArtifactStore(storageRoot);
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
    config: makeReviewerConfig({ storageRoot }),
    reviewerModel: fakeModel,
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
