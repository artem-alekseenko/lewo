import { CancelledFailure } from "@temporalio/activity";
import type {
  RunCorrectionInput,
  RunExecutorInput,
  ImportContinuationDraftInput,
} from "../contracts/executor.js";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import type { ExecutionStageResult } from "../contracts/stages.js";
import {
  digestRunCorrectionInput,
  digestRunExecutorInput,
} from "../canonical/activity-input.js";
import { DecodeError } from "../decode/errors.js";
import { decodeCachedExecutionStageResult } from "../decode/executor-activity.js";
import {
  correctionActivityKey,
  executorActivityKey,
} from "../pure/activity-keys.js";
import { failBoundary } from "../storage/errors.js";
import { FilesystemArtifactStore } from "../storage/filesystem-artifact-store.js";
import { FilesystemLocalIdempotencyStore } from "../storage/local-idempotency-store.js";
import { resolveOwnedWorkspacePath } from "../workspace/owned-workspace-path.js";
import { measureTrustedTreeRevision } from "../workspace/git-workspace.js";
import { ConfigRepositoryRegistry } from "../workspace/repository-registry.js";
import { FilesystemWorkspaceRegistry } from "../workspace/workspace-registry.js";
import { FilesystemExecutorAttemptJournal } from "./attempt-journal.js";
import type { ExecutorRuntimeConfig } from "./config.js";
import {
  buildCorrectionInstruction,
  type CorrectionEvidenceTexts,
} from "./correction-instruction.js";
import { buildExecutorInstruction } from "./instruction.js";
import { resolveExactTaskDefinitionFromAuthority } from "../plan/resolve-from-authority.js";
import { isPlanAuthorityError } from "../plan/errors.js";
import type { ExecutorRenderProtocolDiagnostic } from "../contracts/executor-protocol.js";
import {
  assertReservedOutcomeAbsent,
  assertReservedOutcomeNamespaceClean,
  executorOutcomeLeafName,
  readAgentOutcomeResult,
  readCursorFinalOutcome,
  removeAllReservedOutcomeLeaves,
  removeReservedOutcomeLeaf,
  type AgentOutcomeParsed,
  type AgentOutcomeProtocolInvalid,
} from "./outcome.js";
import { persistExecutorRenderProtocolDiagnostic } from "./render-protocol-diagnostic.js";
import {
  buildExecutorProviderProcessDiagnostic,
  persistExecutorProviderProcessDiagnostic,
} from "./process-failure-diagnostic.js";
import {
  isExecutorProcessTimeoutError,
  settleAgentProcess,
  ExecutorProcessTimeoutError,
  type AgentProcessResult,
} from "./process.js";
import {
  buildChildEnvironment,
  createAgentExecutor,
  type AgentExecutor,
  type ProviderInvocation,
} from "./providers/index.js";
import { wrapProviderInvocationForSandbox } from "../runtime/provider-sandbox.js";
import {
  mapAgentProcessSettlementToProvenanceOutcome,
  runSpawnGuardedByModelInvocationProvenance,
  type ModelInvocationProvenanceMode,
  type ModelInvocationProvenanceStore,
} from "../runtime/model-invocation-provenance.js";
import {
  buildProcessEvidence,
  collectCredentialSecrets,
  publishBlockedResult,
  publishDraftReadyResult,
} from "./result-publish.js";
import { observeWorkspaceChange } from "./worktree-observe.js";
import { measuredInvocationUsage } from "../runtime/model-invocation-resource-usage.js";

export interface ExecutorServiceDeps {
  config: ExecutorRuntimeConfig;
  /** Optional override for tests (fake provider). */
  agentExecutor?: AgentExecutor;
  /** Optional process runner override for tests. */
  runProcess?: typeof settleAgentProcess;
  parentEnv?: NodeJS.ProcessEnv;
  /**
   * Production default is `required`. Pre-TA029 tests must pass
   * `test_harness_exempt` explicitly — never a silent production skip.
   */
  modelInvocationProvenanceMode?: ModelInvocationProvenanceMode;
  provenanceStore?: ModelInvocationProvenanceStore;
}

export interface ExecutorRunHooks {
  cancellationSignal?: AbortSignal | undefined;
  onHeartbeat?: ((details: { phase: string }) => void) | undefined;
}

/**
 * Production executor core. Temporal scope verification is done by the Activity
 * wrapper before calling {@link ExecutorService.runExecutor} /
 * {@link ExecutorService.runCorrection}.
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
  private readonly runProcess: typeof settleAgentProcess;
  private readonly parentEnv: NodeJS.ProcessEnv;
  private readonly provenanceMode: ModelInvocationProvenanceMode;
  private readonly provenanceStore: ModelInvocationProvenanceStore | undefined;

  constructor(deps: ExecutorServiceDeps) {
    this.config = deps.config;
    const caps = deps.config.capabilities;
    this.storageRoot = caps.workspacesRoot;
    this.artifactStore = new FilesystemArtifactStore(caps.artifacts);
    this.idempotencyStore = new FilesystemLocalIdempotencyStore(
      caps.idempotencyRoot,
    );
    this.workspaceRegistry = new FilesystemWorkspaceRegistry({
      registryRoot: caps.workspaceRegistryRoot,
      workspacesRoot: caps.workspacesRoot,
    });
    this.attemptJournal = new FilesystemExecutorAttemptJournal(
      caps.executorAttemptsRoot,
    );
    this.repositoryRegistry = new ConfigRepositoryRegistry(caps.repository);
    this.agentExecutor =
      deps.agentExecutor ?? createAgentExecutor(deps.config.backend);
    this.runProcess = deps.runProcess ?? settleAgentProcess;
    this.parentEnv = deps.parentEnv ?? process.env;
    this.provenanceMode = deps.modelInvocationProvenanceMode ?? "required";
    this.provenanceStore = deps.provenanceStore;
  }

  importContinuationDraft(input: ImportContinuationDraftInput): ExecutionStageResult {
    if (input.sourceExecutionScopeKey === input.executionScopeKey) {
      failBoundary("orchestration_invariant_failed", "continuation requires a distinct source scope");
    }
    const registered = this.workspaceRegistry.resolve({
      workspaceRef: input.workspaceRef,
      executionScopeKey: input.executionScopeKey,
    });
    const worktreeAbs = resolveOwnedWorkspacePath({
      workspacesRoot: this.storageRoot,
      executionScopeKey: input.executionScopeKey,
      repositoryRoot: this.repositoryRegistry.configuredRepositoryRoot,
      expectedHeadCommit: registered.record.baseRevision,
    });
    if (registered.absPath !== worktreeAbs ||
        measureTrustedTreeRevision(worktreeAbs) !== input.sourceTreeRevision) {
      failBoundary("orchestration_invariant_failed", "continuation draft tree mismatch");
    }
    const draftBytes = this.artifactStore.verify({
      executionScopeKey: input.sourceExecutionScopeKey,
      binding: input.executionDraft,
    });
    const changeBytes = this.artifactStore.verify({
      executionScopeKey: input.sourceExecutionScopeKey,
      binding: input.workspaceChange,
    });
    const executionDraft = this.artifactStore.publish({
      executionScopeKey: input.executionScopeKey,
      logicalIdentity: "continuation:execution-draft:0",
      bytes: draftBytes,
    });
    const workspaceChange = this.artifactStore.publish({
      executionScopeKey: input.executionScopeKey,
      logicalIdentity: "continuation:workspace-change:0",
      bytes: changeBytes,
    });
    return { kind: "draft_ready", executionDraft, workspaceChange };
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

    this.attemptJournal.claimPhysicalAttempt({
      executionScopeKey: scope,
      idempotencyKey: key,
      canonicalInputDigest,
    });

    const instruction = buildExecutorInstruction(
      input,
      this.resolveFrozenInstructionOptions(input.taskDefinitionAuthority),
    );
    return this.runPhysicalModelAttempt({
      scope,
      key,
      activityName: "runExecutor",
      canonicalInputDigest,
      workspaceRef: input.workspaceRef,
      logicalImplementationAttempt: input.logicalImplementationAttempt,
      renderAttempt: input.renderAttempt,
      taskKey: input.taskKey,
      instruction,
      hooks,
    });
  }

  async runCorrection(
    input: RunCorrectionInput,
    hooks: ExecutorRunHooks = {},
  ): Promise<ExecutionStageResult> {
    const scope = input.executionScopeKey;
    const key = correctionActivityKey({
      executionScopeKey: scope,
      logicalImplementationAttempt: input.logicalImplementationAttempt,
      renderAttempt: input.renderAttempt,
    });
    const canonicalInputDigest = digestRunCorrectionInput(input);

    const cached = this.idempotencyStore.beginOrReuse<unknown>({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "runCorrection",
      canonicalInputDigest,
    });
    if (cached.kind === "reuse") {
      return this.reverifyCachedOutput(cached.output, scope);
    }

    // Verify every ArtifactBinding in the trigger BEFORE claim/model spawn.
    const evidenceTexts = this.verifyCorrectionTriggerEvidence(input);

    this.attemptJournal.claimPhysicalAttempt({
      executionScopeKey: scope,
      idempotencyKey: key,
      canonicalInputDigest,
    });

    // Exact child-env credential values — same authority as draft publication.
    const credentialSecrets = collectCredentialSecrets(
      buildChildEnvironment(this.parentEnv),
    );
    const frozen = this.resolveFrozenInstructionOptions(
      input.taskDefinitionAuthority,
    );
    const instruction = buildCorrectionInstruction({
      correction: input,
      evidenceTexts,
      credentialSecrets,
      ...(frozen !== undefined
        ? {
            frozenDefinition: {
              canonicalUtf8: frozen.frozenDefinitionCanonicalUtf8,
            },
          }
        : {}),
    });
    return this.runPhysicalModelAttempt({
      scope,
      key,
      activityName: "runCorrection",
      canonicalInputDigest,
      workspaceRef: input.workspaceRef,
      logicalImplementationAttempt: input.logicalImplementationAttempt,
      renderAttempt: input.renderAttempt,
      taskKey: input.taskKey,
      instruction,
      hooks,
    });
  }

  /**
   * Campaign path: re-read exact Git definition and prove digest before
   * forming model instruction. Legacy path returns undefined (no frozen section).
   */
  private resolveFrozenInstructionOptions(
    authority: RunExecutorInput["taskDefinitionAuthority"],
  ):
    | {
        frozenDefinitionCanonicalUtf8: string;
        taskDefinitionAuthority: NonNullable<
          RunExecutorInput["taskDefinitionAuthority"]
        >;
      }
    | undefined {
    if (authority === undefined) {
      return undefined;
    }
    try {
      const resolved = resolveExactTaskDefinitionFromAuthority(authority, {
        resolveRepositoryRoot: (key) => this.repositoryRegistry.resolve(key),
      });
      return {
        frozenDefinitionCanonicalUtf8: resolved.canonicalUtf8,
        taskDefinitionAuthority: authority,
      };
    } catch (error) {
      if (isPlanAuthorityError(error)) {
        failBoundary(
          "orchestration_invariant_failed",
          `frozen task definition proof failed: ${error.code}`,
        );
      }
      throw error;
    }
  }

  private verifyCorrectionTriggerEvidence(
    input: RunCorrectionInput,
  ): CorrectionEvidenceTexts {
    const scope = input.executionScopeKey;
    const trigger = input.trigger;
    if (trigger.kind === "validation_failed") {
      const validationBytes = this.artifactStore.verify({
        executionScopeKey: scope,
        binding: trigger.validationResult,
      });
      const draftBytes = this.artifactStore.verify({
        executionScopeKey: scope,
        binding: trigger.priorDraft,
      });
      return {
        primary: decodeUtf8Bounded(validationBytes),
        secondary: decodeUtf8Bounded(draftBytes),
      };
    }
    const implBytes = this.artifactStore.verify({
      executionScopeKey: scope,
      binding: trigger.implementationReport,
    });
    const reviewBytes = this.artifactStore.verify({
      executionScopeKey: scope,
      binding: trigger.reviewResult,
    });
    return {
      primary: decodeUtf8Bounded(implBytes),
      secondary: decodeUtf8Bounded(reviewBytes),
    };
  }

  private async runPhysicalModelAttempt(input: {
    scope: ExecutionScopeKey;
    key: string;
    activityName: "runExecutor" | "runCorrection";
    canonicalInputDigest: ReturnType<typeof digestRunExecutorInput>;
    workspaceRef: RunExecutorInput["workspaceRef"];
    logicalImplementationAttempt: number;
    renderAttempt: number;
    taskKey: string;
    instruction: string;
    hooks: ExecutorRunHooks;
  }): Promise<ExecutionStageResult> {
    let spawned = false;
    const outcomeLeaf = executorOutcomeLeafName({
      logicalImplementationAttempt: input.logicalImplementationAttempt,
      renderAttempt: input.renderAttempt,
    });
    let worktreeAbsForCleanup: string | undefined;

    try {
      const repositoryRoot = this.repositoryRegistry.resolve(
        this.config.capabilities.repository.repositoryKey,
      );
      const registered = this.workspaceRegistry.resolve({
        workspaceRef: input.workspaceRef,
        executionScopeKey: input.scope,
      });
      const worktreeAbs = resolveOwnedWorkspacePath({
        workspacesRoot: this.storageRoot,
        executionScopeKey: input.scope,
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

      const instruction =
        this.config.backend === "cursor" || this.config.backend === "claude"
          ? appendFinalOutcomeDeliveryInstruction({
              cli: this.config.backend === "cursor" ? "Cursor" : "Claude",
              instruction: input.instruction,
              outcomeLeaf,
              renderAttempt: input.renderAttempt,
            })
          : input.instruction;
      const rawInvocation = this.agentExecutor.buildInvocation({
        workspaceAbsPath: worktreeAbs,
        instruction,
        config: this.config,
        parentEnv: this.parentEnv,
      });
      assertInvocationSafe(rawInvocation);
      const credentialSecrets = collectCredentialSecrets(rawInvocation.env);

      const invocation = wrapProviderInvocationForSandbox(rawInvocation, {
        env: this.parentEnv,
        plan: {
          role: "executor",
          readWriteMounts: [{ hostPath: worktreeAbs }],
          readOnlyMounts: [
            // Repository metadata RO when configured (common objects as alternates).
            ...(this.config.capabilities.repository.repositoryRoot
              ? [
                  {
                    hostPath: this.config.capabilities.repository.repositoryRoot,
                    readOnly: true as const,
                  },
                ]
              : []),
          ],
        },
      });

      const processResult = await runSpawnGuardedByModelInvocationProvenance({
        mode: this.provenanceMode,
        prepareInput: {
          env: this.parentEnv,
          executionScopeKey: input.scope,
          role: "executor",
          idempotencyKey: input.key,
          taskKey: input.taskKey,
          backend: this.config.backend,
          requestedModel: executorRequestedModel(this.config),
          requestedReasoningEffort: this.config.reasoningEffort,
          invocationModel: executorInvocationModel(this.config),
          logicalAttempt: input.logicalImplementationAttempt,
          renderAttempt: input.renderAttempt,
          ...(this.provenanceStore !== undefined
            ? { store: this.provenanceStore }
            : {}),
        },
        spawn: () =>
          this.runProcess({
            invocation,
            timeoutMs: this.config.processTimeoutMs,
            maxStdoutBytes: this.config.maxStdoutBytes,
            maxStderrBytes: this.config.maxStderrBytes,
            ...(input.hooks.cancellationSignal !== undefined
              ? { cancellationSignal: input.hooks.cancellationSignal }
              : {}),
            ...(input.hooks.onHeartbeat !== undefined
              ? { onHeartbeat: input.hooks.onHeartbeat }
              : {}),
          }),
        toPersist: (result) => ({
          outcome: mapAgentProcessSettlementToProvenanceOutcome(result),
          stdoutText: Buffer.from(result.stdout.bytes).toString("utf8"),
          stderrText: Buffer.from(result.stderr.bytes).toString("utf8"),
          structuredMetadata: result.tokenUsage,
        }),
      });
      spawned = processResult.spawned;
      const measuredUsage = processResult.tokenUsage === undefined ? {} : {
        resourceUsage: measuredInvocationUsage(invocation.backend, processResult.tokenUsage),
      };

      if (processResult.terminationReason === "cancelled") {
        throw new CancelledFailure("executor activity cancelled");
      }
      if (processResult.terminationReason === "timeout") {
        throw new ExecutorProcessTimeoutError("executor process timed out");
      }
      if (processResult.terminationReason === "spawn_error") {
        return this.commitProviderProcessFailureAsRenderInvalid({
          ...input,
          processResult,
        });
      }

      const outcomeRead = (():
        | { kind: "ok"; outcome: AgentOutcomeParsed }
        | ({ kind: "protocol_invalid" } & AgentOutcomeProtocolInvalid)
        | { kind: "process_failed" } => {
        try {
          if (!isSuccessfulCliTermination(processResult)) {
            return { kind: "process_failed" };
          }
          const read = readAgentOutcomeResult({
            workspaceAbsPath: worktreeAbs,
            relativeLeafName: outcomeLeaf,
          });
          if (read.kind === "protocol_invalid") {
            if (
              read.protocolFailureClass === "outcome_missing" &&
              (this.config.backend === "cursor" || this.config.backend === "claude")
            ) {
              const finalOutcome = readCursorFinalOutcome(processResult.stdout);
              if (finalOutcome !== null) {
                return { kind: "ok", outcome: finalOutcome };
              }
            }
            const { kind: _kind, ...protocolInvalid } = read;
            return { kind: "protocol_invalid", ...protocolInvalid };
          }
          return { kind: "ok", outcome: read.outcome };
        } finally {
          removeReservedOutcomeLeaf({
            workspaceAbsPath: worktreeAbs,
            relativeLeafName: outcomeLeaf,
          });
        }
      })();

      if (outcomeRead.kind === "process_failed") {
        return this.commitProviderProcessFailureAsRenderInvalid({
          ...input,
          processResult,
        });
      }

      // Foreign reserved control leaves must not survive into publication.
      assertReservedOutcomeNamespaceClean(worktreeAbs);

      if (outcomeRead.kind === "protocol_invalid") {
        const protocolDiagnostic: ExecutorRenderProtocolDiagnostic = {
          schemaVersion: "executor-render-protocol-diagnostic/1",
          logicalImplementationAttempt: input.logicalImplementationAttempt,
          renderAttempt: input.renderAttempt,
          protocolFailureClass: outcomeRead.protocolFailureClass,
          outcomeByteLength: outcomeRead.outcomeByteLength,
          outcomeSha256Hex: outcomeRead.outcomeSha256Hex,
          decoderCategory: outcomeRead.decoderCategory,
        };
        // Durable evidence survives outcome-leaf cleanup (no raw model bytes).
        persistExecutorRenderProtocolDiagnostic({
          storageRoot: this.config.capabilities.executorAttemptsRoot,
          executionScopeKey: input.scope,
          diagnostic: protocolDiagnostic,
        });
        const result: ExecutionStageResult = {
          kind: "render_invalid",
          protocolDiagnostic,
          ...measuredUsage,
        };
        const committed = this.idempotencyStore.commit({
          executionScopeKey: input.scope,
          idempotencyKey: input.key,
          activityName: input.activityName,
          canonicalInputDigest: input.canonicalInputDigest,
          output: result,
        });
        return this.reverifyCachedOutput(committed, input.scope);
      }

      const workspaceChange = observeWorkspaceChange(worktreeAbs);
      const processEvidence = buildProcessEvidence({
        backend: invocation.backend,
        executable: invocation.executable,
        args: invocation.args,
        processResult,
        workspaceAbsPath: worktreeAbs,
      });

      let result: ExecutionStageResult;
      if (outcomeRead.outcome.outcome === "draft_ready") {
        result = publishDraftReadyResult({
          artifactStore: this.artifactStore,
          executionScopeKey: input.scope,
          logicalImplementationAttempt: input.logicalImplementationAttempt,
          renderAttempt: input.renderAttempt,
          agentOutcome: outcomeRead.outcome,
          workspaceChange,
          processEvidence,
          credentialSecrets,
        });
      } else {
        result = publishBlockedResult({
          artifactStore: this.artifactStore,
          executionScopeKey: input.scope,
          logicalImplementationAttempt: input.logicalImplementationAttempt,
          renderAttempt: input.renderAttempt,
          agentOutcome: outcomeRead.outcome,
          workspaceChange,
          processEvidence,
          externalBlockCodes: outcomeRead.outcome.externalBlockCodes,
          credentialSecrets,
        });
      }

      assertNoRevisionFields(result);

      const committed = this.idempotencyStore.commit({
        executionScopeKey: input.scope,
        idempotencyKey: input.key,
        activityName: input.activityName,
        canonicalInputDigest: input.canonicalInputDigest,
        output: { ...result, ...measuredUsage },
      });
      return this.reverifyCachedOutput(committed, input.scope);
    } catch (error) {
      if (worktreeAbsForCleanup !== undefined) {
        removeAllReservedOutcomeLeaves(worktreeAbsForCleanup);
      }
      if (isCancellationOrTimeout(error) || spawned) {
        // Physical spawn (or uncertain termination) — leave claim.
      } else {
        this.attemptJournal.clearClaim({
          executionScopeKey: input.scope,
          idempotencyKey: input.key,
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
      } else if (decoded.kind === "blocked") {
        this.artifactStore.verify({
          executionScopeKey: scope,
          binding: decoded.blockerEvidence,
        });
      }
      // render_invalid has no bindings.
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

  private commitProviderProcessFailureAsRenderInvalid(input: {
    scope: ExecutionScopeKey;
    key: string;
    activityName: "runExecutor" | "runCorrection";
    canonicalInputDigest: ReturnType<typeof digestRunExecutorInput>;
    logicalImplementationAttempt: number;
    renderAttempt: number;
    processResult: AgentProcessResult;
  }): ExecutionStageResult {
    persistExecutorProviderProcessDiagnostic({
      storageRoot: this.config.capabilities.executorAttemptsRoot,
      executionScopeKey: input.scope,
      diagnostic: buildExecutorProviderProcessDiagnostic({
        logicalImplementationAttempt: input.logicalImplementationAttempt,
        renderAttempt: input.renderAttempt,
        processResult: input.processResult,
      }),
    });
    const committed = this.idempotencyStore.commit({
      executionScopeKey: input.scope,
      idempotencyKey: input.key,
      activityName: input.activityName,
      canonicalInputDigest: input.canonicalInputDigest,
      output: {
        kind: "render_invalid",
        // The physical invocation occurred even though no trusted outcome was
        // accepted; keep its usage in the task and invocation statistics.
        resourceUsage: measuredInvocationUsage(this.config.backend, input.processResult.tokenUsage),
      },
    });
    return this.reverifyCachedOutput(committed, input.scope);
  }
}

function isSuccessfulCliTermination(result: AgentProcessResult): boolean {
  return (
    result.terminationReason === "exit" &&
    result.exitCode === 0 &&
    result.signal === null
  );
}

/** Profile model for the configured backend (provenance `requestedModel`). */
export function executorRequestedModel(config: ExecutorRuntimeConfig): string | undefined {
  switch (config.backend) {
    case "cursor":
      return config.cursorModel;
    case "claude":
      return config.claudeModel;
    default:
      return config.codexModel;
  }
}

/** Argv model pin for the configured backend (provenance `invocationModel`). */
export function executorInvocationModel(config: ExecutorRuntimeConfig): string | undefined {
  switch (config.backend) {
    case "cursor":
      return config.cursorInvocationModel;
    case "claude":
      return config.claudeInvocationModel;
    default:
      return config.codexModel;
  }
}

/**
 * Cursor and Claude print a JSON terminal object whose `result` carries the
 * final assistant text: a second outcome channel when the file is absent.
 * The Cursor text is unchanged from its original wording.
 */
function appendFinalOutcomeDeliveryInstruction(input: {
  cli: "Cursor" | "Claude";
  instruction: string;
  outcomeLeaf: string;
  renderAttempt: number;
}): string {
  return [
    input.instruction,
    "",
    `=== ${input.cli.toUpperCase()} FINAL OUTCOME DELIVERY ===`,
    ...(input.renderAttempt === 0
      ? []
      : [
          "This is a format retry for the same logical task attempt.",
          "Inspect and preserve the work already in this worktree. Finish only",
          "work that is still incomplete; do not repeat completed implementation.",
        ]),
    `Before finishing, write the exact executor-agent-outcome/2 JSON object to ${input.outcomeLeaf} at the worktree root.`,
    "Check that this file exists and contains valid JSON after writing it.",
    "Your final assistant response must be only the same JSON object, without",
    `markdown fences or prose. The ${input.cli} CLI final result is a second delivery`,
    "channel if the file write is absent. Both channels use the strict schema above.",
    "Do not include secrets or invented trusted authority fields in either channel.",
  ].join("\n");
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

function decodeUtf8Bounded(bytes: Uint8Array): string {
  return new TextDecoder("utf-8", { fatal: false }).decode(bytes);
}
