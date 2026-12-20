/**
 * Operator interface: development:models show | init | set | audit (TA029).
 *
 * Model configuration is operator-local. First-time setup uses explicit
 * `init` with all six role fields. Role-specific `set` updates an existing
 * complete trusted profile only — never bootstraps the other role.
 *
 * Changing models requires runtime stopped → init/set → new identity →
 * development:runtime → preflight → campaign. These commands never restart
 * the runtime and never invoke inference.
 */

import fs from "node:fs";
import path from "node:path";
import {
  decodeModelRuntimeProfile,
} from "../decode/model-runtime-profile.js";
import {
  persistModelRuntimeProfile,
  readModelRuntimeProfile,
  resolveModelRuntimeStorageRoot,
} from "../runtime/model-runtime-profile.js";
import {
  proveModelRuntimeProfilePins,
  resolveModelRuntimeAuthority,
  modelRuntimePublicView,
  type ModelRuntimeAuthority,
  type ResolveModelRuntimeAuthorityDeps,
} from "../runtime/model-runtime-authority.js";
import {
  getDevelopmentRuntimeStatus,
} from "./development-runtime.js";
import { applyDevelopmentOperatorEnvironment } from "../runtime/development-operator-environment.js";
import { failBoundary } from "../storage/errors.js";
import type {
  ModelRuntimeBackend,
  ModelRuntimeProfile,
} from "../contracts/model-runtime-profile.js";
import {
  collectHistoricalModelInvocationAudit,
  type HistoricalModelAuditReport,
} from "../runtime/model-runtime-audit.js";
import type {
  DevelopmentModelsInitRequest,
  DevelopmentModelsSetRequest,
} from "./development-models-cli.js";

export type ModelShowConfigurationSource =
  | "model-runtime-profile"
  | "legacy-unfrozen"
  | "absent"
  | "corrupt";

export type ModelShowAuthorityStatus =
  | "profile"
  | "legacy_unfrozen"
  | "unproven"
  | "corrupt";

export interface DevelopmentModelsShowRole {
  readonly role: "executor" | "reviewer";
  readonly backend: string | null;
  readonly model: string | null;
  readonly reasoningEffort: string | null;
  readonly invocationModel: string | null;
  readonly configurationSource: ModelShowConfigurationSource;
  readonly profileSchemaVersion: string | null;
  readonly profileDigest: string | null;
  readonly authorityStatus: ModelShowAuthorityStatus;
}

export interface DevelopmentModelsShowResult {
  readonly schemaVersion: string | null;
  readonly profileDigest: string | null;
  readonly configurationSource: ModelShowConfigurationSource;
  readonly roles: readonly DevelopmentModelsShowRole[];
  readonly corruptionReason?: string;
}

export function isDevelopmentRuntimeLiveForModelSet(
  env: NodeJS.ProcessEnv,
): boolean {
  const status = getDevelopmentRuntimeStatus({ env });
  return status.supervisorRunning === true || status.ready === true;
}

const EXPLICIT_MODEL_ENV_KEYS = [
  "LEWO_EXECUTOR_BACKEND",
  "LEWO_REVIEWER_BACKEND",
  "LEWO_EXECUTOR_CODEX_MODEL",
  "LEWO_REVIEWER_CODEX_MODEL",
  "LEWO_EXECUTOR_CURSOR_MODEL",
  "LEWO_REVIEWER_CURSOR_MODEL",
  "LEWO_EXECUTOR_CLAUDE_MODEL",
  "LEWO_REVIEWER_CLAUDE_MODEL",
  "LEWO_EXECUTOR_REASONING_EFFORT",
  "LEWO_REVIEWER_REASONING_EFFORT",
  "LEWO_EXECUTOR_INVOCATION_MODEL",
  "LEWO_REVIEWER_INVOCATION_MODEL",
  "CODEX_HOME",
] as const;

function snapshotExplicitModelEnv(
  env: NodeJS.ProcessEnv,
): Record<string, string> {
  const out: Record<string, string> = {};
  for (const key of EXPLICIT_MODEL_ENV_KEYS) {
    const value = env[key]?.trim();
    if (value !== undefined && value.length > 0) {
      out[key] = value;
    }
  }
  return out;
}

function parseCodexConfigToml(text: string): {
  readonly model: string | null;
  readonly reasoningEffort: string | null;
} {
  let model: string | null = null;
  let reasoningEffort: string | null = null;
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (line.length === 0 || line.startsWith("#")) {
      continue;
    }
    const modelMatch = /^model\s*=\s*"([A-Za-z0-9._:-]+)"\s*$/.exec(line);
    if (modelMatch !== null && model === null) {
      model = modelMatch[1]!;
    }
    const effortMatch =
      /^model_reasoning_effort\s*=\s*"(none|minimal|low|medium|high|xhigh)"\s*$/.exec(
        line,
      );
    if (effortMatch !== null && reasoningEffort === null) {
      reasoningEffort = effortMatch[1]!;
    }
  }
  return { model, reasoningEffort };
}

function observeLegacyRole(
  role: "executor" | "reviewer",
  explicit: Record<string, string>,
): Omit<
  DevelopmentModelsShowRole,
  "configurationSource" | "profileSchemaVersion" | "profileDigest"
> {
  const backendKey =
    role === "executor" ? "LEWO_EXECUTOR_BACKEND" : "LEWO_REVIEWER_BACKEND";
  const backendRaw = explicit[backendKey];
  let backend: ModelRuntimeBackend | null =
    backendRaw === "cursor" || backendRaw === "claude" ? backendRaw : null;
  let model: string | null = null;
  let reasoningEffort: string | null = null;
  let invocationModel: string | null = null;
  const explicitCodexModel =
    explicit[
      role === "executor"
        ? "LEWO_EXECUTOR_CODEX_MODEL"
        : "LEWO_REVIEWER_CODEX_MODEL"
    ] ?? null;
  const explicitCursorModel =
    explicit[
      role === "executor"
        ? "LEWO_EXECUTOR_CURSOR_MODEL"
        : "LEWO_REVIEWER_CURSOR_MODEL"
    ] ?? null;
  const explicitEffort =
    explicit[
      role === "executor"
        ? "LEWO_EXECUTOR_REASONING_EFFORT"
        : "LEWO_REVIEWER_REASONING_EFFORT"
    ] ?? null;
  const explicitInvocation =
    explicit[
      role === "executor"
        ? "LEWO_EXECUTOR_INVOCATION_MODEL"
        : "LEWO_REVIEWER_INVOCATION_MODEL"
    ] ?? null;
  if (backendRaw === "codex" && (explicitCodexModel !== null || explicitEffort !== null || explicit.CODEX_HOME !== undefined)) {
    backend = "codex";
  }
  if (backend === "codex" || (backend === null && explicit.CODEX_HOME !== undefined && role === "executor")) {
    model = explicitCodexModel;
    reasoningEffort = explicitEffort;
    if (explicit.CODEX_HOME !== undefined) {
      const configAbs = path.join(explicit.CODEX_HOME, "config.toml");
      try {
        const parsed = parseCodexConfigToml(fs.readFileSync(configAbs, "utf8"));
        if (model === null) {
          model = parsed.model;
        }
        if (reasoningEffort === null) {
          reasoningEffort = parsed.reasoningEffort;
        }
        if (model !== null || reasoningEffort !== null) {
          backend = "codex";
        }
      } catch {
        // unproven
      }
    }
    invocationModel = model;
  } else if (backend === "cursor") {
    model = explicitCursorModel;
    reasoningEffort = explicitEffort;
    invocationModel = explicitInvocation;
  } else if (backend === "claude") {
    model =
      explicit[
        role === "executor"
          ? "LEWO_EXECUTOR_CLAUDE_MODEL"
          : "LEWO_REVIEWER_CLAUDE_MODEL"
      ] ?? null;
    reasoningEffort = explicitEffort;
    invocationModel = explicitInvocation;
  }
  const proven = backend !== null || model !== null || reasoningEffort !== null;
  return {
    role,
    backend,
    model,
    reasoningEffort,
    invocationModel,
    authorityStatus: proven ? "legacy_unfrozen" : "unproven",
  };
}

function assertNoCredentials(view: unknown): void {
  const secrets = JSON.stringify(view);
  if (
    /api[_-]?key/i.test(secrets) ||
    /xai/i.test(secrets) ||
    /bearer/i.test(secrets)
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "model show output must not contain credentials",
    );
  }
}

export function showDevelopmentModels(
  env: NodeJS.ProcessEnv = process.env,
  resolveAuthority: typeof resolveModelRuntimeAuthority = resolveModelRuntimeAuthority,
): DevelopmentModelsShowResult {
  const explicit = snapshotExplicitModelEnv(env);
  const operatorEnv = applyDevelopmentOperatorEnvironment({ ...env });
  const storageRoot = resolveModelRuntimeStorageRoot(operatorEnv);
  const existing = readModelRuntimeProfile(storageRoot);
  if (existing.kind === "corrupt") {
    const result: DevelopmentModelsShowResult = {
      schemaVersion: null,
      profileDigest: null,
      configurationSource: "corrupt",
      corruptionReason: existing.reason,
      roles: [
        {
          role: "executor",
          backend: null,
          model: null,
          reasoningEffort: null,
          invocationModel: null,
          configurationSource: "corrupt",
          profileSchemaVersion: null,
          profileDigest: null,
          authorityStatus: "corrupt",
        },
        {
          role: "reviewer",
          backend: null,
          model: null,
          reasoningEffort: null,
          invocationModel: null,
          configurationSource: "corrupt",
          profileSchemaVersion: null,
          profileDigest: null,
          authorityStatus: "corrupt",
        },
      ],
    };
    assertNoCredentials(result);
    return result;
  }
  if (existing.kind === "absent") {
    const source: ModelShowConfigurationSource = "legacy-unfrozen";
    const executor = observeLegacyRole("executor", explicit);
    const reviewer = observeLegacyRole("reviewer", explicit);
    const result: DevelopmentModelsShowResult = {
      schemaVersion: null,
      profileDigest: null,
      configurationSource:
        executor.authorityStatus === "unproven" &&
        reviewer.authorityStatus === "unproven"
          ? "absent"
          : source,
      roles: [
        {
          ...executor,
          configurationSource:
            executor.authorityStatus === "unproven" ? "absent" : source,
          profileSchemaVersion: null,
          profileDigest: null,
        },
        {
          ...reviewer,
          configurationSource:
            reviewer.authorityStatus === "unproven" ? "absent" : source,
          profileSchemaVersion: null,
          profileDigest: null,
        },
      ],
    };
    assertNoCredentials(result);
    return result;
  }

  const authority = resolveAuthority(operatorEnv);
  const view = modelRuntimePublicView(authority);
  assertNoCredentials(view);
  const common = {
    configurationSource: "model-runtime-profile" as const,
    profileSchemaVersion: view.profileSchemaVersion,
    profileDigest: view.profileDigest,
    authorityStatus: "profile" as const,
  };
  return {
    schemaVersion: view.profileSchemaVersion,
    profileDigest: view.profileDigest,
    configurationSource: "model-runtime-profile",
    roles: [
      { role: "executor", ...view.executor, ...common },
      { role: "reviewer", ...view.reviewer, ...common },
    ],
  };
}

function assertRuntimeStoppedForMutation(
  operatorEnv: NodeJS.ProcessEnv,
  isRuntimeLive: (env: NodeJS.ProcessEnv) => boolean,
  command: "init" | "set",
): void {
  if (isRuntimeLive(operatorEnv)) {
    throw new Error(
      `development:models ${command} refused: development runtime is live/current; stop it first, then ${command}, then start a new runtime`,
    );
  }
}

function persistValidatedProfile(input: {
  readonly storageRoot: string;
  readonly profile: ModelRuntimeProfile;
  readonly operatorEnv: NodeJS.ProcessEnv;
  readonly deps?: {
    readonly resolveAuthority?: typeof resolveModelRuntimeAuthority;
    readonly discoverCursor?: ResolveModelRuntimeAuthorityDeps["discoverCursor"];
    readonly discoverCodex?: ResolveModelRuntimeAuthorityDeps["discoverCodex"];
    readonly discoverClaude?: ResolveModelRuntimeAuthorityDeps["discoverClaude"];
  };
}): DevelopmentModelsShowResult {
  const decoded = decodeModelRuntimeProfile(input.profile);
  proveModelRuntimeProfilePins(decoded, input.operatorEnv, {
    ...(input.deps?.discoverCursor !== undefined
      ? { discoverCursor: input.deps.discoverCursor }
      : {}),
    ...(input.deps?.discoverCodex !== undefined
      ? { discoverCodex: input.deps.discoverCodex }
      : {}),
    ...(input.deps?.discoverClaude !== undefined
      ? { discoverClaude: input.deps.discoverClaude }
      : {}),
  });
  persistModelRuntimeProfile({
    storageRoot: input.storageRoot,
    profile: decoded,
  });
  const resolve =
    input.deps?.resolveAuthority ??
    ((env: NodeJS.ProcessEnv) =>
      resolveModelRuntimeAuthority(env, {
        ...(input.deps?.discoverCursor !== undefined
          ? { discoverCursor: input.deps.discoverCursor }
          : {}),
        ...(input.deps?.discoverCodex !== undefined
          ? { discoverCodex: input.deps.discoverCodex }
          : {}),
        ...(input.deps?.discoverClaude !== undefined
          ? { discoverClaude: input.deps.discoverClaude }
          : {}),
      }));
  return showDevelopmentModels(input.operatorEnv, resolve);
}

export function initDevelopmentModels(
  request: DevelopmentModelsInitRequest,
  env: NodeJS.ProcessEnv = process.env,
  deps?: {
    readonly resolveAuthority?: typeof resolveModelRuntimeAuthority;
    readonly isRuntimeLive?: (env: NodeJS.ProcessEnv) => boolean;
    readonly discoverCursor?: ResolveModelRuntimeAuthorityDeps["discoverCursor"];
    readonly discoverCodex?: ResolveModelRuntimeAuthorityDeps["discoverCodex"];
    readonly discoverClaude?: ResolveModelRuntimeAuthorityDeps["discoverClaude"];
  },
): DevelopmentModelsShowResult {
  const operatorEnv = applyDevelopmentOperatorEnvironment({ ...env });
  const live =
    deps?.isRuntimeLive ?? isDevelopmentRuntimeLiveForModelSet;
  assertRuntimeStoppedForMutation(operatorEnv, live, "init");
  const storageRoot = resolveModelRuntimeStorageRoot(operatorEnv);
  const existing = readModelRuntimeProfile(storageRoot);
  if (existing.kind === "corrupt") {
    throw new Error(
      "development:models init refused: existing profile is corrupt and will not be overwritten",
    );
  }
  if (existing.kind === "loaded") {
    throw new Error(
      "development:models init refused: a valid model-runtime-profile already exists; use set to change one role",
    );
  }
  const next: ModelRuntimeProfile = decodeModelRuntimeProfile({
    schemaVersion: "model-runtime-profile/1",
    roles: {
      executor: {
        backend: request.executorBackend,
        model: request.executorModel,
        reasoningEffort: request.executorReasoningEffort,
      },
      reviewer: {
        backend: request.reviewerBackend,
        model: request.reviewerModel,
        reasoningEffort: request.reviewerReasoningEffort,
      },
    },
  });
  return persistValidatedProfile({
    storageRoot,
    profile: next,
    operatorEnv,
    deps: {
      ...(deps?.resolveAuthority !== undefined
        ? { resolveAuthority: deps.resolveAuthority }
        : {}),
      ...(deps?.discoverCursor !== undefined
        ? { discoverCursor: deps.discoverCursor }
        : {}),
      ...(deps?.discoverCodex !== undefined
        ? { discoverCodex: deps.discoverCodex }
        : {}),
      ...(deps?.discoverClaude !== undefined
        ? { discoverClaude: deps.discoverClaude }
        : {}),
    },
  });
}

export function setDevelopmentModelRole(
  request: DevelopmentModelsSetRequest,
  env: NodeJS.ProcessEnv = process.env,
  deps?: {
    readonly resolveAuthority?: typeof resolveModelRuntimeAuthority;
    readonly isRuntimeLive?: (env: NodeJS.ProcessEnv) => boolean;
    readonly discoverCursor?: ResolveModelRuntimeAuthorityDeps["discoverCursor"];
    readonly discoverCodex?: ResolveModelRuntimeAuthorityDeps["discoverCodex"];
    readonly discoverClaude?: ResolveModelRuntimeAuthorityDeps["discoverClaude"];
  },
): DevelopmentModelsShowResult {
  const operatorEnv = applyDevelopmentOperatorEnvironment({ ...env });
  const live =
    deps?.isRuntimeLive ?? isDevelopmentRuntimeLiveForModelSet;
  assertRuntimeStoppedForMutation(operatorEnv, live, "set");
  const storageRoot = resolveModelRuntimeStorageRoot(operatorEnv);
  const existing = readModelRuntimeProfile(storageRoot);
  if (existing.kind === "corrupt") {
    throw new Error(
      "development:models set refused: existing profile is corrupt and will not be overwritten",
    );
  }
  if (existing.kind === "absent") {
    throw new Error(
      "development:models set refused: model-runtime-profile is absent; initialize the full profile first with development:models init --executor-backend ... --executor-model ... --executor-reasoning-effort ... --reviewer-backend ... --reviewer-model ... --reviewer-reasoning-effort ...",
    );
  }
  const otherRole =
    request.role === "executor"
      ? existing.loaded.profile.roles.reviewer
      : existing.loaded.profile.roles.executor;
  const next: ModelRuntimeProfile = decodeModelRuntimeProfile({
    schemaVersion: "model-runtime-profile/1",
    roles: {
      executor:
        request.role === "executor"
          ? {
              backend: request.backend,
              model: request.model,
              reasoningEffort: request.reasoningEffort,
            }
          : otherRole,
      reviewer:
        request.role === "reviewer"
          ? {
              backend: request.backend,
              model: request.model,
              reasoningEffort: request.reasoningEffort,
            }
          : otherRole,
    },
  });
  return persistValidatedProfile({
    storageRoot,
    profile: next,
    operatorEnv,
    deps: {
      ...(deps?.resolveAuthority !== undefined
        ? { resolveAuthority: deps.resolveAuthority }
        : {}),
      ...(deps?.discoverCursor !== undefined
        ? { discoverCursor: deps.discoverCursor }
        : {}),
      ...(deps?.discoverCodex !== undefined
        ? { discoverCodex: deps.discoverCodex }
        : {}),
      ...(deps?.discoverClaude !== undefined
        ? { discoverClaude: deps.discoverClaude }
        : {}),
    },
  });
}

export function auditDevelopmentModels(input: {
  readonly env?: NodeJS.ProcessEnv;
  readonly taskKey?: string;
}): HistoricalModelAuditReport {
  const operatorEnv = applyDevelopmentOperatorEnvironment({
    ...(input.env ?? process.env),
  });
  return collectHistoricalModelInvocationAudit({
    env: operatorEnv,
    ...(input.taskKey !== undefined ? { taskKey: input.taskKey } : {}),
  });
}

export function describeModelRuntimeForPreflight(
  authority: ModelRuntimeAuthority,
): {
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
} {
  const view = modelRuntimePublicView(authority);
  return {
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
