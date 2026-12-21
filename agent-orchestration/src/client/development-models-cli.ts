/**
 * Exact CLI for development:models show|init|set|audit (TA029).
 */

import type { ModelRuntimeBackend } from "../contracts/model-runtime-profile.js";
import { assertValidTaskKey } from "../pure/keys.js";

export const DEVELOPMENT_MODELS_SET_ALLOWED_FLAGS = [
  "role",
  "backend",
  "model",
  "reasoning-effort",
] as const;

export const DEVELOPMENT_MODELS_INIT_ALLOWED_FLAGS = [
  "executor-backend",
  "executor-model",
  "executor-reasoning-effort",
  "reviewer-backend",
  "reviewer-model",
  "reviewer-reasoning-effort",
] as const;

export const DEVELOPMENT_MODELS_SET_BANNED_FLAGS = [
  "provider",
  "xai",
  "api-key",
  "executable",
  "url",
  "endpoint",
  "prompt",
  "restart",
] as const;

export const DEVELOPMENT_MODELS_AUDIT_ALLOWED_FLAGS = [
  "task-key",
] as const;

function parseExactFlagPairs(
  argv: string[],
  allowedFlags: readonly string[],
  bannedFlags: readonly string[],
): Record<string, string> {
  const out: Record<string, string> = {};
  const seen = new Set<string>();
  const allowed = new Set<string>(allowedFlags);
  const banned = new Set<string>(bannedFlags);

  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (token === undefined) {
      continue;
    }
    if (!token.startsWith("--")) {
      throw new Error(`unexpected positional argument: ${token}`);
    }
    const key = token.slice(2);
    if (key.length === 0) {
      throw new Error("unknown flag --");
    }
    if (banned.has(key)) {
      throw new Error(`forbidden flag --${key}`);
    }
    if (!allowed.has(key)) {
      throw new Error(`unknown flag --${key}`);
    }
    if (seen.has(key)) {
      throw new Error(`duplicate flag --${key}`);
    }
    const value = argv[i + 1];
    if (value === undefined || value.startsWith("--")) {
      throw new Error(`missing value for --${key}`);
    }
    seen.add(key);
    out[key] = value;
    i += 1;
  }
  return out;
}

export interface DevelopmentModelsSetRequest {
  readonly role: "executor" | "reviewer";
  readonly backend: ModelRuntimeBackend;
  readonly model: string;
  readonly reasoningEffort: string;
}

export function parseDevelopmentModelsSetArgv(
  argv: string[],
): DevelopmentModelsSetRequest {
  const flags = parseExactFlagPairs(
    argv,
    DEVELOPMENT_MODELS_SET_ALLOWED_FLAGS,
    DEVELOPMENT_MODELS_SET_BANNED_FLAGS,
  );
  for (const required of DEVELOPMENT_MODELS_SET_ALLOWED_FLAGS) {
    if (!(required in flags)) {
      throw new Error(`missing required flag --${required}`);
    }
  }
  const role = flags.role;
  if (role !== "executor" && role !== "reviewer") {
    throw new Error("--role must be executor or reviewer");
  }
  const backend = flags.backend;
  if (backend !== "codex" && backend !== "cursor" && backend !== "claude") {
    throw new Error("--backend must be codex, cursor or claude");
  }
  return {
    role,
    backend,
    model: flags.model!,
    reasoningEffort: flags["reasoning-effort"]!,
  };
}

export interface DevelopmentModelsInitRequest {
  readonly executorBackend: ModelRuntimeBackend;
  readonly executorModel: string;
  readonly executorReasoningEffort: string;
  readonly reviewerBackend: ModelRuntimeBackend;
  readonly reviewerModel: string;
  readonly reviewerReasoningEffort: string;
}

function parseBackendFlag(
  value: string | undefined,
  flag: string,
): ModelRuntimeBackend {
  if (value !== "codex" && value !== "cursor" && value !== "claude") {
    throw new Error(`${flag} must be codex, cursor or claude`);
  }
  return value;
}

export function parseDevelopmentModelsInitArgv(
  argv: string[],
): DevelopmentModelsInitRequest {
  const flags = parseExactFlagPairs(
    argv,
    DEVELOPMENT_MODELS_INIT_ALLOWED_FLAGS,
    DEVELOPMENT_MODELS_SET_BANNED_FLAGS,
  );
  for (const required of DEVELOPMENT_MODELS_INIT_ALLOWED_FLAGS) {
    if (!(required in flags)) {
      throw new Error(`missing required flag --${required}`);
    }
  }
  return {
    executorBackend: parseBackendFlag(
      flags["executor-backend"],
      "--executor-backend",
    ),
    executorModel: flags["executor-model"]!,
    executorReasoningEffort: flags["executor-reasoning-effort"]!,
    reviewerBackend: parseBackendFlag(
      flags["reviewer-backend"],
      "--reviewer-backend",
    ),
    reviewerModel: flags["reviewer-model"]!,
    reviewerReasoningEffort: flags["reviewer-reasoning-effort"]!,
  };
}

export interface DevelopmentModelsAuditRequest {
  readonly taskKey?: string;
}

export function parseDevelopmentModelsAuditArgv(
  argv: string[],
): DevelopmentModelsAuditRequest {
  if (argv.length === 0) {
    return {};
  }
  const flags = parseExactFlagPairs(
    argv,
    DEVELOPMENT_MODELS_AUDIT_ALLOWED_FLAGS,
    DEVELOPMENT_MODELS_SET_BANNED_FLAGS,
  );
  if (flags["task-key"] !== undefined) {
    const raw = flags["task-key"].trim();
    assertValidTaskKey(raw);
    return { taskKey: raw };
  }
  return {};
}
