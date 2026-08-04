import { CancelledFailure } from "@temporalio/activity";
import type { RunExecutorInput } from "../contracts/executor.js";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import type { ExecutionStageResult } from "../contracts/stages.js";
import { digestRunExecutorInput } from "../canonical/activity-input.js";
import { DecodeError } from "../decode/errors.js";
import { decodeCachedExecutionStageResult } from "../decode/executor-activity.js";
import { executorActivityKey } from "../pure/activity-keys.js";
import { failBoundary } from "../storage/errors.js";
import { FilesystemArtifactStore } from "../storage/filesystem-artifact-store.js";
import { FilesystemLocalIdempotencyStore } from "../storage/local-idempotency-store.js";
import { resolveOwnedWorkspacePath } from "../workspace/owned-workspace-path.js";
import { ConfigRepositoryRegistry } from "../workspace/repository-registry.js";
import { FilesystemWorkspaceRegistry } from "../workspace/workspace-registry.js";
import { FilesystemExecutorAttemptJournal } from "./attempt-journal.js";
import type { ExecutorRuntimeConfig } from "./config.js";
import { buildExecutorInstruction } from "./instruction.js";
import {
  assertReservedOutcomeAbsent,
  assertReservedOutcomeNamespaceClean,
  executorOutcomeLeafName,
  readAgentOutcome,
  removeAllReservedOutcomeLeaves,
  removeReservedOutcomeLeaf,
  type AgentOutcomeParsed,
} from "./outcome.js";
import {
  isExecutorProcessTimeoutError,
  runAgentProcess,
  type AgentProcessResult,
} from "./process.js";
import {
  createAgentExecutor,
  type AgentExecutor,
  type ProviderInvocation,
} from "./providers/index.js";
import {
  buildProcessEvidence,
  collectCredentialSecrets,
  publishBlockedResult,
  publishDraftReadyResult,
} from "./result-publish.js";
import { observeWorkspaceChange } from "./worktree-observe.js";

export interface ExecutorServiceDeps {
  config: ExecutorRuntimeConfig;
  /** Optional override for tests (fake provider). */
  agentExecutor?: AgentExecutor;
  /** Optional process runner override for tests. */
  runProcess?: typeof runAgentProcess;
  parentEnv?: NodeJS.ProcessEnv;
}

export interface ExecutorRunHooks {
  cancellationSignal?: AbortSignal | undefined;
  onHeartbeat?: ((details: { phase: string }) => void) | undefined;
}

/**
 * Production executor core. Temporal scope verification is done by the Activity
 * wrapper before calling {@link ExecutorService.runExecutor}.
 */
export class ExecutorService {
  readonly storageRoot: string;
  readonly artifactStore: FilesystemArtifactStore;
  readonly idempotencyStore: FilesystemLocalIdempotencyStore;
  readonly workspaceRegistry: FilesystemWorkspaceRegistry;
  readonly attemptJournal: FilesystemExecutorAttemptJournal;
  private readonly repositoryRegistry: ConfigRepositoryRegistry;
  private readonly config: ExecutorRuntimeConfig;
  private readonly agentExecutor: AgentExecutor;
  private readonly runProcess: typeof runAgentProcess;
  private readonly parentEnv: NodeJS.ProcessEnv;

  constructor(deps: ExecutorServiceDeps) {
    this.config = deps.config;
    this.storageRoot = deps.config.storageRoot;
    this.artifactStore = new FilesystemArtifactStore(deps.config.storageRoot);
    this.idempotencyStore = new FilesystemLocalIdempotencyStore(
      deps.config.storageRoot,
    );
    this.workspaceRegistry = new FilesystemWorkspaceRegistry(
      deps.config.storageRoot,
    );
    this.attemptJournal = new FilesystemExecutorAttemptJournal(
      deps.config.storageRoot,
    );
    this.repositoryRegistry = new ConfigRepositoryRegistry({
      storageRoot: deps.config.storageRoot,
      repositoryKey: deps.config.repositoryKey,
      repositoryRoot: deps.config.repositoryRoot,
    });
    this.agentExecutor =
      deps.agentExecutor ?? createAgentExecutor(deps.config.backend);
    this.runProcess = deps.runProcess ?? runAgentProcess;
    this.parentEnv = deps.parentEnv ?? process.env;
  }

  async runExecutor(
    input: RunExecutorInput,
    hooks: ExecutorRunHooks = {},
  ): Promise<ExecutionStageResult> {
    const scope = input.executionScopeKey;
    const key = executorActivityKey({
      executionScopeKey: scope,
      logicalImplementationAttempt: input.logicalImplementationAttempt,
      renderAttempt: input.renderAttempt,
    });
    const canonicalInputDigest = digestRunExecutorInput(input);

    const cached = this.idempotencyStore.beginOrReuse<unknown>({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "runExecutor",
      canonicalInputDigest,
    });
    if (cached.kind === "reuse") {
      return this.reverifyCachedOutput(cached.output, scope);
    }

    // Atomic exclusive claim — no lookup→write race window across Workers.
    this.attemptJournal.claimPhysicalAttempt({
      executionScopeKey: scope,
      idempotencyKey: key,
      canonicalInputDigest,
    });

    let spawned = false;
    const outcomeLeaf = executorOutcomeLeafName({
      logicalImplementationAttempt: input.logicalImplementationAttempt,
      renderAttempt: input.renderAttempt,
    });
    let worktreeAbsForCleanup: string | undefined;

    try {
      const repositoryRoot = this.repositoryRegistry.resolve(
        this.config.repositoryKey,
      );
      // Prove WorkspaceRef belongs to claimed scope via trusted registry.
      const registered = this.workspaceRegistry.resolve({
        workspaceRef: input.workspaceRef,
        executionScopeKey: scope,
      });
      // Prove owned worktree path + configured repository ownership.
      const worktreeAbs = resolveOwnedWorkspacePath({
        storageRoot: this.storageRoot,
        executionScopeKey: scope,
        repositoryRoot,
      });
      worktreeAbsForCleanup = worktreeAbs;
      if (registered.absPath !== worktreeAbs) {
        failBoundary(
          "orchestration_invariant_failed",
          "workspace registry path mismatch versus owned worktree",
        );
      }

      assertReservedOutcomeAbsent({
        workspaceAbsPath: worktreeAbs,
        relativeLeafName: outcomeLeaf,
      });

      const instruction = buildExecutorInstruction(input);
      const invocation = this.agentExecutor.buildInvocation({
        workspaceAbsPath: worktreeAbs,
        instruction,
        config: this.config,
        parentEnv: this.parentEnv,
      });
      assertInvocationSafe(invocation);
      const credentialSecrets = collectCredentialSecrets(invocation.env);

      const processResult = await this.runProcess({
        invocation,
        timeoutMs: this.config.processTimeoutMs,
        maxStdoutBytes: this.config.maxStdoutBytes,
        maxStderrBytes: this.config.maxStderrBytes,
        ...(hooks.cancellationSignal !== undefined
          ? { cancellationSignal: hooks.cancellationSignal }
          : {}),
        ...(hooks.onHeartbeat !== undefined
          ? { onHeartbeat: hooks.onHeartbeat }
          : {}),
      });
      spawned = processResult.spawned;

      if (processResult.terminationReason === "spawn_error") {
        failBoundary(
          "orchestration_invariant_failed",
          "executor provider process failed to spawn",
        );
      }

      const outcome = ((): AgentOutcomeParsed => {
        try {
          assertSuccessfulCliTermination(processResult);
          return readAgentOutcome({
            workspaceAbsPath: worktreeAbs,
            relativeLeafName: outcomeLeaf,
          });
        } finally {
          // Always clear the current-attempt leaf before namespace inspection.
          removeReservedOutcomeLeaf({
            workspaceAbsPath: worktreeAbs,
            relativeLeafName: outcomeLeaf,
          });
        }
      })();

      // Foreign reserved control leaves must not survive into publication.
      assertReservedOutcomeNamespaceClean(worktreeAbs);

      // Observation only after the reserved namespace is proven clean.
      const workspaceChange = observeWorkspaceChange(worktreeAbs);
      const processEvidence = buildProcessEvidence({
        backend: invocation.backend,
        executable: invocation.executable,
        args: invocation.args,
        processResult,
        workspaceAbsPath: worktreeAbs,
      });

      let result: ExecutionStageResult;
      if (outcome.outcome === "draft_ready") {
        result = publishDraftReadyResult({
          artifactStore: this.artifactStore,
          executionScopeKey: scope,
          logicalImplementationAttempt: input.logicalImplementationAttempt,
          renderAttempt: input.renderAttempt,
          agentOutcome: outcome,
          workspaceChange,
          processEvidence,
          credentialSecrets,
        });
      } else {
        result = publishBlockedResult({
          artifactStore: this.artifactStore,
          executionScopeKey: scope,
          logicalImplementationAttempt: input.logicalImplementationAttempt,
          renderAttempt: input.renderAttempt,
          agentOutcome: outcome,
          workspaceChange,
          processEvidence,
          externalBlockCodes: outcome.externalBlockCodes,
          credentialSecrets,
        });
      }

      assertNoRevisionFields(result);

      const committed = this.idempotencyStore.commit({
        executionScopeKey: scope,
        idempotencyKey: key,
        activityName: "runExecutor",
        canonicalInputDigest,
        output: result,
      });
      // Immutable claim remains as durable anti-duplicate evidence.
      return this.reverifyCachedOutput(committed, scope);
    } catch (error) {
      if (worktreeAbsForCleanup !== undefined) {
        // Clear the entire reserved control namespace on failure paths.
        removeAllReservedOutcomeLeaves(worktreeAbsForCleanup);
      }
      if (isCancellationOrTimeout(error) || spawned) {
        // Physical spawn (or uncertain termination) — leave claim.
      } else {
        // Clean pre-spawn / spawn_error: allow Temporal infra retry of same key.
        this.attemptJournal.clearClaim({
          executionScopeKey: scope,
          idempotencyKey: key,
        });
      }
      throw error;
    }
  }

  private reverifyCachedOutput(
    output: unknown,
    scope: ExecutionScopeKey,
  ): ExecutionStageResult {
    try {
      const decoded = decodeCachedExecutionStageResult(output);
      assertNoRevisionFields(decoded);
      if (decoded.kind === "draft_ready") {
        this.artifactStore.verify({
          executionScopeKey: scope,
          binding: decoded.executionDraft,
        });
        this.artifactStore.verify({
          executionScopeKey: scope,
          binding: decoded.workspaceChange,
        });
      } else {
        this.artifactStore.verify({
          executionScopeKey: scope,
          binding: decoded.blockerEvidence,
        });
      }
      return decoded;
    } catch (error) {
      if (error instanceof DecodeError) {
        failBoundary(
          "orchestration_invariant_failed",
          "corrupt persisted executor activity output",
        );
      }
      throw error;
    }
  }
}

function assertSuccessfulCliTermination(result: AgentProcessResult): void {
  if (
    result.terminationReason === "exit" &&
    result.exitCode === 0 &&
    result.signal === null
  ) {
    return;
  }
  failBoundary(
    "orchestration_invariant_failed",
    "executor provider process did not exit successfully; refusing outcome",
  );
}

function assertInvocationSafe(invocation: ProviderInvocation): void {
  if (invocation.args.some((a) => a.includes("\0"))) {
    failBoundary(
      "orchestration_invariant_failed",
      "provider invocation args are invalid",
    );
  }
}

function assertNoRevisionFields(result: ExecutionStageResult): void {
  const record = result as unknown as Record<string, unknown>;
  for (const banned of [
    "treeRevision",
    "validatedTreeRevision",
    "measuredTreeRevision",
  ]) {
    if (banned in record) {
      failBoundary(
        "orchestration_invariant_failed",
        "executor result must not carry TreeRevision",
      );
    }
  }
}

function isCancellationOrTimeout(error: unknown): boolean {
  return (
    error instanceof CancelledFailure || isExecutorProcessTimeoutError(error)
  );
}
