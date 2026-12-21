/**
 * Apply trusted model-runtime-profile authority onto development env (TA029).
 *
 * Loads the operator profile, proves backend invocation pins against local
 * CLI catalogs (no inference), and injects non-secret Worker env keys.
 *
 * Discovers ONLY the distinct backends selected by the complete trusted
 * profile. Unused peer backends are never probed.
 */

import type {
  ModelRuntimeBackend,
  ModelRuntimeProfile,
} from "../contracts/model-runtime-profile.js";
import {
  applyModelRuntimeProfileToEnv,
  loadRequiredModelRuntimeProfile,
  resolveModelRuntimeStorageRoot,
  type LoadedModelRuntimeProfile,
} from "./model-runtime-profile.js";
import {
  discoverClaudeCapabilityCatalog,
  discoverCodexCapabilityCatalog,
  discoverCursorCapabilityCatalog,
  resolveInvocationModel,
  type ClaudeCapabilityCatalog,
  type CodexCapabilityCatalog,
  type CursorCapabilityCatalog,
} from "./model-runtime-capability.js";
import { failBoundary } from "../storage/errors.js";

export interface ModelRuntimeAuthority {
  readonly loaded: LoadedModelRuntimeProfile;
  readonly executorInvocationModel: string;
  readonly reviewerInvocationModel: string;
}

export interface ResolveModelRuntimeAuthorityDeps {
  readonly discoverCursor?: (executable: string) => CursorCapabilityCatalog;
  readonly discoverCodex?: (executable: string) => CodexCapabilityCatalog;
  readonly discoverClaude?: (executable: string) => ClaudeCapabilityCatalog;
  readonly cursorExecutable?: string;
  readonly codexExecutable?: string;
  readonly claudeExecutable?: string;
}

export interface ProvenModelRuntimePins {
  readonly executorInvocationModel: string;
  readonly reviewerInvocationModel: string;
  readonly cursorCliProtocol?: "cursor" | "grok";
}

function selectedBackends(profile: ModelRuntimeProfile): Set<ModelRuntimeBackend> {
  return new Set([
    profile.roles.executor.backend,
    profile.roles.reviewer.backend,
  ]);
}

/**
 * Prove invocation pins for a candidate profile against only the backends
 * that profile actually selects. Does not persist and does not mutate env.
 */
export function proveModelRuntimeProfilePins(
  profile: ModelRuntimeProfile,
  env: NodeJS.ProcessEnv,
  deps?: ResolveModelRuntimeAuthorityDeps,
): ProvenModelRuntimePins {
  const needed = selectedBackends(profile);
  const cursorExecutable =
    deps?.cursorExecutable ??
    env.LEWO_REVIEWER_CURSOR_EXECUTABLE?.trim() ??
    env.LEWO_EXECUTOR_CURSOR_EXECUTABLE?.trim() ??
    "agent";
  const codexExecutable =
    deps?.codexExecutable ??
    env.LEWO_EXECUTOR_CODEX_EXECUTABLE?.trim() ??
    env.LEWO_REVIEWER_CODEX_EXECUTABLE?.trim() ??
    "codex";
  const claudeExecutable =
    deps?.claudeExecutable ??
    env.LEWO_EXECUTOR_CLAUDE_EXECUTABLE?.trim() ??
    env.LEWO_REVIEWER_CLAUDE_EXECUTABLE?.trim() ??
    "claude";

  let cursorCatalog: CursorCapabilityCatalog | undefined;
  let codexCatalog: CodexCapabilityCatalog | undefined;
  let claudeCatalog: ClaudeCapabilityCatalog | undefined;
  if (needed.has("cursor")) {
    cursorCatalog = (deps?.discoverCursor ?? discoverCursorCapabilityCatalog)(
      cursorExecutable,
    );
  }
  if (needed.has("codex")) {
    codexCatalog = (deps?.discoverCodex ?? discoverCodexCapabilityCatalog)(
      codexExecutable,
    );
  }

  if (needed.has("claude")) {
    claudeCatalog = (deps?.discoverClaude ?? discoverClaudeCapabilityCatalog)(
      claudeExecutable,
    );
  }

  const executorInvocationModel = resolveInvocationModel({
    selection: profile.roles.executor,
    ...(cursorCatalog !== undefined ? { cursorCatalog } : {}),
    ...(codexCatalog !== undefined ? { codexCatalog } : {}),
    ...(claudeCatalog !== undefined ? { claudeCatalog } : {}),
  });
  const reviewerInvocationModel = resolveInvocationModel({
    selection: profile.roles.reviewer,
    ...(cursorCatalog !== undefined ? { cursorCatalog } : {}),
    ...(codexCatalog !== undefined ? { codexCatalog } : {}),
    ...(claudeCatalog !== undefined ? { claudeCatalog } : {}),
  });
  if (
    executorInvocationModel.includes("\0") ||
    reviewerInvocationModel.includes("\0")
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "model invocation pin contains illegal characters",
    );
  }
  return { executorInvocationModel, reviewerInvocationModel,
    ...(cursorCatalog ? { cursorCliProtocol: /Grok Build TUI/.test(cursorCatalog.helpText) ? "grok" as const : "cursor" as const } : {}) };
}

export function resolveModelRuntimeAuthority(
  env: NodeJS.ProcessEnv,
  deps?: ResolveModelRuntimeAuthorityDeps,
): ModelRuntimeAuthority {
  const storageRoot = resolveModelRuntimeStorageRoot(env);
  const loaded = loadRequiredModelRuntimeProfile(storageRoot);
  const pins = proveModelRuntimeProfilePins(loaded.profile, env, deps);
  applyModelRuntimeProfileToEnv(env, loaded.profile, pins);
  return {
    loaded,
    executorInvocationModel: pins.executorInvocationModel,
    reviewerInvocationModel: pins.reviewerInvocationModel,
  };
}

export function modelRuntimePublicView(authority: ModelRuntimeAuthority): {
  readonly profileSchemaVersion: string;
  readonly profileDigest: string;
  readonly executor: {
    readonly backend: string;
    readonly model: string;
    readonly reasoningEffort: string;
    readonly invocationModel: string;
  };
  readonly reviewer: {
    readonly backend: string;
    readonly model: string;
    readonly reasoningEffort: string;
    readonly invocationModel: string;
  };
} {
  const { profile, digest } = authority.loaded;
  return {
    profileSchemaVersion: profile.schemaVersion,
    profileDigest: digest,
    executor: {
      backend: profile.roles.executor.backend,
      model: profile.roles.executor.model,
      reasoningEffort: profile.roles.executor.reasoningEffort,
      invocationModel: authority.executorInvocationModel,
    },
    reviewer: {
      backend: profile.roles.reviewer.backend,
      model: profile.roles.reviewer.model,
      reasoningEffort: profile.roles.reviewer.reasoningEffort,
      invocationModel: authority.reviewerInvocationModel,
    },
  };
}
