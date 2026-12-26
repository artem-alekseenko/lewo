import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { randomUUID } from "node:crypto";
import type {
  CommitAcceptedRevisionInput,
  CommitTaskInput,
} from "../../src/contracts/commit.js";
import type { ReadyForCommitResult } from "../../src/contracts/results.js";
import type { ValidatedCompletedImplementationReport } from "../../src/contracts/validation.js";
import type { ValidatedAcceptedReview } from "../../src/contracts/review.js";
import type { WorkspaceRef } from "../../src/contracts/identifiers.js";
import { sha256AuthorizationDigest } from "../../src/canonical/review-snapshot-authorization.js";
import { CommitService } from "../../src/commit/service.js";
import type { CommitRuntimeConfig } from "../../src/commit/config.js";
import type { CommitServiceDeps } from "../../src/commit/service.js";
import { buildCommitWorkflowId } from "../../src/pure/commit-workflow-id.js";
import { buildWorkflowId } from "../../src/pure/workflow-id.js";
import { decodeAgentReportTaskId } from "../../src/pure/keys.js";
import { composeReviewerEvidenceSet } from "../../src/validate/evidence-set.js";
import { resolveOwnedWorkspacePath } from "../../src/workspace/owned-workspace-path.js";
import { sha256HexDigest } from "../../src/validate/hash.js";
import { hashToSafeFileStem } from "../../src/storage/opaque-id.js";
import { runRootSegments } from "../../src/storage/layout.js";
import { resolveContainedPath } from "../../src/storage/safe-path.js";
import { atomicPublishBytes } from "../../src/storage/atomic-file.js";
import {
  makeGitRepo,
  makeWorkspaceService,
  newCorrelationId,
  scopeFor,
  writeWorktreeFile,
  TA007_NAMESPACE,
  TA007_REPO_KEY,
  TA007_TASK_KEY,
} from "./ta007-fixtures.js";
import {
  commitCapabilitiesFromLayout,
  type DevCapabilityLayout,
} from "./ta013-capabilities.js";

export const TA012_NAMESPACE = TA007_NAMESPACE;
export const TA012_REPO_KEY = TA007_REPO_KEY;
export const TA012_TASK_KEY = TA007_TASK_KEY;
export const TA012_REPORT_TASK_ID = decodeAgentReportTaskId("T012");
export const TA012_TARGET_REF = "refs/heads/main";
export const TA012_AUTHOR_NAME = "Lewo Commit";
export const TA012_AUTHOR_EMAIL = "commit@lewo.test";

/** Fixed Temporal run UUID for deterministic commit Workflow IDs in unit tests. */
export const TA012_SOURCE_RUN_ID =
  "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";

export interface Ta012PreparedCommit {
  repoRoot: string;
  /** Development LEWO_STORAGE_ROOT parent (capability layout base). */
  storageRoot: string;
  layout: DevCapabilityLayout;
  headCommit: string;
  baseRevision: string;
  acceptedRevision: string;
  correlation: string;
  workflowId: string;
  sourceWorkflowId: string;
  sourceFirstExecutionRunId: string;
  commitWorkflowId: string;
  scope: ReturnType<typeof scopeFor>;
  workspaceRef: WorkspaceRef;
  worktreeAbs: string;
  workspaceService: ReturnType<typeof makeWorkspaceService>["service"];
  implementation: ValidatedCompletedImplementationReport;
  review: ValidatedAcceptedReview;
  readyForCommit: ReadyForCommitResult;
  config: CommitRuntimeConfig;
}

export function makeCommitRuntimeConfig(input: {
  layout: DevCapabilityLayout;
  repositoryRoot: string;
  repositoryKey?: string;
  targetRef?: string;
  authorName?: string;
  authorEmail?: string;
  committerName?: string;
  committerEmail?: string;
}): CommitRuntimeConfig {
  return {
    capabilities: commitCapabilitiesFromLayout(input.layout, {
      repositoryKey: input.repositoryKey ?? TA012_REPO_KEY,
      repositoryRoot: input.repositoryRoot,
    }),
    targetRef: input.targetRef ?? TA012_TARGET_REF,
    authorName: input.authorName ?? TA012_AUTHOR_NAME,
    authorEmail: input.authorEmail ?? TA012_AUTHOR_EMAIL,
    committerName: input.committerName ?? input.authorName ?? TA012_AUTHOR_NAME,
    committerEmail:
      input.committerEmail ?? input.authorEmail ?? TA012_AUTHOR_EMAIL,
  };
}

export function makeCommitService(
  config: CommitRuntimeConfig,
  hooks?: CommitServiceDeps["hooks"],
): CommitService {
  return hooks === undefined
    ? new CommitService({ config })
    : new CommitService({ config, hooks });
}

/**
 * Full happy-path durable state for CommitService / CommitTaskWorkflow tests:
 * git repo at base B → prepare workspace → modify → measure T → publish
 * artifacts → snapshot → cleanup (v2 tombstone) → ReadyForCommit(accepted=T).
 */
export function prepareReadyForCommitFixture(options?: {
  sourceFirstExecutionRunId?: string;
  correlation?: string;
  worktreeFileRelativePath?: string;
  worktreeFileContents?: string;
  skipCleanup?: boolean;
  frozenPlan?: { locator: string; contents: string; taskKey: string };
}): Ta012PreparedCommit {
  const { repoRoot, headCommit: initialCommit } = makeGitRepo();
  const frozenPlan = options?.frozenPlan;
  let headCommit = initialCommit;
  if (frozenPlan !== undefined) {
    writeWorktreeFile(repoRoot, frozenPlan.locator, frozenPlan.contents);
    runGit(repoRoot, ["add", "--", frozenPlan.locator]);
    runGit(repoRoot, ["commit", "-m", "docs(plan): define the commit test task"]);
    headCommit = gitRevParse(repoRoot, "HEAD");
  }
  const taskKey = frozenPlan?.taskKey ?? TA012_TASK_KEY;
  const { storageRoot, layout, service: workspaceService } =
    makeWorkspaceService(repoRoot);

  const correlation = options?.correlation ?? newCorrelationId();
  const sourceWorkflowId = buildWorkflowId(TA012_REPO_KEY, taskKey);
  const scope = scopeFor({
    workflowId: sourceWorkflowId,
    requestCorrelationId: correlation,
    namespace: TA012_NAMESPACE,
  });
  const sourceFirstExecutionRunId =
    options?.sourceFirstExecutionRunId ?? TA012_SOURCE_RUN_ID;
  const commitWorkflowId = buildCommitWorkflowId(sourceFirstExecutionRunId);

  const workspaceRef = workspaceService.prepareWorkspace({
    repositoryKey: TA012_REPO_KEY,
    baseRevision: headCommit,
    executionScopeKey: scope,
    taskKey,
    requestCorrelationId: correlation,
  });

  const worktreeAbs = resolveOwnedWorkspacePath({
    workspacesRoot: workspaceService.storageRoot,
    executionScopeKey: scope,
    repositoryRoot: repoRoot,
  });

  writeWorktreeFile(
    worktreeAbs,
    options?.worktreeFileRelativePath ?? "feature.txt",
    options?.worktreeFileContents ?? "ta012 accepted change\n",
  );

  const measurement = workspaceService.measureWorkspaceRevision({
    workspaceRef,
    executionScopeKey: scope,
    taskKey,
    requestCorrelationId: correlation,
    logicalImplementationAttempt: 0,
  });
  const acceptedRevision = measurement.treeRevision;

  const artifactStore = workspaceService.artifactStore;
  const validationResult = artifactStore.publish({
    executionScopeKey: scope,
    logicalIdentity: "ta012:validation:passed",
    bytes: new TextEncoder().encode(
      JSON.stringify({
        schemaVersion: "validation-result/1",
        status: "passed",
        taskKey,
      }),
    ),
  });
  const report = artifactStore.publish({
    executionScopeKey: scope,
    logicalIdentity: "ta012:implementation:completed",
    bytes: new TextEncoder().encode(
      JSON.stringify({
        schemaVersion: "implementation-report/1",
        status: "completed",
        taskKey,
        reportTaskId: TA012_REPORT_TASK_ID,
      }),
    ),
  });

  const source = {
    kind: "validation" as const,
    validationKind: "passed" as const,
    validationResult,
    treeRevision: acceptedRevision,
  };
  const reviewerEvidenceSet = composeReviewerEvidenceSet({ report, source });

  const implementation: ValidatedCompletedImplementationReport = {
    status: "completed",
    report,
    executionScopeKey: scope,
    taskKey,
    reportTaskId: TA012_REPORT_TASK_ID,
    requestCorrelationId: correlation,
    logicalImplementationAttempt: 0,
    source,
    validatedTreeRevision: acceptedRevision,
    reviewerEvidenceSet,
    policyVersion: "1.0.0",
    schemaVersion: "1.0.0",
  };

  const reviewSnapshotRef = workspaceService.prepareReviewSnapshot({
    workspaceRef,
    treeRevision: acceptedRevision,
    implementationReport: report,
    executionScopeKey: scope,
    taskKey,
    requestCorrelationId: correlation,
    logicalReviewAttempt: 0,
  });

  const reviewBinding = artifactStore.publish({
    executionScopeKey: scope,
    logicalIdentity: "ta012:review:accepted",
    bytes: new TextEncoder().encode(
      JSON.stringify({
        schemaVersion: "review-result/1",
        verdict: "accepted",
        taskKey,
      }),
    ),
  });

  const review: ValidatedAcceptedReview = {
    verdict: "accepted",
    review: reviewBinding,
    executionScopeKey: scope,
    reviewedEvidenceSetDigest: reviewerEvidenceSet.digest,
    reviewedImplementationReport: report,
    reviewedTreeRevision: acceptedRevision,
    reviewedSnapshotId: reviewSnapshotRef.authorization.snapshotId,
    reviewedSnapshotContentDigest:
      reviewSnapshotRef.authorization.objectRef.contentDigest,
    reviewedSnapshotAuthorizationDigest: reviewSnapshotRef.authorizationDigest,
    taskKey,
    requestCorrelationId: correlation,
    logicalReviewAttempt: 0,
    renderAttempt: 0,
    policyVersion: "1.0.0",
    schemaVersion: "1.0.0",
    blockingFindingCount: 0,
  };

  if (!options?.skipCleanup) {
    workspaceService.cleanupWorkspace({
      workspaceRef,
      executionScopeKey: scope,
      requestCorrelationId: correlation,
    });
  }

  const readyForCommit: ReadyForCommitResult = {
    outcome: "ready_for_commit",
    executionScopeKey: scope,
    taskKey,
    requestCorrelationId: correlation,
    attempts: 0,
    implementation,
    review,
    acceptedRevision,
  };

  const config = makeCommitRuntimeConfig({ layout, repositoryRoot: repoRoot });

  return {
    repoRoot,
    storageRoot,
    layout,
    headCommit,
    baseRevision: headCommit,
    acceptedRevision,
    correlation,
    workflowId: sourceWorkflowId,
    sourceWorkflowId,
    sourceFirstExecutionRunId,
    commitWorkflowId,
    scope,
    workspaceRef,
    worktreeAbs,
    workspaceService,
    implementation,
    review,
    readyForCommit,
    config,
  };
}

export function commitAcceptedRevisionInput(
  prepared: Ta012PreparedCommit,
  overrides?: {
    commitTimestampUnixSeconds?: number;
    sourceWorkflowId?: string;
    sourceFirstExecutionRunId?: string;
    readyForCommit?: ReadyForCommitResult;
  },
): CommitAcceptedRevisionInput {
  return {
    sourceWorkflowId: overrides?.sourceWorkflowId ?? prepared.sourceWorkflowId,
    sourceFirstExecutionRunId:
      overrides?.sourceFirstExecutionRunId ?? prepared.sourceFirstExecutionRunId,
    readyForCommit: overrides?.readyForCommit ?? prepared.readyForCommit,
    commitTimestampUnixSeconds: overrides?.commitTimestampUnixSeconds ?? 1_700_000_000,
  };
}

export function commitTaskInput(
  prepared: Ta012PreparedCommit,
  overrides?: Partial<CommitTaskInput>,
): CommitTaskInput {
  return {
    sourceWorkflowId: overrides?.sourceWorkflowId ?? prepared.sourceWorkflowId,
    sourceFirstExecutionRunId:
      overrides?.sourceFirstExecutionRunId ?? prepared.sourceFirstExecutionRunId,
    readyForCommit: overrides?.readyForCommit ?? prepared.readyForCommit,
  };
}

/** Overwrite an existing v2 cleanup tombstone with a v1 tombstone (no baseRevision). */
export function overwriteCleanupTombstoneV1(input: {
  layout: DevCapabilityLayout;
  scope: Ta012PreparedCommit["scope"];
  workspaceRef: WorkspaceRef;
}): void {
  const cleanupRoot = input.layout.roots["workspace-cleanup"];
  const fileStem = hashToSafeFileStem(input.workspaceRef.id);
  const relativeSegments = [
    ...runRootSegments(input.scope),
    "workspace-cleanup",
    `${fileStem}.json`,
  ];
  const existing = resolveContainedPath(cleanupRoot, relativeSegments, {
    mustExist: true,
  });
  fs.chmodSync(existing, 0o600);
  fs.unlinkSync(existing);
  atomicPublishBytes({
    rootAbs: cleanupRoot,
    relativeSegments,
    bytes: new TextEncoder().encode(
      `${JSON.stringify({
        schemaVersion: "workspace-cleanup/1",
        workspaceRef: { id: input.workspaceRef.id },
        executionScopeKey: input.scope,
        cleaned: true,
      })}\n`,
    ),
    mode: 0o440,
  });
}

/** Mutate the v2 cleanup tombstone baseRevision (and optionally repositoryKey). */
export function overwriteCleanupTombstoneBaseRevision(input: {
  layout: DevCapabilityLayout;
  scope: Ta012PreparedCommit["scope"];
  workspaceRef: WorkspaceRef;
  baseRevision: string;
  repositoryKey?: string;
}): void {
  const cleanupRoot = input.layout.roots["workspace-cleanup"];
  const fileStem = hashToSafeFileStem(input.workspaceRef.id);
  const relativeSegments = [
    ...runRootSegments(input.scope),
    "workspace-cleanup",
    `${fileStem}.json`,
  ];
  const abs = resolveContainedPath(cleanupRoot, relativeSegments, {
    mustExist: true,
  });
  const existing = JSON.parse(fs.readFileSync(abs, "utf8")) as Record<
    string,
    unknown
  >;
  existing.baseRevision = input.baseRevision;
  if (input.repositoryKey !== undefined) {
    existing.repositoryKey = input.repositoryKey;
  }
  fs.chmodSync(abs, 0o600);
  fs.writeFileSync(abs, `${JSON.stringify(existing)}\n`, "utf8");
  fs.chmodSync(abs, 0o440);
}

/**
 * Rewrite stored ReviewSnapshot authorization to a payload without the
 * trusted base (schema version 1), which cannot authorize a commit.
 */
export function overwriteAuthorizationAsV1(input: {
  layout: DevCapabilityLayout;
  scope: Ta012PreparedCommit["scope"];
  snapshotId: string;
}): void {
  const abs = authorizePath(input);
  const stored = JSON.parse(fs.readFileSync(abs, "utf8")) as {
    authorization: Record<string, unknown>;
    authorizationDigest: string;
  };
  const auth = stored.authorization;
  const v1 = {
    schemaVersion: "review-snapshot-authorization/1" as const,
    snapshotId: String(auth.snapshotId),
    objectRef: auth.objectRef as never,
    sourceWorkspaceRef: auth.sourceWorkspaceRef as never,
    sourceImplementationReport: auth.sourceImplementationReport as never,
    createdForExecutionScopeKey: auth.createdForExecutionScopeKey as never,
    createdForTaskKey: String(auth.createdForTaskKey),
    createdForRequestCorrelationId: String(auth.createdForRequestCorrelationId),
    createdForLogicalReviewAttempt: Number(auth.createdForLogicalReviewAttempt),
  };
  const ref = {
    authorization: v1,
    authorizationDigest: sha256HexDigest(
      new TextEncoder().encode(JSON.stringify(v1)),
    ),
  };
  tamperFileBytes(abs, `${JSON.stringify(ref)}\n`);
}

/**
 * Mutate one authorization field without updating authorizationDigest
 * (expect artifact_digest_mismatch on open/verify).
 */
export function tamperAuthorizationField(input: {
  layout: DevCapabilityLayout;
  scope: Ta012PreparedCommit["scope"];
  snapshotId: string;
  mutate: (authorization: Record<string, unknown>) => void;
}): void {
  const abs = authorizePath(input);
  const stored = JSON.parse(fs.readFileSync(abs, "utf8")) as {
    authorization: Record<string, unknown>;
    authorizationDigest: string;
  };
  input.mutate(stored.authorization);
  tamperFileBytes(abs, `${JSON.stringify(stored)}\n`);
}

/**
 * Rewrite authorization with a field change AND recompute digest so open/verify
 * succeeds but provenance checks fail closed at CommitService.
 */
export function rewriteAuthorizationWithDigest(input: {
  layout: DevCapabilityLayout;
  scope: Ta012PreparedCommit["scope"];
  snapshotId: string;
  mutate: (authorization: Record<string, unknown>) => void;
}): void {
  const abs = authorizePath(input);
  const stored = JSON.parse(fs.readFileSync(abs, "utf8")) as {
    authorization: Record<string, unknown>;
    authorizationDigest: string;
  };
  input.mutate(stored.authorization);
  const digest = sha256AuthorizationDigest(stored.authorization as never);
  const ref = {
    authorization: stored.authorization,
    authorizationDigest: digest,
  };
  tamperFileBytes(abs, `${JSON.stringify(ref)}\n`);
}

export function readCleanupTombstoneRaw(input: {
  layout: DevCapabilityLayout;
  scope: Ta012PreparedCommit["scope"];
  workspaceRef: WorkspaceRef;
}): unknown {
  const cleanupRoot = input.layout.roots["workspace-cleanup"];
  const fileStem = hashToSafeFileStem(input.workspaceRef.id);
  const abs = resolveContainedPath(
    cleanupRoot,
    [
      ...runRootSegments(input.scope),
      "workspace-cleanup",
      `${fileStem}.json`,
    ],
    { mustExist: true },
  );
  return JSON.parse(fs.readFileSync(abs, "utf8"));
}

export function artifactBytesPath(input: {
  layout: DevCapabilityLayout;
  scope: Ta012PreparedCommit["scope"];
  artifactRef: string;
}): string {
  const artifactsRoot = input.layout.roots["artifacts.workspace"];
  const fileStem = hashToSafeFileStem(input.artifactRef);
  return resolveContainedPath(
    artifactsRoot,
    [...runRootSegments(input.scope), "artifacts", fileStem],
    { mustExist: true },
  );
}

export function authorizePath(input: {
  layout: DevCapabilityLayout;
  scope: Ta012PreparedCommit["scope"];
  snapshotId: string;
}): string {
  const authRoot = input.layout.roots["snapshot-authorizations"];
  const fileStem = hashToSafeFileStem(input.snapshotId);
  return resolveContainedPath(
    authRoot,
    [
      ...runRootSegments(input.scope),
      "snapshot-authorizations",
      `${fileStem}.json`,
    ],
    { mustExist: true },
  );
}

export function tamperFileBytes(absPath: string, contents: string): void {
  fs.chmodSync(absPath, 0o600);
  fs.writeFileSync(absPath, contents, "utf8");
}

export function gitRevParse(repoRoot: string, rev: string): string {
  const result = spawnSync("git", ["rev-parse", rev], {
    cwd: repoRoot,
    encoding: "utf8",
  });
  if (result.status !== 0) {
    throw new Error(`git rev-parse failed: ${result.stderr}`);
  }
  return (result.stdout ?? "").trim();
}

export function gitCatFileCommit(
  repoRoot: string,
  commitOid: string,
): string {
  const result = spawnSync("git", ["cat-file", "-p", commitOid], {
    cwd: repoRoot,
    encoding: "utf8",
  });
  if (result.status !== 0) {
    throw new Error(`git cat-file failed: ${result.stderr}`);
  }
  return result.stdout ?? "";
}

export function advanceHeadToNewCommit(repoRoot: string, message: string): string {
  const file = path.join(repoRoot, `conflict-${randomUUID().slice(0, 8)}.txt`);
  fs.writeFileSync(file, "conflict\n", "utf8");
  runGit(repoRoot, ["add", path.basename(file)]);
  runGit(repoRoot, ["commit", "-m", message]);
  return runGit(repoRoot, ["rev-parse", "HEAD"]).trim();
}

function runGit(cwd: string, args: string[]): string {
  const result = spawnSync("git", args, { cwd, encoding: "utf8" });
  if (result.status !== 0) {
    throw new Error(`git ${args.join(" ")} failed: ${result.stderr}`);
  }
  return result.stdout ?? "";
}
