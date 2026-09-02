/**
 * Local development runtime readiness preflight (TA020 / TA026).
 *
 * Adopt-mode preflight binds the SAME trusted plan + baseline as
 * development:adopt, then selects the next eligible task under that
 * eligibility projection. Does NOT fall back to completed=[].
 *
 * TA026: also fail-closed proves the live development:runtime matches the
 * current control-plane implementation identity (no stale Workers).
 *
 * Does NOT invoke model inference. Does NOT start/signal any Workflow.
 */

import { Connection } from "@temporalio/client";
import {
  buildClientConnectionConnectOptions,
  loadTemporalConnectionConfig,
  type TemporalConnectionConfig,
} from "../runtime/temporal-connection.js";
import { loadWorkspaceRuntimeConfig } from "../workspace/config.js";
import { ConfigRepositoryRegistry } from "../workspace/repository-registry.js";
import { GitBoundTaskContextProvider } from "../workspace/git-bound-task-context-provider.js";
import {
  loadReviewerRuntimeConfig,
  type ReviewerRuntimeConfig,
} from "../reviewer/config.js";
import { assertReviewerProviderCapabilities } from "../reviewer/provider-capability.js";
import { loadExecutorRuntimeConfig } from "../executor/config.js";
import { loadValidationRuntimeConfig } from "../validation/config.js";
import { loadCommitRuntimeConfig } from "../commit/config.js";
import { loadReportValidatorRuntimeConfig } from "../report-validator/config.js";
import { buildTrustedTaskExecutionAuthority } from "../plan/execution-authority.js";
import { resolveTrustedTaskDefinition } from "../plan/resolve.js";
import { selectEligibleTask } from "../plan/eligibility.js";
import {
  projectBaselineForEligibility,
} from "../pure/development-completion-baseline.js";
import {
  DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES,
  OPTIONAL_PUBLICATION_ACTIVITY_WORKER_ROLES,
  TASK_QUEUES,
  taskQueueForActivityRole,
} from "../runtime/task-queues.js";
import { isOrchestrationBoundaryError } from "../storage/errors.js";
import { SUPPORTED_AGENT_POLICY_VERSION } from "../contracts/enums.js";
import {
  listSparseTaskNamedCommandKeys,
  resolveTrustedTaskNamedCommands,
  TASK_NAMED_COMMANDS_AUTHORITY_SOURCE,
} from "../workspace/task-named-commands-authority.js";
import { resolveRequiredCommandIdentity } from "../validation/gates.js";
import { bindAdoptedCampaignAuthority } from "./bind-adopted-campaign.js";
import type { DevelopmentPreflightAdoptCliRequest } from "./development-run-cli.js";
import {
  proveLiveDevelopmentRuntimeFreshness,
  type DevelopmentRuntimeFreshnessProof,
} from "../runtime/development-runtime-freshness.js";
import {
  DevelopmentRuntimeFreshnessError,
} from "../contracts/development-runtime-freshness.js";
import type { DevelopmentRuntimeIdentityDigest } from "../runtime/development-runtime-identity.js";
import { resolveModelRuntimeAuthority, modelRuntimePublicView } from "../runtime/model-runtime-authority.js";
import {
  profileResourceAccountingCapability,
  assertTokenBudgetSupportedForProfile,
} from "../runtime/resource-accounting-capability.js";
import { resourceBudgetPolicyFromOptionalCaps } from "./start-development-run.js";
import type { ModelRuntimeProfile } from "../contracts/model-runtime-profile.js";
import { MODEL_RUNTIME_PROFILE_SCHEMA_VERSION } from "../contracts/model-runtime-profile.js";

export interface DevelopmentPreflightDeps {
  readonly proveRuntimeFreshness?: typeof proveLiveDevelopmentRuntimeFreshness;
  /**
   * Test/harness seam: replace live Temporal connect + namespace describe.
   * Production omits this and uses {@link Connection.connect}.
   */
  readonly assertTemporalReachable?: (
    temporal: TemporalConnectionConfig,
  ) => Promise<void>;
  /**
   * Test/harness seam: replace live reviewer Codex capability probe.
   * Production omits this and uses {@link assertReviewerProviderCapabilities}.
   */
  readonly assertReviewerCapabilities?: (
    config: ReviewerRuntimeConfig,
  ) => void;
  /**
   * Test/harness seam: replace live model-runtime-profile + CLI catalog probe.
   * Production omits this and uses {@link resolveModelRuntimeAuthority}.
   * Must not invoke model inference.
   */
  readonly resolveModelRuntime?: (
    env: NodeJS.ProcessEnv,
  ) => DevelopmentPreflightResult["modelRuntime"];
}

export interface DevelopmentPreflightResult {
  readonly ok: true;
  readonly mode: "adopt";
  readonly temporal: {
    readonly address: string;
    readonly namespace: string;
    readonly mode: string;
    readonly reachable: true;
    /**
     * Orchestration has no separate filesystem Worker config beyond Temporal
     * connection (Workflow-only Worker).
     */
    readonly orchestrationConfig: "temporal-connection-only";
  };
  readonly requiredCampaignRoles: readonly string[];
  readonly optionalRoles: readonly string[];
  readonly taskQueues: readonly string[];
  readonly roleConfig: {
    readonly orchestration: "validated";
    readonly workspace: "validated";
    readonly executor: "validated";
    readonly validation: "validated";
    readonly "report-validator": "validated";
    readonly reviewer: "validated";
    readonly commit: "validated";
    readonly publisher: "not_required";
  };
  readonly plan: {
    readonly planTaskCount: number;
    readonly planDigest: string;
    readonly planSourceRevision: string;
    readonly sourcePlanLocator: string;
  };
  readonly baseline: {
    readonly baselineCompletedCount: number;
    readonly baselineDigest: string;
    readonly baselineSourceLocator: string;
  };
  readonly nextEligibleTask: {
    readonly taskKey: string;
    readonly reportTaskId: string;
    readonly definitionDigest: string;
  };
  readonly taskContext: {
    readonly repositoryKey: string;
    readonly taskKey: string;
    readonly reportTaskId: string;
    readonly taskNamedCommands: readonly string[];
    readonly taskNamedCommandsAuthority: string;
  };
  readonly reviewer: {
    readonly backend: string;
    readonly capabilityProbe: "passed";
  };
  readonly git: {
    readonly repositoryRoot: string;
    readonly targetRefReadable: true;
  };
  /** TA026: positive proof that live Workers match current identity. */
  readonly workerLiveness: "live_current";
  readonly runtimeIdentity: DevelopmentRuntimeIdentityDigest;
  readonly runtimeInstanceId: string;
  readonly runtimeFreshness: DevelopmentRuntimeFreshnessProof;
  readonly modelRuntime: {
    readonly profileSchemaVersion: string;
    readonly profileDigest: string;
    readonly executor: {
      readonly backend: string;
      readonly model: string;
      readonly reasoningEffort: string;
    };
    readonly reviewer: {
      readonly backend: string;
      readonly model: string;
      readonly reasoningEffort: string;
    };
  };
  readonly modelInference: "not_invoked";
  readonly resourceAccounting: {
    readonly executor: {
      readonly backend: string;
      readonly model: string;
      readonly providerInvocationAccounting: "trusted";
      readonly tokenAccounting: "trusted" | "unsupported";
    };
    readonly reviewer: {
      readonly backend: string;
      readonly model: string;
      readonly providerInvocationAccounting: "trusted";
      readonly tokenAccounting: "trusted" | "unsupported";
    };
  };
  readonly requestedResourceBudgetPolicy: {
    readonly maxProviderInvocationAttempts: number | null;
    readonly maxTotalTokens: number | null;
    readonly stopThresholdBasisPoints: number | null;
  };
}

function fail(message: string): never {
  throw new Error(`development preflight failed: ${message}`);
}

/**
 * Compile the static validation authority before a campaign can allocate a
 * workspace or invoke a provider. Trusted command data must still be
 * representable by the closed validation grammar. Checking the full sparse
 * table also catches broken commands before their task reaches the frontier.
 */
function assertTrustedValidationCommandAuthority(input: {
  repositoryKey: string;
  selectedTaskKey: string;
  selectedTaskNamedCommands: readonly string[];
}): void {
  const candidates: Array<{ taskKey: string; command: string }> = [];
  for (const taskKey of listSparseTaskNamedCommandKeys(input.repositoryKey)) {
    for (const command of resolveTrustedTaskNamedCommands({
      repositoryKey: input.repositoryKey,
      taskKey,
      agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    })) {
      candidates.push({ taskKey, command });
    }
  }
  // Prove the TaskContext which will be passed to RunTask too, even if it is
  // not represented by a sparse entry.
  for (const command of input.selectedTaskNamedCommands) {
    candidates.push({ taskKey: input.selectedTaskKey, command });
  }
  for (const candidate of candidates) {
    const resolved = resolveRequiredCommandIdentity(candidate.command);
    if (resolved.kind === "unresolved") {
      fail(
        `validation command authority is not executable ` +
          `(taskKey=${candidate.taskKey}, command=${JSON.stringify(candidate.command)}): ` +
          resolved.unresolved.notes,
      );
    }
  }
}

/**
 * Validate static core campaign role configuration (not Worker liveness).
 *
 * Orchestration: Temporal connection only (no separate role filesystem config).
 * Publisher: not required for ordinary campaign preflight.
 */
function validateCoreRoleConfiguration(env: NodeJS.ProcessEnv): {
  workspaceConfig: ReturnType<typeof loadWorkspaceRuntimeConfig>;
  reviewerConfig: ReturnType<typeof loadReviewerRuntimeConfig>;
} {
  let workspaceConfig;
  let reviewerConfig;
  try {
    // Temporal / orchestration connection surface
    loadTemporalConnectionConfig(env);
    workspaceConfig = loadWorkspaceRuntimeConfig(env);
    loadExecutorRuntimeConfig(env);
    loadValidationRuntimeConfig(env);
    loadReportValidatorRuntimeConfig(env);
    reviewerConfig = loadReviewerRuntimeConfig(env);
    loadCommitRuntimeConfig(env);
  } catch (error) {
    if (isOrchestrationBoundaryError(error)) {
      fail(`role configuration: ${error.message}`);
    }
    throw error;
  }
  return { workspaceConfig, reviewerConfig };
}

/**
 * Run fail-closed adopt-mode local runtime readiness checks (no model spawn).
 */
export async function runDevelopmentAdoptPreflight(
  request: DevelopmentPreflightAdoptCliRequest,
  env: NodeJS.ProcessEnv = process.env,
  deps?: DevelopmentPreflightDeps,
): Promise<DevelopmentPreflightResult> {
  const { workspaceConfig, reviewerConfig } = validateCoreRoleConfiguration(env);

  if (
    workspaceConfig.capabilities.repository.repositoryKey !==
    request.repositoryKey
  ) {
    fail(
      `repositoryKey mismatch versus configured LEWO_REPOSITORY_KEY ` +
        `(configured=${workspaceConfig.capabilities.repository.repositoryKey} ` +
        `requested=${request.repositoryKey})`,
    );
  }

  // TA026: prove live runtime identity before Temporal connect / plan bind so a
  // stale or absent development:runtime fails closed without Workflow mutation.
  const prove =
    deps?.proveRuntimeFreshness ?? proveLiveDevelopmentRuntimeFreshness;
  let runtimeFreshness: DevelopmentRuntimeFreshnessProof;
  try {
    runtimeFreshness = prove({ env });
  } catch (error) {
    if (error instanceof DevelopmentRuntimeFreshnessError) {
      throw error;
    }
    throw error;
  }

  let modelRuntime: DevelopmentPreflightResult["modelRuntime"];
  try {
    if (deps?.resolveModelRuntime !== undefined) {
      modelRuntime = deps.resolveModelRuntime(env);
    } else {
      const authority = resolveModelRuntimeAuthority(env);
      const view = modelRuntimePublicView(authority);
      modelRuntime = {
        profileSchemaVersion: view.profileSchemaVersion,
        profileDigest: view.profileDigest,
        executor: {
          backend: view.executor.backend,
          model: view.executor.model,
          reasoningEffort: view.executor.reasoningEffort,
        },
        reviewer: {
          backend: view.reviewer.backend,
          model: view.reviewer.model,
          reasoningEffort: view.reviewer.reasoningEffort,
        },
      };
    }
  } catch (error) {
    fail(
      `model runtime: ${error instanceof Error ? error.message : String(error)}`,
    );
  }

  const resourceBudgetPolicy = resourceBudgetPolicyFromOptionalCaps(request);
  const profileForAccounting: ModelRuntimeProfile = {
    schemaVersion: MODEL_RUNTIME_PROFILE_SCHEMA_VERSION,
    roles: {
      executor: {
        backend: modelRuntime.executor.backend as ModelRuntimeProfile["roles"]["executor"]["backend"],
        model: modelRuntime.executor.model,
        reasoningEffort:
          modelRuntime.executor.reasoningEffort as ModelRuntimeProfile["roles"]["executor"]["reasoningEffort"],
      },
      reviewer: {
        backend: modelRuntime.reviewer.backend as ModelRuntimeProfile["roles"]["reviewer"]["backend"],
        model: modelRuntime.reviewer.model,
        reasoningEffort:
          modelRuntime.reviewer.reasoningEffort as ModelRuntimeProfile["roles"]["reviewer"]["reasoningEffort"],
      },
    },
  };
  const capability = profileResourceAccountingCapability(profileForAccounting);
  try {
    assertTokenBudgetSupportedForProfile({
      maxTotalTokens: resourceBudgetPolicy?.maxTotalTokens,
      profile: profileForAccounting,
    });
  } catch (error) {
    fail(error instanceof Error ? error.message : String(error));
  }

  const temporal = loadTemporalConnectionConfig(env);
  if (deps?.assertTemporalReachable !== undefined) {
    try {
      await deps.assertTemporalReachable(temporal);
    } catch (error) {
      fail(
        `Temporal unreachable at ${temporal.address}/${temporal.namespace}: ${
          error instanceof Error ? error.message : String(error)
        }`,
      );
    }
  } else {
    let connection: Connection | undefined;
    try {
      connection = await Connection.connect(
        buildClientConnectionConnectOptions(temporal),
      );
      await connection.workflowService.getSystemInfo({});
      await connection.workflowService.describeNamespace({
        namespace: temporal.namespace,
      });
    } catch (error) {
      fail(
        `Temporal unreachable at ${temporal.address}/${temporal.namespace}: ${
          error instanceof Error ? error.message : String(error)
        }`,
      );
    } finally {
      try {
        await connection?.close();
      } catch {
        // best-effort
      }
    }
  }

  const registry = new ConfigRepositoryRegistry(
    workspaceConfig.capabilities.repository,
  );
  const repositoryRoot = registry.resolve(
    workspaceConfig.capabilities.repository.repositoryKey,
  );

  let bound;
  try {
    bound = bindAdoptedCampaignAuthority({
      repositoryKey: request.repositoryKey,
      planSourceRevision: request.planSourceRevision,
      sourcePlanLocator: request.sourcePlanLocator,
      baselineSourceLocator: request.baselineSourceLocator,
      repositoryRoot,
    });
  } catch (error) {
    fail(
      `adopt plan/baseline bind: ${
        error instanceof Error ? error.message : String(error)
      }`,
    );
  }

  const { plan, completionBaseline } = bound;
  const baselinePrior = projectBaselineForEligibility(completionBaseline);
  const selection = selectEligibleTask({
    plan,
    completed: baselinePrior,
  });
  if (selection.kind !== "eligible") {
    fail(
      "no eligible task after baseline projection (adopt preflight must not use completed=[])",
    );
  }
  const selected = selection.task;

  let resolved;
  try {
    resolved = resolveTrustedTaskDefinition(plan, selected.taskKey, {
      resolveRepositoryRoot: (key) => registry.resolve(key),
    });
  } catch (error) {
    fail(
      `resolveTrustedTaskDefinition: ${
        error instanceof Error ? error.message : String(error)
      }`,
    );
  }
  if (resolved.definitionDigest !== selected.definitionDigest) {
    fail("resolved definitionDigest does not match plan row");
  }
  const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });
  const provider = new GitBoundTaskContextProvider({
    repositoryRegistry: registry,
  });
  let taskContext;
  try {
    taskContext = provider.resolve({
      repositoryKey: plan.sourceRepositoryKey,
      taskKey: selected.taskKey,
      agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      taskDefinitionAuthority: authority,
    });
  } catch (error) {
    fail(
      `GitBoundTaskContextProvider: ${
        error instanceof Error ? error.message : String(error)
      }`,
    );
  }
  if (taskContext.reportTaskId !== resolved.canonical.sourceTaskId) {
    fail("task context reportTaskId does not match proven sourceTaskId");
  }
  assertTrustedValidationCommandAuthority({
    repositoryKey: taskContext.repositoryKey,
    selectedTaskKey: taskContext.taskKey,
    selectedTaskNamedCommands: taskContext.taskNamedCommands,
  });

  const probeReviewer =
    deps?.assertReviewerCapabilities ?? assertReviewerProviderCapabilities;
  try {
    probeReviewer(reviewerConfig);
  } catch (error) {
    fail(
      `reviewer capability probe: ${
        error instanceof Error ? error.message : String(error)
      }`,
    );
  }

  const requiredCampaignRoles = [
    "orchestration",
    ...DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES,
  ];
  const optionalRoles = [...OPTIONAL_PUBLICATION_ACTIVITY_WORKER_ROLES];
  const taskQueues = [
    TASK_QUEUES.orchestration,
    ...DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES.map((role) =>
      taskQueueForActivityRole(role),
    ),
  ];

  return {
    ok: true,
    mode: "adopt",
    temporal: {
      address: temporal.address,
      namespace: temporal.namespace,
      mode: temporal.mode,
      reachable: true,
      orchestrationConfig: "temporal-connection-only",
    },
    requiredCampaignRoles,
    optionalRoles,
    taskQueues,
    roleConfig: {
      orchestration: "validated",
      workspace: "validated",
      executor: "validated",
      validation: "validated",
      "report-validator": "validated",
      reviewer: "validated",
      commit: "validated",
      publisher: "not_required",
    },
    plan: {
      planTaskCount: plan.tasks.length,
      planDigest: plan.planDigest,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
    },
    baseline: {
      baselineCompletedCount: completionBaseline.tasks.length,
      baselineDigest: completionBaseline.baselineDigest,
      baselineSourceLocator: completionBaseline.baselineSourceLocator,
    },
    nextEligibleTask: {
      taskKey: selected.taskKey,
      reportTaskId: resolved.canonical.sourceTaskId,
      definitionDigest: selected.definitionDigest,
    },
    taskContext: {
      repositoryKey: taskContext.repositoryKey,
      taskKey: taskContext.taskKey,
      reportTaskId: taskContext.reportTaskId,
      taskNamedCommands: [...taskContext.taskNamedCommands],
      taskNamedCommandsAuthority: TASK_NAMED_COMMANDS_AUTHORITY_SOURCE,
    },
    reviewer: {
      backend: reviewerConfig.backend,
      capabilityProbe: "passed",
    },
    git: {
      repositoryRoot,
      targetRefReadable: true,
    },
    workerLiveness: "live_current",
    runtimeIdentity: runtimeFreshness.runtimeIdentity,
    runtimeInstanceId: runtimeFreshness.runtimeInstanceId,
    runtimeFreshness,
    modelRuntime,
    modelInference: "not_invoked",
    resourceAccounting: {
      executor: {
        backend: capability.executor.backend,
        model: capability.executor.model,
        providerInvocationAccounting: capability.executor.providerInvocationAccounting,
        tokenAccounting: capability.executor.tokenAccounting,
      },
      reviewer: {
        backend: capability.reviewer.backend,
        model: capability.reviewer.model,
        providerInvocationAccounting: capability.reviewer.providerInvocationAccounting,
        tokenAccounting: capability.reviewer.tokenAccounting,
      },
    },
    requestedResourceBudgetPolicy: {
      maxProviderInvocationAttempts:
        resourceBudgetPolicy?.maxProviderInvocationAttempts ?? null,
      maxTotalTokens: resourceBudgetPolicy?.maxTotalTokens ?? null,
      stopThresholdBasisPoints:
        resourceBudgetPolicy?.stopThresholdBasisPoints ?? null,
    },
  };
}
