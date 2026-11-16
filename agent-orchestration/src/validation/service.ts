import { CancelledFailure } from "@temporalio/activity";
import type {
  AssembleImplementationReportInput,
  ImportContinuationValidationInput,
  RunValidationInput,
} from "../contracts/validation-activity.js";
import type { ImplementationReportCandidateEnvelope } from "../contracts/candidates.js";
import type { ExecutionScopeKey, TreeRevision } from "../contracts/identifiers.js";
import type { ValidationStageResult } from "../contracts/stages.js";
import type { ArtifactBinding } from "../contracts/artifacts.js";
import {
  digestAssembleImplementationReportInput,
  digestRunValidationInput,
} from "../canonical/activity-input.js";
import { DecodeError } from "../decode/errors.js";
import {
  decodeCachedImplementationReportCandidateEnvelope,
  decodeCachedValidationStageResult,
} from "../decode/validation-activity.js";
import {
  assertValidationResultConsistentWithSource,
  assertValidationResultConsistentWithStage,
} from "../decode/validation-result.js";
import { decodeExecutionDraftBytes } from "../decode/executor-draft.js";
import { decodeWorkspaceChangeBytes } from "../decode/workspace-change.js";
import {
  decodeWorkspaceRevisionMeasurementPayloadV1,
} from "../decode/workspace-activity.js";
import {
  assembleActivityKey,
  validationActivityKey,
} from "../pure/activity-keys.js";
import {
  isExecutorProcessTimeoutError,
  runAgentProcess,
  type AgentProcessResult,
} from "../executor/process.js";
import type { ProviderInvocation } from "../executor/providers/types.js";
import { failBoundary } from "../storage/errors.js";
import { FilesystemArtifactStore } from "../storage/filesystem-artifact-store.js";
import { FilesystemLocalIdempotencyStore } from "../storage/local-idempotency-store.js";
import { measureAndArchiveWorktreeTree, measureTrustedTreeRevision } from "../workspace/git-workspace.js";
import { parseGitArchiveTar } from "../reviewer/snapshot-observe.js";
import { resolveOwnedWorkspacePath } from "../workspace/owned-workspace-path.js";
import { ConfigRepositoryRegistry } from "../workspace/repository-registry.js";
import { FilesystemWorkspaceRegistry } from "../workspace/workspace-registry.js";
import { assembleImplementationReportCandidate } from "./assemble-report.js";
import {
  buildValidationChildEnvironment,
  collectValidationCredentialSecrets,
} from "./child-env.js";
import {
  classifyGateProcessResult,
  classifyValidationOutcome,
  type GateExecutionRecord,
  type ValidationClassification,
} from "./classify.js";
import type { ValidationRuntimeConfig } from "./config.js";
import {
  publishGateLogBinding,
  publishValidationStageResult,
  type StreamEvidenceView,
} from "./evidence.js";
import {
  assertGatePathsContainedInWorktree,
  selectRequiredGates,
  type ValidationGate,
} from "./gates.js";
import { listChangedPathsFromOwnedWorktree } from "./live-git.js";
import { verifyTrustedValidationResultEvidence } from "./verify-evidence.js";
import {
  compareImplementationSources,
  externalBlockCodesEqual,
} from "../validate/source-equality.js";
import { artifactBindingsEqual } from "../validate/artifact-binding.js";

/** Compare immutable Git archive contents, not git-status path sets. */
export function onlyAllowedGatePathsChanged(
  before: Uint8Array,
  after: Uint8Array,
  allowedPaths: readonly string[],
): boolean {
  const entries = (archive: Uint8Array) => new Map(
    parseGitArchiveTar(archive)
      .filter((entry) => entry.kind !== "dir")
      .map((entry) => [entry.relPath, entry] as const),
  );
  const oldEntries = entries(before);
  const newEntries = entries(after);
  const allowed = new Set(allowedPaths);
  let changed = false;
  for (const path of new Set([...oldEntries.keys(), ...newEntries.keys()])) {
    const oldEntry = oldEntries.get(path);
    const newEntry = newEntries.get(path);
    if (oldEntry?.kind === newEntry?.kind && oldEntry?.gitMode === newEntry?.gitMode &&
        oldEntry !== undefined && newEntry !== undefined &&
        Buffer.from(oldEntry.content).equals(Buffer.from(newEntry.content))) continue;
    if (!allowed.has(path) || newEntry?.kind !== "file" || newEntry.gitMode !== 0o100644) return false;
    changed = true;
  }
  return changed;
}

export interface ValidationServiceDeps {
  config: ValidationRuntimeConfig;
  /** Optional process runner override for tests. */
  runProcess?: typeof runAgentProcess;
  parentEnv?: NodeJS.ProcessEnv;
  /** Optional gate selector override for tests. */
  selectGates?: typeof selectRequiredGates;
}

export interface ValidationRunHooks {
  cancellationSignal?: AbortSignal | undefined;
  onHeartbeat?: ((details: { phase: string }) => void) | undefined;
}

/**
 * Production validation core. Temporal scope verification is done by the
 * Activity wrapper before calling these methods.
 *
 * No LLM/model invocation. TreeRevision authority is trusted Git measurement only.
 */
export class ValidationService {
  readonly storageRoot: string;
  readonly artifactStore: FilesystemArtifactStore;
  readonly idempotencyStore: FilesystemLocalIdempotencyStore;
  readonly workspaceRegistry: FilesystemWorkspaceRegistry;
  private readonly repositoryRegistry: ConfigRepositoryRegistry;
  private readonly config: ValidationRuntimeConfig;
  private readonly runProcess: typeof runAgentProcess;
  private readonly parentEnv: NodeJS.ProcessEnv;
  private readonly selectGates: typeof selectRequiredGates;

  constructor(deps: ValidationServiceDeps) {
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
    this.repositoryRegistry = new ConfigRepositoryRegistry(caps.repository);
    this.runProcess = deps.runProcess ?? runAgentProcess;
    this.parentEnv = deps.parentEnv ?? process.env;
    this.selectGates = deps.selectGates ?? selectRequiredGates;
  }

  importContinuationValidation(input: ImportContinuationValidationInput): ValidationStageResult {
    const scope = input.executionScopeKey;
    if (input.sourceExecutionScopeKey === scope) {
      failBoundary("orchestration_invariant_failed", "continuation requires a distinct source scope");
    }
    const registered = this.workspaceRegistry.resolve({
      workspaceRef: input.workspaceRef,
      executionScopeKey: scope,
    });
    const worktreeAbs = resolveOwnedWorkspacePath({
      workspacesRoot: this.storageRoot,
      executionScopeKey: scope,
      repositoryRoot: this.repositoryRegistry.configuredRepositoryRoot,
      expectedHeadCommit: registered.record.baseRevision,
    });
    if (registered.absPath !== worktreeAbs ||
        measureTrustedTreeRevision(worktreeAbs) !== input.draftTreeRevision) {
      failBoundary("orchestration_invariant_failed", "continuation validation draft tree mismatch");
    }
    try {
      decodeExecutionDraftBytes(this.artifactStore.verify({ executionScopeKey: scope, binding: input.executionDraft }));
      decodeWorkspaceChangeBytes(this.artifactStore.verify({ executionScopeKey: scope, binding: input.workspaceChange }));
    } catch (error) {
      if (error instanceof DecodeError) failBoundary("orchestration_invariant_failed", "continuation executor evidence invalid");
      throw error;
    }
    const source = verifyTrustedValidationResultEvidence({
      artifactStore: this.artifactStore,
      executionScopeKey: input.sourceExecutionScopeKey,
      validationResult: input.sourceValidationResult,
    });
    if (source.classification !== "passed" ||
        source.treeRevision !== input.validatedTreeRevision ||
        source.externalBlockCodes.length !== 0) {
      failBoundary("orchestration_invariant_failed", "continuation validation result is not a matching pass");
    }
    const live = listChangedPathsFromOwnedWorktree(worktreeAbs);
    const selection = this.selectGates({
      repositoryKey: this.config.capabilities.repository.repositoryKey,
      changedPaths: live.paths,
      taskNamedCommands: input.taskNamedCommands,
      ...(input.verificationAuthority !== undefined
        ? { verificationAuthority: input.verificationAuthority }
        : {}),
    });
    if (selection.unresolvedRequired.length !== 0 || selection.gates.length !== source.gates.length ||
        source.gates.some((gate, index) => {
          const selected = selection.gates[index];
          return selected === undefined || gate.status !== "passed" ||
            gate.id !== selected.id || gate.commandIdentity !== selected.commandIdentity ||
            gate.selectionReason !== selected.selectionReason ||
            JSON.stringify(gate.argv) !== JSON.stringify(selected.argv);
        })) {
      failBoundary("orchestration_invariant_failed", "continuation validation gate authority changed");
    }
    const gates = source.gates.map((gate, index) => {
      if (gate.log === null) failBoundary("orchestration_invariant_failed", "passed gate missing log");
      const logBytes = this.artifactStore.verify({
        executionScopeKey: input.sourceExecutionScopeKey,
        binding: gate.log,
      });
      const log = this.artifactStore.publish({
        executionScopeKey: scope,
        logicalIdentity: `continuation:validation-log:${index}`,
        bytes: logBytes,
      });
      return { ...gate, log };
    });
    const validationResult = this.artifactStore.publish({
      executionScopeKey: scope,
      logicalIdentity: "continuation:validation-result:0",
      bytes: new TextEncoder().encode(JSON.stringify({ ...source, gates })),
    });
    verifyTrustedValidationResultEvidence({
      artifactStore: this.artifactStore,
      executionScopeKey: scope,
      validationResult,
    });
    return {
      kind: "passed",
      validationResult,
      validatedTreeRevision: input.validatedTreeRevision,
    };
  }

  async runValidation(
    input: RunValidationInput,
    hooks: ValidationRunHooks = {},
  ): Promise<ValidationStageResult> {
    const scope = input.executionScopeKey;
    const key = validationActivityKey({
      executionScopeKey: scope,
      logicalImplementationAttempt: input.logicalImplementationAttempt,
    });
    const canonicalInputDigest = digestRunValidationInput(input);

    const cached = this.idempotencyStore.beginOrReuse<unknown>({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "runValidation",
      canonicalInputDigest,
    });
    if (cached.kind === "reuse") {
      return this.reverifyCachedValidationOutput(cached.output, scope, input);
    }

    const repositoryRoot = this.repositoryRegistry.resolve(
      this.config.capabilities.repository.repositoryKey,
    );
    const registered = this.workspaceRegistry.resolve({
      workspaceRef: input.workspaceRef,
      executionScopeKey: scope,
    });
    const worktreeAbs = resolveOwnedWorkspacePath({
      workspacesRoot: this.storageRoot,
      executionScopeKey: scope,
      repositoryRoot,
    });
    if (registered.absPath !== worktreeAbs) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace registry path mismatch versus owned worktree",
      );
    }

    // Re-verify executor bindings before use (digest mismatch → artifact_digest_mismatch).
    const draftBytes = this.artifactStore.verify({
      executionScopeKey: scope,
      binding: input.executionDraft,
    });
    const changeBytes = this.artifactStore.verify({
      executionScopeKey: scope,
      binding: input.workspaceChange,
    });

    // Strict decode — never default malformed/missing fields to empty strings.
    try {
      decodeExecutionDraftBytes(draftBytes, "executionDraft");
      decodeWorkspaceChangeBytes(changeBytes, "workspaceChange");
    } catch (error) {
      if (error instanceof DecodeError) {
        failBoundary(
          "orchestration_invariant_failed",
          `executor binding decode failed: ${error.message}`,
        );
      }
      throw error;
    }

    // Family selection from trusted live Git against the owned worktree.
    // repositoryKey is the configured Validation Worker authority — never
    // inferred from worktree shape and never defaulted to "lewo".
    const live = listChangedPathsFromOwnedWorktree(worktreeAbs);
    const selection = this.selectGates({
      repositoryKey: this.config.capabilities.repository.repositoryKey,
      changedPaths: live.paths,
      taskNamedCommands: input.taskNamedCommands,
      ...(input.verificationAuthority !== undefined
        ? { verificationAuthority: input.verificationAuthority }
        : {}),
    });

    const credentialSecrets = collectValidationCredentialSecrets(
      this.parentEnv,
    );
    const childEnv = buildValidationChildEnvironment(this.parentEnv);

    const records: GateExecutionRecord[] = [];
    const logBindings = new Map<string, ArtifactBinding>();
    const logViews = new Map<string, StreamEvidenceView>();

    // Unsupported required commands fail closed — never silently ignored.
    for (const unresolved of selection.unresolvedRequired) {
      records.push({
        gate: {
          id: `unresolved:${unresolved.commandIdentity}`,
          argv: [],
          commandIdentity: unresolved.commandIdentity,
          required: true,
          selectionReason: unresolved.notes,
        },
        status: "not_run",
        exitCode: null,
        signal: null,
        terminationReason: "not_run",
        failureClass: "unresolved",
        externalBlockCodes: [],
        outputLogicalIdentity: null,
        notes: unresolved.notes,
      });
    }

    // Trusted tree state immediately before gates — mutation after gates fails closed.
    const treeBefore = measureTrustedTreeRevision(worktreeAbs);

    let stopScheduling = selection.unresolvedRequired.length > 0;
    let mutationViolation = false;
    let expectedNextTree = treeBefore;
    for (const gate of selection.gates) {
      if (stopScheduling) {
        records.push({
          gate,
          status: "not_run",
          exitCode: null,
          signal: null,
          terminationReason: "not_run",
          failureClass: null,
          externalBlockCodes: [],
          outputLogicalIdentity: null,
          notes: "Required gate not run after prior failing/blocking/unresolved gate.",
        });
        continue;
      }

      hooks.onHeartbeat?.({ phase: `gate:${gate.id}` });

      assertGatePathsContainedInWorktree({
        gate,
        worktreeAbs,
      });

      const invocation = buildGateInvocation({
        gate,
        cwd: worktreeAbs,
        env: childEnv,
      });

      const gateTreeBefore = measureTrustedTreeRevision(worktreeAbs);
      if (gateTreeBefore !== expectedNextTree) {
        mutationViolation = true;
        stopScheduling = true;
        records.push({
          gate,
          status: "not_run",
          exitCode: null,
          signal: null,
          terminationReason: "not_run",
          failureClass: "technical",
          externalBlockCodes: [],
          outputLogicalIdentity: null,
          notes: "worktree changed between validation gates",
        });
        continue;
      }
      const gateArchiveBefore = gate.allowedMutationPaths !== undefined
        ? measureAndArchiveWorktreeTree({ worktreePath: worktreeAbs, expectedTreeRevision: gateTreeBefore })
        : undefined;

      let processResult: AgentProcessResult;
      try {
        processResult = await this.runProcess({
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
      } catch (error) {
        if (error instanceof CancelledFailure) {
          throw error;
        }
        if (isExecutorProcessTimeoutError(error)) {
          throw error;
        }
        throw error;
      }

      // stderr is evidence only — not passed into classification.
      const classified = classifyGateProcessResult(processResult);

      let outputLogicalIdentity: string | null = null;
      if (classified.status !== "not_run") {
        const log = publishGateLogBinding({
          artifactStore: this.artifactStore,
          executionScopeKey: scope,
          logicalImplementationAttempt: input.logicalImplementationAttempt,
          gateId: gate.id,
          stdout: processResult.stdout,
          stderr: processResult.stderr,
          credentialSecrets,
        });
        logBindings.set(gate.id, log.binding);
        logViews.set(gate.id, log.view);
        outputLogicalIdentity = log.binding.ref;
      }

      records.push({
        gate,
        status: classified.status,
        exitCode: classified.exitCode,
        signal: processResult.signal,
        terminationReason:
          classified.status === "not_run" &&
          processResult.terminationReason === "spawn_error"
            ? "spawn_error"
            : classified.status === "not_run"
              ? "not_run"
              : processResult.terminationReason,
        failureClass: classified.failureClass,
        externalBlockCodes: classified.externalBlockCodes,
        outputLogicalIdentity,
        notes: classified.notes,
      });

      const gateTreeAfter = measureTrustedTreeRevision(worktreeAbs);
      expectedNextTree = gateTreeAfter;
      if (gateTreeBefore !== gateTreeAfter) {
        const gateArchiveAfter = gateArchiveBefore === undefined
          ? undefined
          : measureAndArchiveWorktreeTree({ worktreePath: worktreeAbs, expectedTreeRevision: gateTreeAfter });
        if (gateArchiveBefore === undefined || gateArchiveAfter === undefined ||
            !onlyAllowedGatePathsChanged(gateArchiveBefore, gateArchiveAfter, gate.allowedMutationPaths ?? [])) {
          mutationViolation = true;
          stopScheduling = true;
        }
      }

      if (classified.status !== "passed") {
        stopScheduling = true;
      }
    }

    let classification: ValidationClassification =
      classifyValidationOutcome(records);

    // Trusted TreeRevision AFTER validation commands — never from command output.
    const treeAfter = measureTrustedTreeRevision(worktreeAbs);
    if (mutationViolation || treeAfter !== expectedNextTree) {
      // Process-level semantic invariant (TA013 owns mount/cgroup RO enforcement).
      // Never return passed/blocked_external over a validation-mutated tree, and
      // never silently bless the new revision as validation authority.
      classification = { kind: "failed_technical" };
      records.push({
        gate: {
          id: "validation-worktree-mutation",
          argv: [],
          commandIdentity: "validation-worktree-mutation-check",
          required: true,
          selectionReason:
            "TA009 process-level invariant: validation must not mutate the owned worktree",
        },
        status: "not_run",
        exitCode: null,
        signal: null,
        terminationReason: "not_run",
        failureClass: "technical",
        externalBlockCodes: [],
        outputLogicalIdentity: null,
        notes:
          "validation stage mutated the owned worktree (treeRevision before≠after); refusing passed/blocked_external",
      });
    }

    const treeRevision =
      classification.kind === "passed" ||
      classification.kind === "blocked_external"
        ? treeAfter
        : null;

    const result = publishValidationStageResult({
      artifactStore: this.artifactStore,
      executionScopeKey: scope,
      logicalImplementationAttempt: input.logicalImplementationAttempt,
      classification,
      records,
      logBindings,
      logViews,
      treeRevision,
      credentialSecrets,
    });

    const committed = this.idempotencyStore.commit({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "runValidation",
      canonicalInputDigest,
      output: result,
    });
    return this.reverifyCachedValidationOutput(committed, scope, input);
  }

  async assembleImplementationReport(
    input: AssembleImplementationReportInput,
  ): Promise<ImplementationReportCandidateEnvelope> {
    const scope = input.executionScopeKey;
    const key = assembleActivityKey({
      executionScopeKey: scope,
      logicalImplementationAttempt: input.logicalImplementationAttempt,
    });
    const canonicalInputDigest = digestAssembleImplementationReportInput(input);

    const cached = this.idempotencyStore.beginOrReuse<unknown>({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "assembleImplementationReport",
      canonicalInputDigest,
    });
    if (cached.kind === "reuse") {
      return this.reverifyCachedAssembleOutput(cached.output, input);
    }

    if (input.source.kind === "validation") {
      if (
        input.source.validationKind !== "passed" &&
        input.source.validationKind !== "blocked_external"
      ) {
        failBoundary(
          "orchestration_invariant_failed",
          "assembleImplementationReport rejects non-assemblable validation source",
        );
      }
    }

    let executionDraftBytes: Uint8Array | null = null;
    let workspaceChangeBytes: Uint8Array | null = null;
    let validationResultBytes: Uint8Array | null = null;
    let blockerEvidenceBytes: Uint8Array | null = null;

    if (input.source.kind === "executor_blocked") {
      if (input.executionDraft !== null || input.workspaceChange !== null) {
        failBoundary(
          "orchestration_invariant_failed",
          "executor_blocked assemble must not carry draft bindings",
        );
      }
      if (input.source.workspaceMeasurement.executionScopeKey !== scope) {
        failBoundary(
          "orchestration_invariant_failed",
          "workspaceMeasurement.executionScopeKey mismatch",
        );
      }
      blockerEvidenceBytes = this.artifactStore.verify({
        executionScopeKey: scope,
        binding: input.source.blockerEvidence,
      });
      this.reverifyWorkspaceRevisionMeasurement(input);
    } else {
      if (input.executionDraft === null || input.workspaceChange === null) {
        failBoundary(
          "orchestration_invariant_failed",
          "validation assemble requires draft bindings",
        );
      }
      executionDraftBytes = this.artifactStore.verify({
        executionScopeKey: scope,
        binding: input.executionDraft,
      });
      workspaceChangeBytes = this.artifactStore.verify({
        executionScopeKey: scope,
        binding: input.workspaceChange,
      });
      // Complete nested evidence graph (outer + every executed gate.log).
      const artifact = verifyTrustedValidationResultEvidence({
        artifactStore: this.artifactStore,
        executionScopeKey: scope,
        validationResult: input.source.validationResult,
        label: "assemble.validationResult",
      });
      validationResultBytes = this.artifactStore.verify({
        executionScopeKey: scope,
        binding: input.source.validationResult,
      });
      // Strict decode + source consistency (rejects passed↔blocked substitution).
      try {
        assertValidationResultConsistentWithSource({
          source: input.source,
          artifact,
        });
        decodeExecutionDraftBytes(executionDraftBytes, "executionDraft");
        decodeWorkspaceChangeBytes(workspaceChangeBytes, "workspaceChange");
      } catch (error) {
        if (error instanceof DecodeError) {
          failBoundary(
            "orchestration_invariant_failed",
            `assemble source consistency failed: ${error.message}`,
          );
        }
        throw error;
      }
    }

    const envelope = assembleImplementationReportCandidate({
      artifactStore: this.artifactStore,
      executionScopeKey: scope,
      taskKey: input.taskKey,
      reportTaskId: input.reportTaskId,
      requestCorrelationId: input.requestCorrelationId,
      logicalImplementationAttempt: input.logicalImplementationAttempt,
      source: input.source,
      observedPolicyVersion: input.observedPolicyVersion,
      executionDraftBytes,
      workspaceChangeBytes,
      validationResultBytes,
      blockerEvidenceBytes,
    });

    assertEnvelopeAuthority(envelope, input);

    const committed = this.idempotencyStore.commit({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "assembleImplementationReport",
      canonicalInputDigest,
      output: envelope,
    });
    return this.reverifyCachedAssembleOutput(committed, input);
  }

  /**
   * TA007 semantic verification pattern for executor_blocked workspace measurement.
   * TreeRevision remains trusted Git measurement authority — not the Temporal
   * source object alone.
   */
  private reverifyWorkspaceRevisionMeasurement(
    input: AssembleImplementationReportInput,
  ): void {
    if (input.source.kind !== "executor_blocked") {
      return;
    }
    const measurement = input.source.workspaceMeasurement;
    const bytes = this.artifactStore.verify({
      executionScopeKey: input.executionScopeKey,
      binding: measurement.measurement,
    });
    let payload;
    try {
      const text = new TextDecoder().decode(bytes).trim();
      payload = decodeWorkspaceRevisionMeasurementPayloadV1(JSON.parse(text));
    } catch (error) {
      if (error instanceof DecodeError) {
        failBoundary(
          "orchestration_invariant_failed",
          "corrupt workspace-revision-measurement payload",
        );
      }
      failBoundary(
        "orchestration_invariant_failed",
        "corrupt workspace-revision-measurement payload",
      );
    }
    if (payload.workspaceRef.id !== measurement.workspaceRef.id) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace measurement workspaceRef mismatch",
      );
    }
    if (payload.treeRevision !== measurement.treeRevision) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace measurement treeRevision mismatch",
      );
    }
    if (payload.executionScopeKey !== measurement.executionScopeKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace measurement executionScopeKey mismatch",
      );
    }
    if (payload.taskKey !== measurement.taskKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace measurement taskKey mismatch",
      );
    }
    if (payload.requestCorrelationId !== measurement.requestCorrelationId) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace measurement requestCorrelationId mismatch",
      );
    }
    if (
      payload.logicalImplementationAttempt !==
      measurement.logicalImplementationAttempt
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace measurement logicalImplementationAttempt mismatch",
      );
    }
    // Agree with current AssembleImplementationReportInput.
    if (measurement.executionScopeKey !== input.executionScopeKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace measurement scope ≠ assemble input",
      );
    }
    if (measurement.taskKey !== input.taskKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace measurement taskKey ≠ assemble input",
      );
    }
    if (measurement.requestCorrelationId !== input.requestCorrelationId) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace measurement correlation ≠ assemble input",
      );
    }
    if (
      measurement.logicalImplementationAttempt !==
      input.logicalImplementationAttempt
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace measurement attempt ≠ assemble input",
      );
    }
  }

  private reverifyCachedValidationOutput(
    output: unknown,
    scope: ExecutionScopeKey,
    input: RunValidationInput,
  ): ValidationStageResult {
    try {
      const decoded = decodeCachedValidationStageResult(output);
      // Outer binding + every nested executed gate.log ArtifactBinding.
      const artifact = verifyTrustedValidationResultEvidence({
        artifactStore: this.artifactStore,
        executionScopeKey: scope,
        validationResult: decoded.validationResult,
        label: "cached.validationResult",
      });
      assertValidationResultConsistentWithStage({
        stage: decoded,
        artifact,
      });

      if (decoded.kind === "passed" || decoded.kind === "blocked_external") {
        if (
          decoded.kind === "blocked_external" &&
          !externalBlockCodesEqual(
            [...artifact.externalBlockCodes],
            [...decoded.externalBlockCodes],
          )
        ) {
          failBoundary(
            "orchestration_invariant_failed",
            "cached blocked_external codes mismatch artifact",
          );
        }
        // Remeasure current owned worktree — reject stale reusable revision.
        const repositoryRoot = this.repositoryRegistry.resolve(
          this.config.capabilities.repository.repositoryKey,
        );
        const worktreeAbs = resolveOwnedWorkspacePath({
          workspacesRoot: this.storageRoot,
          executionScopeKey: scope,
          repositoryRoot,
        });
        const current: TreeRevision = measureTrustedTreeRevision(worktreeAbs);
        const cachedRevision =
          decoded.kind === "passed"
            ? decoded.validatedTreeRevision
            : decoded.measuredTreeRevision;
        if (current !== cachedRevision || artifact.treeRevision !== cachedRevision) {
          failBoundary(
            "orchestration_invariant_failed",
            "cached validation TreeRevision is stale versus owned worktree",
          );
        }
      }
      void input;
      return decoded;
    } catch (error) {
      if (error instanceof DecodeError) {
        failBoundary(
          "orchestration_invariant_failed",
          "corrupt persisted validation activity output",
        );
      }
      throw error;
    }
  }

  private reverifyCachedAssembleOutput(
    output: unknown,
    input: AssembleImplementationReportInput,
  ): ImplementationReportCandidateEnvelope {
    try {
      const decoded = decodeCachedImplementationReportCandidateEnvelope(output);

      // Reverify against the current input, not only scope.
      if (decoded.executionScopeKey !== input.executionScopeKey) {
        failBoundary(
          "orchestration_invariant_failed",
          "cached assemble executionScopeKey mismatch",
        );
      }
      if (decoded.sourceTaskKey !== input.taskKey) {
        failBoundary(
          "orchestration_invariant_failed",
          "cached assemble taskKey mismatch",
        );
      }
      if (decoded.sourceRequestCorrelationId !== input.requestCorrelationId) {
        failBoundary(
          "orchestration_invariant_failed",
          "cached assemble correlation mismatch",
        );
      }
      if (
        decoded.logicalImplementationAttempt !==
        input.logicalImplementationAttempt
      ) {
        failBoundary(
          "orchestration_invariant_failed",
          "cached assemble attempt mismatch",
        );
      }
      if (decoded.policyVersion !== input.observedPolicyVersion) {
        failBoundary(
          "orchestration_invariant_failed",
          "cached assemble policyVersion mismatch",
        );
      }
      // Exact trusted source equality (not kind-only).
      const sourceSignals = compareImplementationSources(
        decoded.source,
        input.source,
      );
      if (
        sourceSignals.orchestrationInvariantFailed ||
        sourceSignals.reviewRevisionMismatch ||
        sourceSignals.artifactDigestMismatch
      ) {
        failBoundary(
          "orchestration_invariant_failed",
          "cached assemble source metadata ≠ current input source",
        );
      }
      if (
        (decoded.status === "completed" && input.source.kind === "validation" &&
          input.source.validationKind !== "passed") ||
        (decoded.status === "blocked" &&
          input.source.kind === "validation" &&
          input.source.validationKind === "passed") ||
        (decoded.status === "completed" && input.source.kind === "executor_blocked")
      ) {
        failBoundary(
          "orchestration_invariant_failed",
          "cached assemble status/source mapping mismatch",
        );
      }

      // Report binding + complete associated artifact graph.
      const reportBytes = this.artifactStore.verify({
        executionScopeKey: input.executionScopeKey,
        binding: decoded.report,
      });
      assertCachedReportTaskId(reportBytes, input.reportTaskId);

      if (input.source.kind === "validation") {
        if (decoded.source.kind !== "validation") {
          failBoundary(
            "orchestration_invariant_failed",
            "cached assemble validation source mismatch",
          );
        }
        const artifact = verifyTrustedValidationResultEvidence({
          artifactStore: this.artifactStore,
          executionScopeKey: input.executionScopeKey,
          validationResult: input.source.validationResult,
          label: "cached.assemble.validationResult",
        });
        assertValidationResultConsistentWithSource({
          source: input.source,
          artifact,
        });
        if (input.executionDraft !== null) {
          this.artifactStore.verify({
            executionScopeKey: input.executionScopeKey,
            binding: input.executionDraft,
          });
        }
        if (input.workspaceChange !== null) {
          this.artifactStore.verify({
            executionScopeKey: input.executionScopeKey,
            binding: input.workspaceChange,
          });
        }
      } else {
        if (decoded.source.kind !== "executor_blocked") {
          failBoundary(
            "orchestration_invariant_failed",
            "cached assemble executor_blocked source mismatch",
          );
        }
        if (
          !artifactBindingsEqual(
            decoded.source.blockerEvidence,
            input.source.blockerEvidence,
          )
        ) {
          failBoundary(
            "orchestration_invariant_failed",
            "cached assemble blockerEvidence binding mismatch",
          );
        }
        this.artifactStore.verify({
          executionScopeKey: input.executionScopeKey,
          binding: input.source.blockerEvidence,
        });
        this.reverifyWorkspaceRevisionMeasurement(input);
      }

      return decoded;
    } catch (error) {
      if (error instanceof DecodeError) {
        failBoundary(
          "orchestration_invariant_failed",
          "corrupt persisted assemble activity output",
        );
      }
      throw error;
    }
  }
}

function buildGateInvocation(input: {
  gate: ValidationGate;
  cwd: string;
  env: NodeJS.ProcessEnv;
}): ProviderInvocation {
  const [executable, ...args] = input.gate.argv;
  if (executable === undefined) {
    failBoundary(
      "orchestration_invariant_failed",
      "validation gate argv is empty",
    );
  }
  return {
    backend: "codex", // unused by process runner; ProviderInvocation requires it
    executable,
    args,
    cwd: input.cwd,
    env: input.env,
  };
}

function assertEnvelopeAuthority(
  envelope: ImplementationReportCandidateEnvelope,
  input: AssembleImplementationReportInput,
): void {
  if (envelope.executionScopeKey !== input.executionScopeKey) {
    failBoundary(
      "orchestration_invariant_failed",
      "assembled envelope scope mismatch",
    );
  }
  if (envelope.sourceTaskKey !== input.taskKey) {
    failBoundary(
      "orchestration_invariant_failed",
      "assembled envelope taskKey mismatch",
    );
  }
  if (envelope.sourceRequestCorrelationId !== input.requestCorrelationId) {
    failBoundary(
      "orchestration_invariant_failed",
      "assembled envelope correlation mismatch",
    );
  }
  if (
    envelope.logicalImplementationAttempt !==
    input.logicalImplementationAttempt
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "assembled envelope attempt mismatch",
    );
  }
  if (envelope.status === "completed" && input.source.kind !== "validation") {
    failBoundary(
      "orchestration_invariant_failed",
      "completed envelope requires validation source",
    );
  }
  if (
    envelope.status === "completed" &&
    input.source.kind === "validation" &&
    input.source.validationKind !== "passed"
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "completed envelope requires validation/passed source",
    );
  }
  if (
    envelope.status === "blocked" &&
    input.source.kind === "validation" &&
    input.source.validationKind === "passed"
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "blocked envelope cannot use validation/passed source",
    );
  }
}

function assertCachedReportTaskId(
  reportBytes: Uint8Array,
  expectedReportTaskId: AssembleImplementationReportInput["reportTaskId"],
): void {
  let parsed: unknown;
  try {
    parsed = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(reportBytes));
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "cached assemble report is not valid JSON",
    );
  }
  if (
    typeof parsed !== "object" ||
    parsed === null ||
    Array.isArray(parsed) ||
    (parsed as { task_id?: unknown }).task_id !== expectedReportTaskId
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "cached assemble report.task_id ≠ input.reportTaskId",
    );
  }
}
