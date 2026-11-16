import fs from "node:fs";
import path from "node:path";
import type { ExecutionScopeKey, WorkspaceRef } from "../contracts/identifiers.js";
import type { PrepareReviewSnapshotInput, ReviewSnapshotRef } from "../contracts/review.js";
import type { WorkspaceRevisionMeasurement } from "../contracts/sources.js";
import type {
  LoadTaskContextInput,
  TaskContextProvider,
  TrustedTaskContext,
} from "../contracts/task-context.js";
import type {
  CaptureTaskContinuationInput,
  CleanupCancellationSnapshotAuthorizationsInput,
  CleanupWorkspaceInput,
  MeasureWorkspaceRevisionInput,
  PrepareWorkspaceInput,
  RestoreTaskContinuationInput,
  WorkspaceRevisionMeasurementPayloadV1,
} from "../contracts/workspace.js";
import type { SnapshotObjectRef } from "../contracts/review.js";
import { extractTarSafely, observeTreeRevisionFromGitArchiveTar } from "../reviewer/snapshot-observe.js";
import { assertReservedOutcomeNamespaceClean, removeAllReservedOutcomeLeaves } from "../executor/outcome.js";
import {
  digestCleanupCancellationSnapshotAuthorizationsInput,
  digestCleanupWorkspaceInput,
  digestLoadTaskContextInput,
  digestMeasureWorkspaceRevisionInput,
  digestPrepareReviewSnapshotInput,
  digestPrepareWorkspaceInput,
} from "../canonical/activity-input.js";
import { sha256AuthorizationDigest } from "../canonical/review-snapshot-authorization.js";
import { DecodeError } from "../decode/errors.js";
import { decodeTrustedTaskContext } from "../decode/task-context-activity.js";
import {
  decodeCachedCancellationSnapshotCleanupOutput,
  decodeCachedCleanupOutput,
  decodeCachedReviewSnapshotRef,
  decodeCachedWorkspaceRef,
  decodeCachedWorkspaceRevisionMeasurement,
  decodeWorkspaceRevisionMeasurementPayloadV1,
} from "../decode/workspace-activity.js";
import {
  cleanupActivityKey,
  cleanupCancellationSnapshotAuthActivityKey,
  loadTaskContextActivityKey,
  measureRevisionActivityKey,
  prepareSnapshotActivityKey,
  workspaceActivityKey,
} from "../pure/activity-keys.js";
import { failBoundary } from "../storage/errors.js";
import { FilesystemArtifactStore } from "../storage/filesystem-artifact-store.js";
import { runRootSegments } from "../storage/layout.js";
import { FilesystemLocalIdempotencyStore } from "../storage/local-idempotency-store.js";
import { deriveSnapshotId, deriveWorkspaceRefId } from "../storage/opaque-id.js";
import { ensureDirContained } from "../storage/safe-path.js";
import { FilesystemSnapshotAuthorizationStore } from "../storage/snapshot-authorization-store.js";
import { FilesystemSnapshotObjectStore } from "../storage/snapshot-object-store.js";
import type { WorkspaceFilesystemCapabilities } from "../runtime/role-capabilities.js";
import {
  createDetachedWorktree,
  measureAndArchiveWorktreeTree,
  measureTrustedTreeRevision,
  removeWorktree,
  verifyCommitExists,
  worktreeHeadCommit,
} from "./git-workspace.js";
import {
  DETERMINISTIC_WORKTREE_SEGMENTS,
  lexicalDeterministicWorkspacePath,
  lookupOwnedWorkspacePath,
  resolveOwnedWorkspacePath,
} from "./owned-workspace-path.js";
import type { ConfigRepositoryRegistry } from "./repository-registry.js";
import { UnavailableTaskContextProvider } from "./task-context-provider.js";
import { FilesystemWorkspaceRegistry } from "./workspace-registry.js";
import { synchronizeTrustedTaskCompletionTracking } from "./completion-tracking.js";

export interface WorkspaceServiceDeps {
  capabilities: WorkspaceFilesystemCapabilities;
  repositoryRegistry: ConfigRepositoryRegistry;
  /** Trusted task-context authority. Defaults to fail-closed unavailable. */
  taskContextProvider?: TaskContextProvider;
}

function decodeCachedOrInvariant<T>(fn: () => T): T {
  try {
    return fn();
  } catch (error) {
    if (error instanceof DecodeError) {
      failBoundary(
        "orchestration_invariant_failed",
        "corrupt persisted activity output",
      );
    }
    throw error;
  }
}

/**
 * Production workspace/storage core. Temporal context verification is done by
 * the Activity wrapper before calling these methods.
 */
export class WorkspaceService {
  readonly capabilities: WorkspaceFilesystemCapabilities;
  /**
   * Workspaces capability root (mutable worktrees). Prefer
   * {@link capabilities} for other roots.
   */
  readonly storageRoot: string;
  readonly artifactStore: FilesystemArtifactStore;
  readonly idempotencyStore: FilesystemLocalIdempotencyStore;
  readonly snapshotObjectStore: FilesystemSnapshotObjectStore;
  readonly authorizationStore: FilesystemSnapshotAuthorizationStore;
  readonly workspaceRegistry: FilesystemWorkspaceRegistry;
  readonly taskContextProvider: TaskContextProvider;

  private readonly deps: WorkspaceServiceDeps;

  constructor(deps: WorkspaceServiceDeps) {
    this.deps = deps;
    this.capabilities = deps.capabilities;
    this.storageRoot = deps.capabilities.workspacesRoot;
    this.artifactStore = new FilesystemArtifactStore(deps.capabilities.artifacts);
    this.idempotencyStore = new FilesystemLocalIdempotencyStore(
      deps.capabilities.idempotencyRoot,
    );
    this.snapshotObjectStore = new FilesystemSnapshotObjectStore(
      deps.capabilities.snapshotObjectsRoot,
    );
    this.authorizationStore = new FilesystemSnapshotAuthorizationStore(
      deps.capabilities.snapshotAuthorizationsRoot,
    );
    this.workspaceRegistry = new FilesystemWorkspaceRegistry({
      registryRoot: deps.capabilities.workspaceRegistryRoot,
      cleanupRoot: deps.capabilities.workspaceCleanupRoot,
      workspacesRoot: deps.capabilities.workspacesRoot,
    });
    this.taskContextProvider =
      deps.taskContextProvider ?? new UnavailableTaskContextProvider();
  }

  loadTaskContext(input: LoadTaskContextInput): TrustedTaskContext {
    const scope = input.executionScopeKey;
    const key = loadTaskContextActivityKey(scope);
    const canonicalInputDigest = digestLoadTaskContextInput(input);
    const cached = this.idempotencyStore.beginOrReuse<unknown>({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "loadTaskContext",
      canonicalInputDigest,
    });
    if (cached.kind === "reuse") {
      return this.reverifyCachedLoadTaskContext(cached.output, input);
    }

    const resolved = this.taskContextProvider.resolve({
      repositoryKey: input.repositoryKey,
      taskKey: input.taskKey,
      agentPolicyVersion: input.agentPolicyVersion,
      ...(input.taskDefinitionAuthority !== undefined
        ? { taskDefinitionAuthority: input.taskDefinitionAuthority }
        : {}),
      ...(input.verificationAuthority !== undefined
        ? { verificationAuthority: input.verificationAuthority }
        : {}),
    });
    // Same trust boundary as cache reuse — normalize before identity/commit.
    let normalized: TrustedTaskContext;
    try {
      normalized = decodeTrustedTaskContext(resolved);
    } catch (error) {
      if (error instanceof DecodeError) {
        failBoundary(
          "orchestration_invariant_failed",
          "task context provider returned malformed TrustedTaskContext",
        );
      }
      throw error;
    }
    if (
      normalized.repositoryKey !== input.repositoryKey ||
      normalized.taskKey !== input.taskKey ||
      normalized.agentPolicyVersion !== input.agentPolicyVersion
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "task context provider returned mismatched identity",
      );
    }

    return this.idempotencyStore.commit({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "loadTaskContext",
      canonicalInputDigest,
      output: normalized,
    });
  }

  prepareWorkspace(input: PrepareWorkspaceInput): WorkspaceRef {
    const scope = input.executionScopeKey;
    const key = workspaceActivityKey(scope);
    const canonicalInputDigest = digestPrepareWorkspaceInput(input);
    const cached = this.idempotencyStore.beginOrReuse<unknown>({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "prepareWorkspace",
      canonicalInputDigest,
    });
    if (cached.kind === "reuse") {
      return this.reverifyCachedPrepareWorkspace(cached.output, input);
    }

    const repositoryRoot = this.deps.repositoryRegistry.resolve(
      input.repositoryKey,
    );
    const baseRevision = verifyCommitExists(
      repositoryRoot,
      input.baseRevision,
    );

    const workspaceRef: WorkspaceRef = {
      __brand: "WorkspaceRef",
      id: deriveWorkspaceRefId({
        executionScopeKey: scope,
        workspaceSlot: "workspace:0",
      }),
    };

    const relativeWorktreeSegments = DETERMINISTIC_WORKTREE_SEGMENTS;
    ensureDirContained(this.deps.capabilities.workspacesRoot, [
      ...runRootSegments(scope),
      "workspaces",
    ]);
    const worktreeAbs = lexicalDeterministicWorkspacePath({
      workspacesRoot: this.deps.capabilities.workspacesRoot,
      executionScopeKey: scope,
    });

    const registered = this.workspaceRegistry.lookup({
      workspaceRef,
      executionScopeKey: scope,
    });
    if (registered.kind === "found") {
      if (registered.value.record.baseRevision !== baseRevision) {
        failBoundary(
          "orchestration_invariant_failed",
          "existing workspace baseRevision mismatch",
        );
      }
      // Scope isolation + Git ownership for reuse (rejects cross-scope symlinks).
      const ownedPath = resolveOwnedWorkspacePath({
        workspacesRoot: this.deps.capabilities.workspacesRoot,
        executionScopeKey: scope,
        repositoryRoot,
        expectedHeadCommit: baseRevision,
      });
      if (registered.value.absPath !== ownedPath) {
        failBoundary(
          "orchestration_invariant_failed",
          "existing workspace path mismatch",
        );
      }
      synchronizeTrustedTaskCompletionTracking({
        repositoryKey: input.repositoryKey,
        worktreeAbs: ownedPath,
        taskKey: input.taskKey,
        repositoryRoot,
        ...(input.taskDefinitionAuthority === undefined ? {} : { taskDefinitionAuthority: input.taskDefinitionAuthority }),
      });
      this.idempotencyStore.commit({
        executionScopeKey: scope,
        idempotencyKey: key,
        activityName: "prepareWorkspace",
        canonicalInputDigest,
        output: { id: workspaceRef.id },
      });
      return workspaceRef;
    }

    // Registry truly missing — recover orphaned deterministic worktree if present.
    // Cross-scope symlink at wt0 fails closed here (must not persist registry/idempotency).
    const orphanLookup = lookupOwnedWorkspacePath({
      workspacesRoot: this.deps.capabilities.workspacesRoot,
      executionScopeKey: scope,
    });
    if (orphanLookup.kind === "found") {
      const ownedPath = resolveOwnedWorkspacePath({
        workspacesRoot: this.deps.capabilities.workspacesRoot,
        executionScopeKey: scope,
        repositoryRoot,
        expectedHeadCommit: baseRevision,
      });
      synchronizeTrustedTaskCompletionTracking({
        repositoryKey: input.repositoryKey,
        worktreeAbs: ownedPath,
        taskKey: input.taskKey,
        repositoryRoot,
        ...(input.taskDefinitionAuthority === undefined ? {} : { taskDefinitionAuthority: input.taskDefinitionAuthority }),
      });
      this.workspaceRegistry.persist({
        workspaceRef,
        executionScopeKey: scope,
        relativeWorktreeSegments,
        baseRevision,
      });
      this.idempotencyStore.commit({
        executionScopeKey: scope,
        idempotencyKey: key,
        activityName: "prepareWorkspace",
        canonicalInputDigest,
        output: { id: workspaceRef.id },
      });
      return workspaceRef;
    }

    createDetachedWorktree({
      repositoryRoot,
      worktreePath: worktreeAbs,
      baseRevision,
    });
    synchronizeTrustedTaskCompletionTracking({
      repositoryKey: input.repositoryKey,
      worktreeAbs,
      taskKey: input.taskKey,
      repositoryRoot,
      ...(input.taskDefinitionAuthority === undefined ? {} : { taskDefinitionAuthority: input.taskDefinitionAuthority }),
    });

    this.workspaceRegistry.persist({
      workspaceRef,
      executionScopeKey: scope,
      relativeWorktreeSegments,
      baseRevision,
    });

    this.idempotencyStore.commit({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "prepareWorkspace",
      canonicalInputDigest,
      output: { id: workspaceRef.id },
    });
    return workspaceRef;
  }

  captureTaskContinuation(input: CaptureTaskContinuationInput): SnapshotObjectRef {
    const repositoryRoot = this.deps.repositoryRegistry.resolve(
      this.deps.capabilities.repository.repositoryKey,
    );
    const registered = this.workspaceRegistry.resolve({
      workspaceRef: input.workspaceRef,
      executionScopeKey: input.executionScopeKey,
    });
    const worktreeAbs = resolveOwnedWorkspacePath({
      workspacesRoot: this.storageRoot,
      executionScopeKey: input.executionScopeKey,
      repositoryRoot,
      expectedHeadCommit: registered.record.baseRevision,
    });
    if (registered.absPath !== worktreeAbs) {
      failBoundary("orchestration_invariant_failed", "continuation workspace path mismatch");
    }
    // A provider interruption may leave its private outcome leaf behind.
    // It is control-plane scratch, not implementation progress.
    removeAllReservedOutcomeLeaves(worktreeAbs);
    assertReservedOutcomeNamespaceClean(worktreeAbs);
    const treeRevision = measureTrustedTreeRevision(worktreeAbs);
    const bytes = measureAndArchiveWorktreeTree({
      worktreePath: worktreeAbs,
      expectedTreeRevision: treeRevision,
    });
    return this.snapshotObjectStore.publish({ treeRevision, bytes });
  }

  restoreTaskContinuation(input: RestoreTaskContinuationInput): { restoredTreeRevision: string } {
    const repositoryRoot = this.deps.repositoryRegistry.resolve(
      this.deps.capabilities.repository.repositoryKey,
    );
    const registered = this.workspaceRegistry.resolve({
      workspaceRef: input.workspaceRef,
      executionScopeKey: input.executionScopeKey,
    });
    if (registered.record.baseRevision !== input.sourceBaseRevision) {
      failBoundary("orchestration_invariant_failed", "continuation baseRevision mismatch");
    }
    const worktreeAbs = resolveOwnedWorkspacePath({
      workspacesRoot: this.storageRoot,
      executionScopeKey: input.executionScopeKey,
      repositoryRoot,
      expectedHeadCommit: input.sourceBaseRevision,
    });
    if (registered.absPath !== worktreeAbs) {
      failBoundary("orchestration_invariant_failed", "continuation workspace path mismatch");
    }
    const bytes = this.snapshotObjectStore.verify(input.snapshot);
    if (observeTreeRevisionFromGitArchiveTar(bytes) !== input.snapshot.treeRevision) {
      failBoundary("artifact_digest_mismatch", "continuation archive tree mismatch");
    }
    // Only the exact owned, detached worktree is replaced. Keep its .git file.
    // An interrupted restore is safe to retry by clearing the same contents.
    for (const entry of fs.readdirSync(worktreeAbs)) {
      if (entry === ".git") continue;
      fs.rmSync(path.join(worktreeAbs, entry), { recursive: true, force: true });
    }
    extractTarSafely(bytes, worktreeAbs);
    const restoredTreeRevision = measureTrustedTreeRevision(worktreeAbs);
    if (restoredTreeRevision !== input.snapshot.treeRevision) {
      failBoundary("artifact_digest_mismatch", "restored continuation tree mismatch");
    }
    return { restoredTreeRevision };
  }

  measureWorkspaceRevision(
    input: MeasureWorkspaceRevisionInput,
  ): WorkspaceRevisionMeasurement {
    const scope = input.executionScopeKey;
    const key = measureRevisionActivityKey(
      scope,
      input.logicalImplementationAttempt,
    );
    const canonicalInputDigest = digestMeasureWorkspaceRevisionInput(input);
    const cached = this.idempotencyStore.beginOrReuse<unknown>({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "measureWorkspaceRevision",
      canonicalInputDigest,
    });
    if (cached.kind === "reuse") {
      return this.reverifyCachedMeasureWorkspaceRevision(cached.output, input);
    }

    const resolved = this.workspaceRegistry.resolve({
      workspaceRef: input.workspaceRef,
      executionScopeKey: scope,
    });
    // Re-prove scope isolation before measuring (registry resolve already uses owned path).
    const ownedPath = resolveOwnedWorkspacePath({
      workspacesRoot: this.deps.capabilities.workspacesRoot,
      executionScopeKey: scope,
      repositoryRoot: this.deps.repositoryRegistry.configuredRepositoryRoot,
    });
    if (resolved.absPath !== ownedPath) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace path mismatch under current ExecutionScopeKey",
      );
    }

    // Re-assert the trusted current-task projection after the executor (or a
    // restored continuation) has finished. The model must not be able to drop
    // one half of checkbox/baseline tracking from the reviewed commit tree.
    synchronizeTrustedTaskCompletionTracking({
      repositoryKey: this.deps.repositoryRegistry.configuredRepositoryKey,
      worktreeAbs: ownedPath,
      taskKey: input.taskKey,
      repositoryRoot: this.deps.repositoryRegistry.configuredRepositoryRoot,
      ...(input.taskDefinitionAuthority === undefined ? {} : { taskDefinitionAuthority: input.taskDefinitionAuthority }),
    });

    const treeRevision = measureTrustedTreeRevision(ownedPath);

    const payload: WorkspaceRevisionMeasurementPayloadV1 = {
      schemaVersion: "workspace-revision-measurement/1",
      workspaceRef: { __brand: "WorkspaceRef", id: input.workspaceRef.id },
      treeRevision,
      executionScopeKey: scope,
      taskKey: input.taskKey,
      requestCorrelationId: input.requestCorrelationId,
      logicalImplementationAttempt: input.logicalImplementationAttempt,
    };
    const logicalIdentity = `measure-revision:${input.logicalImplementationAttempt}`;
    const measurement = this.artifactStore.publish({
      executionScopeKey: scope,
      logicalIdentity,
      bytes: new TextEncoder().encode(
        `${JSON.stringify({
          schemaVersion: payload.schemaVersion,
          workspaceRef: { id: input.workspaceRef.id },
          treeRevision: payload.treeRevision,
          executionScopeKey: payload.executionScopeKey,
          taskKey: payload.taskKey,
          requestCorrelationId: payload.requestCorrelationId,
          logicalImplementationAttempt: payload.logicalImplementationAttempt,
        })}\n`,
      ),
    });

    const output: WorkspaceRevisionMeasurement = {
      measurement,
      workspaceRef: { __brand: "WorkspaceRef", id: input.workspaceRef.id },
      treeRevision,
      executionScopeKey: scope,
      taskKey: input.taskKey,
      requestCorrelationId: input.requestCorrelationId,
      logicalImplementationAttempt: input.logicalImplementationAttempt,
    };

    this.artifactStore.verify({
      executionScopeKey: scope,
      binding: measurement,
    });

    this.idempotencyStore.commit({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "measureWorkspaceRevision",
      canonicalInputDigest,
      output: {
        measurement: output.measurement,
        workspaceRef: { id: output.workspaceRef.id },
        treeRevision: output.treeRevision,
        executionScopeKey: output.executionScopeKey,
        taskKey: output.taskKey,
        requestCorrelationId: output.requestCorrelationId,
        logicalImplementationAttempt: output.logicalImplementationAttempt,
      },
    });
    return output;
  }

  prepareReviewSnapshot(input: PrepareReviewSnapshotInput): ReviewSnapshotRef {
    const scope = input.executionScopeKey;
    const key = prepareSnapshotActivityKey({
      executionScopeKey: scope,
      logicalReviewAttempt: input.logicalReviewAttempt,
      implementationReportDigest: input.implementationReport.digest,
      treeRevision: input.treeRevision,
    });
    const canonicalInputDigest = digestPrepareReviewSnapshotInput(input);
    const cached = this.idempotencyStore.beginOrReuse<unknown>({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "prepareReviewSnapshot",
      canonicalInputDigest,
    });
    if (cached.kind === "reuse") {
      return this.reverifyCachedPrepareReviewSnapshot(cached.output, input, key);
    }

    const resolved = this.workspaceRegistry.resolve({
      workspaceRef: input.workspaceRef,
      executionScopeKey: scope,
    });
    const ownedPath = resolveOwnedWorkspacePath({
      workspacesRoot: this.deps.capabilities.workspacesRoot,
      executionScopeKey: scope,
      repositoryRoot: this.deps.repositoryRegistry.configuredRepositoryRoot,
    });
    if (resolved.absPath !== ownedPath) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace path mismatch under current ExecutionScopeKey",
      );
    }

    // Re-measure under a private object DB and archive while the temporary
    // tree object is still available. Does not require the earlier measurement
    // to have persisted objects into the common repository object DB. Workspace
    // mutation since the trusted TreeRevision fails closed.
    const snapshotBytes = measureAndArchiveWorktreeTree({
      worktreePath: ownedPath,
      expectedTreeRevision: input.treeRevision,
    });

    const objectRef = this.snapshotObjectStore.publish({
      treeRevision: input.treeRevision,
      bytes: snapshotBytes,
    });

    // Trusted base provenance from WorkspaceRegistryRecord only — never from
    // executor / reviewer / LLM / CLI / CommitTaskWorkflow caller.
    const registryLookup = this.workspaceRegistry.lookupRecord({
      workspaceRef: input.workspaceRef,
      executionScopeKey: scope,
    });
    if (registryLookup.kind === "missing") {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace registry record missing for review snapshot authorization",
      );
    }
    const trustedRepositoryKey =
      this.deps.repositoryRegistry.configuredRepositoryKey;
    const trustedBaseRevision = registryLookup.value.baseRevision;

    const snapshotId = deriveSnapshotId(key);
    const authorization = {
      schemaVersion: "review-snapshot-authorization/2" as const,
      snapshotId,
      objectRef,
      sourceWorkspaceRef: {
        __brand: "WorkspaceRef" as const,
        id: input.workspaceRef.id,
      },
      sourceRepositoryKey: trustedRepositoryKey,
      sourceBaseRevision: trustedBaseRevision,
      sourceImplementationReport: input.implementationReport,
      createdForExecutionScopeKey: scope,
      createdForTaskKey: input.taskKey,
      createdForRequestCorrelationId: input.requestCorrelationId,
      createdForLogicalReviewAttempt: input.logicalReviewAttempt,
    };
    const authorizationDigest = sha256AuthorizationDigest(authorization);
    const reviewSnapshotRef: ReviewSnapshotRef = {
      authorization,
      authorizationDigest,
    };

    this.authorizationStore.persist({
      executionScopeKey: scope,
      reviewSnapshotRef,
    });

    return this.idempotencyStore.commit({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "prepareReviewSnapshot",
      canonicalInputDigest,
      output: reviewSnapshotRef,
    });
  }

  cleanupWorkspace(input: CleanupWorkspaceInput): { cleaned: true } {
    const scope = input.executionScopeKey;
    const key = cleanupActivityKey(scope);
    const canonicalInputDigest = digestCleanupWorkspaceInput(input);
    const cached = this.idempotencyStore.beginOrReuse<unknown>({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "cleanupWorkspace",
      canonicalInputDigest,
    });
    if (cached.kind === "reuse") {
      return this.reverifyCachedCleanupWorkspace(cached.output, input);
    }

    const recordLookup = this.workspaceRegistry.lookupRecord({
      workspaceRef: input.workspaceRef,
      executionScopeKey: scope,
    });

    if (recordLookup.kind === "found") {
      const record = recordLookup.value;
      assertDeterministicRegistryPath(record.relativeWorktreeSegments);
      const worktreeLookup = lookupOwnedWorkspacePath({
        workspacesRoot: this.deps.capabilities.workspacesRoot,
        executionScopeKey: scope,
      });
      if (worktreeLookup.kind === "found") {
        const configuredRepositoryRoot =
          this.deps.repositoryRegistry.configuredRepositoryRoot;
        // configured repository → exact owned path in runs/<S>/ → ownership → remove
        const ownedPath = resolveOwnedWorkspacePath({
          workspacesRoot: this.deps.capabilities.workspacesRoot,
          executionScopeKey: scope,
          repositoryRoot: configuredRepositoryRoot,
        });
        removeWorktree({
          repositoryRoot: configuredRepositoryRoot,
          worktreePath: ownedPath,
        });
      }
      // else: crash window — worktree already removed; finish registry cleanup.
      this.workspaceRegistry.clearAndTombstone({
        workspaceRef: input.workspaceRef,
        executionScopeKey: scope,
        repositoryKey: this.deps.repositoryRegistry.configuredRepositoryKey,
      });
      // Mutable workspace only. Snapshot authorizations are retained for
      // ReadyForCommit / TA012; cancellation uses a separate Activity.
      return this.idempotencyStore.commit({
        executionScopeKey: scope,
        idempotencyKey: key,
        activityName: "cleanupWorkspace",
        canonicalInputDigest,
        output: { cleaned: true },
      });
    }

    // Registry truly missing — only succeed when a cleanup tombstone proves
    // this exact WorkspaceRef was previously cleaned in this scope.
    const tombstone = this.workspaceRegistry.lookupCleanupTombstone({
      workspaceRef: input.workspaceRef,
      executionScopeKey: scope,
    });
    if (tombstone.kind === "found") {
      return this.idempotencyStore.commit({
        executionScopeKey: scope,
        idempotencyKey: key,
        activityName: "cleanupWorkspace",
        canonicalInputDigest,
        output: { cleaned: true },
      });
    }

    failBoundary(
      "orchestration_invariant_failed",
      "foreign or unknown WorkspaceRef rejected for cleanup",
    );
  }

  /**
   * Revoke cancellation-owned run-local ReviewSnapshot authorization records.
   * Idempotent. Never deletes globally reusable SnapshotObjects.
   */
  cleanupCancellationSnapshotAuthorizations(
    input: CleanupCancellationSnapshotAuthorizationsInput,
  ): { cleaned: true } {
    const scope = input.executionScopeKey;
    const key = cleanupCancellationSnapshotAuthActivityKey(scope);
    const canonicalInputDigest =
      digestCleanupCancellationSnapshotAuthorizationsInput(input);
    const cached = this.idempotencyStore.beginOrReuse<unknown>({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "cleanupCancellationSnapshotAuthorizations",
      canonicalInputDigest,
    });
    if (cached.kind === "reuse") {
      decodeCachedOrInvariant(() =>
        decodeCachedCancellationSnapshotCleanupOutput(cached.output),
      );
      return { cleaned: true };
    }

    this.authorizationStore.deleteAllForScope(scope);

    return this.idempotencyStore.commit({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "cleanupCancellationSnapshotAuthorizations",
      canonicalInputDigest,
      output: { cleaned: true },
    });
  }

  private reverifyCachedLoadTaskContext(
    rawOutput: unknown,
    input: LoadTaskContextInput,
  ): TrustedTaskContext {
    const cached = decodeCachedOrInvariant(() =>
      decodeTrustedTaskContext(rawOutput),
    );
    if (
      cached.repositoryKey !== input.repositoryKey ||
      cached.taskKey !== input.taskKey ||
      cached.agentPolicyVersion !== input.agentPolicyVersion
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached task context identity mismatch",
      );
    }
    return cached;
  }

  openReviewSnapshotAuthorization(input: {
    executionScopeKey: ExecutionScopeKey;
    reviewSnapshotRef: ReviewSnapshotRef;
  }): ReviewSnapshotRef {
    if (
      input.reviewSnapshotRef.authorization.createdForExecutionScopeKey !==
      input.executionScopeKey
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "cross-scope ReviewSnapshotRef rejected",
      );
    }
    return this.authorizationStore.openAndVerify({
      executionScopeKey: input.executionScopeKey,
      snapshotId: input.reviewSnapshotRef.authorization.snapshotId,
      expectedDigest: input.reviewSnapshotRef.authorizationDigest,
    });
  }

  /**
   * Cached prepareWorkspace output is not authority — re-derive expected ref and
   * prove registry + ownership of the deterministic worktree.
   */
  private reverifyCachedPrepareWorkspace(
    rawOutput: unknown,
    input: PrepareWorkspaceInput,
  ): WorkspaceRef {
    const cached = decodeCachedOrInvariant(() =>
      decodeCachedWorkspaceRef(rawOutput),
    );
    const expectedId = deriveWorkspaceRefId({
      executionScopeKey: input.executionScopeKey,
      workspaceSlot: "workspace:0",
    });
    if (cached.id !== expectedId) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached WorkspaceRef identity mismatch",
      );
    }

    const repositoryRoot = this.deps.repositoryRegistry.resolve(
      input.repositoryKey,
    );
    const baseRevision = verifyCommitExists(
      repositoryRoot,
      input.baseRevision,
    );
    const registered = this.workspaceRegistry.lookup({
      workspaceRef: cached,
      executionScopeKey: input.executionScopeKey,
    });
    if (registered.kind === "missing") {
      failBoundary(
        "orchestration_invariant_failed",
        "cached WorkspaceRef missing durable registry authority",
      );
    }
    if (registered.value.record.executionScopeKey !== input.executionScopeKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached WorkspaceRef scope mismatch",
      );
    }
    if (registered.value.record.baseRevision !== baseRevision) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached WorkspaceRef baseRevision mismatch",
      );
    }
    assertDeterministicRegistryPath(
      registered.value.record.relativeWorktreeSegments,
    );
    const ownedPath = resolveOwnedWorkspacePath({
      workspacesRoot: this.deps.capabilities.workspacesRoot,
      executionScopeKey: input.executionScopeKey,
      repositoryRoot,
      expectedHeadCommit: baseRevision,
    });
    if (registered.value.absPath !== ownedPath) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached WorkspaceRef worktree path mismatch",
      );
    }
    return cached;
  }

  /**
   * Cached measurement is not authority — semantic equality + artifact verify +
   * runtime payload decode against the cached measurement.
   */
  private reverifyCachedMeasureWorkspaceRevision(
    rawOutput: unknown,
    input: MeasureWorkspaceRevisionInput,
  ): WorkspaceRevisionMeasurement {
    const cached = decodeCachedOrInvariant(() =>
      decodeCachedWorkspaceRevisionMeasurement(rawOutput),
    );
    if (cached.workspaceRef.id !== input.workspaceRef.id) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached measurement workspaceRef mismatch",
      );
    }
    if (cached.executionScopeKey !== input.executionScopeKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached measurement executionScopeKey mismatch",
      );
    }
    if (cached.taskKey !== input.taskKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached measurement taskKey mismatch",
      );
    }
    if (cached.requestCorrelationId !== input.requestCorrelationId) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached measurement requestCorrelationId mismatch",
      );
    }
    if (
      cached.logicalImplementationAttempt !== input.logicalImplementationAttempt
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached measurement logicalImplementationAttempt mismatch",
      );
    }

    const bytes = this.artifactStore.verify({
      executionScopeKey: input.executionScopeKey,
      binding: cached.measurement,
    });
    let payload: WorkspaceRevisionMeasurementPayloadV1;
    try {
      const text = new TextDecoder().decode(bytes).trim();
      payload = decodeWorkspaceRevisionMeasurementPayloadV1(JSON.parse(text));
    } catch (error) {
      if (error instanceof DecodeError) {
        failBoundary(
          "orchestration_invariant_failed",
          "corrupt measurement artifact payload",
        );
      }
      failBoundary(
        "orchestration_invariant_failed",
        "corrupt measurement artifact payload",
      );
    }
    if (
      payload.workspaceRef.id !== cached.workspaceRef.id ||
      payload.treeRevision !== cached.treeRevision ||
      payload.executionScopeKey !== cached.executionScopeKey ||
      payload.taskKey !== cached.taskKey ||
      payload.requestCorrelationId !== cached.requestCorrelationId ||
      payload.logicalImplementationAttempt !==
        cached.logicalImplementationAttempt
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "measurement artifact payload does not match cached measurement",
      );
    }
    return cached;
  }

  /**
   * Cached ReviewSnapshotRef is not authority — bind to input, rehash digest,
   * open authoritative authorization store, verify SnapshotObject bytes.
   */
  private reverifyCachedPrepareReviewSnapshot(
    rawOutput: unknown,
    input: PrepareReviewSnapshotInput,
    idempotencyKey: string,
  ): ReviewSnapshotRef {
    const cached = decodeCachedOrInvariant(() =>
      decodeCachedReviewSnapshotRef(rawOutput),
    );
    const auth = cached.authorization;
    if (auth.createdForExecutionScopeKey !== input.executionScopeKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached snapshot executionScopeKey mismatch",
      );
    }
    if (auth.sourceWorkspaceRef.id !== input.workspaceRef.id) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached snapshot sourceWorkspaceRef mismatch",
      );
    }
    if (
      auth.sourceImplementationReport.ref !== input.implementationReport.ref ||
      auth.sourceImplementationReport.digest !==
        input.implementationReport.digest
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached snapshot sourceImplementationReport mismatch",
      );
    }
    if (auth.createdForTaskKey !== input.taskKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached snapshot taskKey mismatch",
      );
    }
    if (auth.createdForRequestCorrelationId !== input.requestCorrelationId) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached snapshot requestCorrelationId mismatch",
      );
    }
    if (auth.createdForLogicalReviewAttempt !== input.logicalReviewAttempt) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached snapshot logicalReviewAttempt mismatch",
      );
    }
    if (auth.objectRef.treeRevision !== input.treeRevision) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached snapshot treeRevision mismatch",
      );
    }
    if (auth.schemaVersion === "review-snapshot-authorization/1") {
      failBoundary(
        "orchestration_invariant_failed",
        "cached review snapshot authorization must be version 2",
      );
    }
    if (
      auth.sourceRepositoryKey !==
      this.deps.repositoryRegistry.configuredRepositoryKey
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached snapshot sourceRepositoryKey mismatch",
      );
    }
    const registryLookup = this.workspaceRegistry.lookupRecord({
      workspaceRef: input.workspaceRef,
      executionScopeKey: input.executionScopeKey,
    });
    if (registryLookup.kind === "missing") {
      failBoundary(
        "orchestration_invariant_failed",
        "cached snapshot lacks workspace registry baseRevision authority",
      );
    }
    if (auth.sourceBaseRevision !== registryLookup.value.baseRevision) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached snapshot sourceBaseRevision mismatch",
      );
    }
    const expectedSnapshotId = deriveSnapshotId(idempotencyKey);
    if (auth.snapshotId !== expectedSnapshotId) {
      failBoundary(
        "orchestration_invariant_failed",
        "cached snapshotId mismatch",
      );
    }

    const recomputed = sha256AuthorizationDigest(auth);
    if (recomputed !== cached.authorizationDigest) {
      failBoundary(
        "artifact_digest_mismatch",
        "cached authorizationDigest mismatch",
      );
    }

    const opened = this.authorizationStore.openAndVerify({
      executionScopeKey: input.executionScopeKey,
      snapshotId: auth.snapshotId,
      expectedDigest: cached.authorizationDigest,
    });

    this.snapshotObjectStore.verify(opened.authorization.objectRef);
    return opened;
  }

  /**
   * Cached `{cleaned:true}` is not authority — require durable cleanup tombstone
   * and reject registry + live worktree coexistence with successful cleanup.
   */
  private reverifyCachedCleanupWorkspace(
    rawOutput: unknown,
    input: CleanupWorkspaceInput,
  ): { cleaned: true } {
    decodeCachedOrInvariant(() => decodeCachedCleanupOutput(rawOutput));

    const tombstone = this.workspaceRegistry.lookupCleanupTombstone({
      workspaceRef: input.workspaceRef,
      executionScopeKey: input.executionScopeKey,
    });
    if (tombstone.kind === "missing") {
      failBoundary(
        "orchestration_invariant_failed",
        "cached cleanup lacks durable tombstone authority",
      );
    }

    const recordLookup = this.workspaceRegistry.lookupRecord({
      workspaceRef: input.workspaceRef,
      executionScopeKey: input.executionScopeKey,
    });
    if (recordLookup.kind === "found") {
      const worktreeLookup = lookupOwnedWorkspacePath({
        workspacesRoot: this.deps.capabilities.workspacesRoot,
        executionScopeKey: input.executionScopeKey,
      });
      if (worktreeLookup.kind === "found") {
        failBoundary(
          "orchestration_invariant_failed",
          "cached cleanup contradicts live registry worktree",
        );
      }
    }
    return { cleaned: true };
  }
}

function assertDeterministicRegistryPath(
  segments: readonly string[],
): void {
  if (
    segments.length !== DETERMINISTIC_WORKTREE_SEGMENTS.length ||
    segments.some((s, i) => s !== DETERMINISTIC_WORKTREE_SEGMENTS[i])
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "workspace registry worktree slot mismatch",
    );
  }
}

/** Observational helper for tests. */
export function observeWorktreeHead(worktreeAbs: string): string {
  return worktreeHeadCommit(worktreeAbs);
}
