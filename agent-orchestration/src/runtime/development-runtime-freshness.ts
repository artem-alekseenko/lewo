/**
 * Live development runtime freshness gate (TA026).
 *
 * Proves that the currently polling local development:runtime matches the
 * current control-plane implementation identity. Shared by:
 *   - development:preflight
 *   - development:adopt / development:start
 *
 * Never starts, signals, cancels, or resumes any Workflow.
 * Never invokes model inference.
 */

import {
  DevelopmentRuntimeFreshnessError,
  type DevelopmentRuntimeFreshnessCode,
} from "../contracts/development-runtime-freshness.js";
import {
  computeDevelopmentRuntimeIdentity,
  isDevelopmentRuntimeIdentityDigest,
  isDevelopmentRuntimeIdentityError,
  type DevelopmentRuntimeIdentityDigest,
} from "./development-runtime-identity.js";
import {
  loadRequiredModelRuntimeProfile,
} from "./model-runtime-profile.js";
import {
  DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES,
} from "./development-runtime-roles.js";
import {
  applyDevelopmentLocalDefaults,
} from "./development-local-defaults.js";
import { loadWorkspaceRuntimeConfig } from "../workspace/config.js";
import {
  classifyExistingSupervisorState,
  DEFAULT_HEARTBEAT_FRESH_MS,
  getDevelopmentRuntimeStatus,
  readDevelopmentRuntimeState,
  resolveDevelopmentRuntimePackageRoot,
  type DevelopmentRuntimeDeps,
  type DevelopmentRuntimeSupervisorState,
} from "../client/development-runtime.js";
import {
  defaultProcessIdentityFence,
  type ProcessIdentityFence,
} from "./local-process-identity.js";

export interface DevelopmentRuntimeFreshnessProof {
  readonly ok: true;
  readonly runtimeIdentity: DevelopmentRuntimeIdentityDigest;
  readonly runtimeInstanceId: string;
  readonly expectedRuntimeIdentity: DevelopmentRuntimeIdentityDigest;
  readonly repositoryKey: string;
  readonly repositoryRoot: string;
  readonly packageRoot: string;
  readonly nodeVersion: string;
  readonly requiredRoles: readonly string[];
  readonly readyRoles: readonly string[];
  readonly supervisorPid: number;
  readonly workerLiveness: "live_current";
}

export interface ProveDevelopmentRuntimeFreshnessOptions {
  readonly env?: NodeJS.ProcessEnv;
  readonly packageRoot?: string;
  readonly deps?: Partial<DevelopmentRuntimeDeps>;
  readonly processIdentityFence?: ProcessIdentityFence;
  /** Override expected identity computation (unit tests). */
  readonly computeExpectedIdentity?: typeof computeDevelopmentRuntimeIdentity;
  /** Override state read (unit tests). */
  readonly readState?: typeof readDevelopmentRuntimeState;
  /** Clock for supervisor heartbeat freshness (unit tests). */
  readonly now?: () => Date;
  /** Override heartbeat freshness window (unit tests). */
  readonly heartbeatFreshMs?: number;
}

function reject(
  code: DevelopmentRuntimeFreshnessCode,
  detail?: string,
): never {
  throw new DevelopmentRuntimeFreshnessError(code, detail);
}

function requiredCoreRoles(): readonly string[] {
  return DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES.map((role) => role.role);
}

function isHeartbeatFresh(input: {
  readonly heartbeatAtUtc: string;
  readonly nowMs: number;
  readonly heartbeatFreshMs: number;
}): boolean {
  const heartbeatMs = Date.parse(input.heartbeatAtUtc);
  if (!Number.isFinite(heartbeatMs)) {
    return false;
  }
  const age = input.nowMs - heartbeatMs;
  // Same-host local supervisor: future timestamps are not fresh authority.
  return age >= 0 && age <= input.heartbeatFreshMs;
}

/**
 * Classify a valid supervisor state against expected identity + live fencing.
 *
 * Positive `live_current` requires ALL of:
 *   - supervisor PID/starttime matched
 *   - supervisor heartbeat fresh (TA020 DEFAULT_HEARTBEAT_FRESH_MS)
 *   - READY true
 *   - all required children PID/starttime matched + ready
 *   - identity + repository bindings match
 *
 * `runtimeInstanceId` is diagnostic/correlational only — not execution authority.
 */
export function classifyLiveRuntimeFreshness(input: {
  readonly state: DevelopmentRuntimeSupervisorState;
  readonly expectedIdentity: DevelopmentRuntimeIdentityDigest;
  readonly expectedRepositoryKey: string;
  readonly expectedRepositoryRoot: string;
  readonly fence?: ProcessIdentityFence;
  readonly nowMs?: number;
  readonly heartbeatFreshMs?: number;
}): DevelopmentRuntimeFreshnessProof | DevelopmentRuntimeFreshnessCode {
  const fence = input.fence ?? defaultProcessIdentityFence;
  const { state } = input;
  const nowMs = input.nowMs ?? Date.now();
  const heartbeatFreshMs =
    input.heartbeatFreshMs ?? DEFAULT_HEARTBEAT_FRESH_MS;

  if (!isDevelopmentRuntimeIdentityDigest(state.runtimeIdentity)) {
    return "development_runtime_stale";
  }

  const classification = classifyExistingSupervisorState(state, fence);
  if (classification.anyUnverifiable) {
    return "development_runtime_identity_unverifiable";
  }
  if (classification.supervisorStatus !== "matched") {
    return "development_runtime_not_running";
  }

  if (
    state.repositoryKey !== input.expectedRepositoryKey ||
    state.repositoryRoot !== input.expectedRepositoryRoot
  ) {
    return "development_runtime_configuration_mismatch";
  }

  if (state.runtimeIdentity !== input.expectedIdentity) {
    return "development_runtime_stale";
  }

  // Matched supervisor that has stopped heartbeating is not positive authority.
  // Do not misclassify as not_running (process may still exist / be hung).
  if (
    !isHeartbeatFresh({
      heartbeatAtUtc: state.heartbeatAtUtc,
      nowMs,
      heartbeatFreshMs,
    })
  ) {
    return "development_runtime_incomplete";
  }

  if (state.ready !== true) {
    return "development_runtime_incomplete";
  }

  const required = requiredCoreRoles();
  const readyRoles: string[] = [];
  for (const role of required) {
    const child = state.children.find((entry) => entry.role === role);
    if (child === undefined) {
      return "development_runtime_incomplete";
    }
    const childStatus = fence.classifyProcessIdentity(child.identity);
    if (childStatus !== "matched" || child.ready !== true) {
      return "development_runtime_incomplete";
    }
    readyRoles.push(role);
  }

  // Publisher may be present or absent; never required for core freshness.
  return {
    ok: true,
    runtimeIdentity: state.runtimeIdentity,
    runtimeInstanceId: state.runtimeInstanceId,
    expectedRuntimeIdentity: input.expectedIdentity,
    repositoryKey: state.repositoryKey,
    repositoryRoot: state.repositoryRoot,
    packageRoot: state.packageRoot,
    nodeVersion: state.nodeVersion,
    requiredRoles: required,
    readyRoles,
    supervisorPid: state.supervisor.pid,
    workerLiveness: "live_current",
  };
}

/**
 * Fail-closed proof that a live development runtime matches current identity.
 */
export function proveLiveDevelopmentRuntimeFreshness(
  options: ProveDevelopmentRuntimeFreshnessOptions = {},
): DevelopmentRuntimeFreshnessProof {
  const env = applyDevelopmentLocalDefaults({
    ...(options.env ?? process.env),
  });
  const packageRoot =
    options.packageRoot ??
    options.deps?.packageRoot ??
    resolveDevelopmentRuntimePackageRoot();
  const fence =
    options.processIdentityFence ??
    options.deps?.processIdentityFence ??
    defaultProcessIdentityFence;

  if (!fence.platformSupportsIdentity()) {
    reject(
      "development_runtime_identity_unverifiable",
      "process identity fencing requires Linux /proc",
    );
  }

  let workspaceConfig;
  try {
    workspaceConfig = loadWorkspaceRuntimeConfig(env);
  } catch (error) {
    reject(
      "development_runtime_configuration_mismatch",
      error instanceof Error ? error.message : String(error),
    );
  }

  const repositoryKey =
    workspaceConfig.capabilities.repository.repositoryKey;
  const repositoryRoot =
    workspaceConfig.capabilities.repository.repositoryRoot;

  const compute =
    options.computeExpectedIdentity ?? computeDevelopmentRuntimeIdentity;
  let expected;
  try {
    const storageRoot = env.LEWO_STORAGE_ROOT!;
    const modelRuntimeProfileDigest =
      options.computeExpectedIdentity !== undefined
        ? `model-runtime-profile/1:sha256:${"0".repeat(64)}`
        : loadRequiredModelRuntimeProfile(storageRoot).digest;
    expected = compute({
      packageRoot,
      repositoryKey,
      repositoryRoot,
      modelRuntimeProfileDigest,
    });
  } catch (error) {
    if (isDevelopmentRuntimeIdentityError(error)) {
      if (
        error.code === "identity_source_unreadable" ||
        error.code === "identity_source_symlink" ||
        error.code === "identity_source_unexpected_node" ||
        error.code === "identity_authority_missing"
      ) {
        reject("development_runtime_identity_unverifiable", error.message);
      }
      if (error.code === "identity_bindings_invalid") {
        reject("development_runtime_configuration_mismatch", error.message);
      }
    }
    reject(
      "development_runtime_configuration_mismatch",
      error instanceof Error ? error.message : String(error),
    );
  }

  const storageRoot = env.LEWO_STORAGE_ROOT!;
  const readState = options.readState ?? readDevelopmentRuntimeState;
  const readResult =
    options.deps?.readStateResult?.() ?? readState(storageRoot);

  if (readResult.kind === "absent") {
    reject(
      "development_runtime_not_running",
      "no supervisor state; start development:runtime",
    );
  }
  if (readResult.kind === "unreadable") {
    reject(
      "development_runtime_unreadable",
      `${readResult.reason} at ${readResult.stateFile}`,
    );
  }

  const nowMs = (options.now ?? options.deps?.now ?? (() => new Date()))().getTime();
  const heartbeatFreshMs =
    options.heartbeatFreshMs ??
    options.deps?.heartbeatFreshMs ??
    DEFAULT_HEARTBEAT_FRESH_MS;

  const classified = classifyLiveRuntimeFreshness({
    state: readResult.state,
    expectedIdentity: expected.runtimeIdentity,
    expectedRepositoryKey: repositoryKey,
    expectedRepositoryRoot: repositoryRoot,
    fence,
    nowMs,
    heartbeatFreshMs,
  });
  if (typeof classified === "string") {
    reject(classified);
  }
  return classified;
}

/**
 * Operator-facing freshness view derived from status + expected identity.
 * Does not mutate Workflow state.
 */
export function describeDevelopmentRuntimeFreshness(options?: {
  readonly env?: NodeJS.ProcessEnv;
  readonly packageRoot?: string;
  readonly deps?: Partial<DevelopmentRuntimeDeps>;
}): {
  readonly status: ReturnType<typeof getDevelopmentRuntimeStatus>;
  readonly freshness:
    | "running_current"
    | "running_stale"
    | "not_running"
    | "incomplete"
    | "unreadable"
    | "configuration_mismatch"
    | "identity_unverifiable";
  readonly expectedRuntimeIdentity: DevelopmentRuntimeIdentityDigest | null;
  readonly liveRuntimeIdentity: string | null;
} {
  const status = getDevelopmentRuntimeStatus(options);
  try {
    const proof = proveLiveDevelopmentRuntimeFreshness(options);
    return {
      status,
      freshness: "running_current",
      expectedRuntimeIdentity: proof.expectedRuntimeIdentity,
      liveRuntimeIdentity: proof.runtimeIdentity,
    };
  } catch (error) {
    if (!(error instanceof DevelopmentRuntimeFreshnessError)) {
      throw error;
    }
    let freshness:
      | "running_stale"
      | "not_running"
      | "incomplete"
      | "unreadable"
      | "configuration_mismatch"
      | "identity_unverifiable";
    switch (error.code) {
      case "development_runtime_stale":
        freshness = "running_stale";
        break;
      case "development_runtime_incomplete":
        freshness = "incomplete";
        break;
      case "development_runtime_unreadable":
        freshness = "unreadable";
        break;
      case "development_runtime_configuration_mismatch":
        freshness = "configuration_mismatch";
        break;
      case "development_runtime_identity_unverifiable":
        freshness = "identity_unverifiable";
        break;
      default:
        freshness = "not_running";
    }
    let expectedRuntimeIdentity: DevelopmentRuntimeIdentityDigest | null =
      null;
    try {
      const env = applyDevelopmentLocalDefaults({
        ...(options?.env ?? process.env),
      });
      const workspaceConfig = loadWorkspaceRuntimeConfig(env);
      const packageRoot =
        options?.packageRoot ??
        options?.deps?.packageRoot ??
        resolveDevelopmentRuntimePackageRoot();
      expectedRuntimeIdentity = computeDevelopmentRuntimeIdentity({
        packageRoot,
        repositoryKey: workspaceConfig.capabilities.repository.repositoryKey,
        repositoryRoot: workspaceConfig.capabilities.repository.repositoryRoot,
        modelRuntimeProfileDigest: loadRequiredModelRuntimeProfile(
          env.LEWO_STORAGE_ROOT!,
        ).digest,
      }).runtimeIdentity;
    } catch {
      expectedRuntimeIdentity = null;
    }
    return {
      status,
      freshness,
      expectedRuntimeIdentity,
      liveRuntimeIdentity: status.liveRuntimeIdentity,
    };
  }
}
