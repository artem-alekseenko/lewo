/**
 * Shared local development operator CLI environment boundary (TA021).
 *
 * Convenience stays at the development:* operator composition boundary.
 * Production mode is never given synthesized repository/storage/backend/
 * commit defaults. Lower-level production config loaders remain fail-closed.
 *
 * Secrets (Codex tokens, GitHub tokens, SSH private keys, publication
 * credentials) are never synthesized.
 */

import { applyDevelopmentLocalDefaults } from "./development-local-defaults.js";

/** Shared non-secret fields that preflight and adopt must resolve identically. */
export const DEVELOPMENT_OPERATOR_SHARED_ENV_KEYS = [
  "LEWO_RUNTIME_MODE",
  "LEWO_REPOSITORY_KEY",
  "LEWO_REPOSITORY_ROOT",
  "TEMPORAL_ADDRESS",
  "TEMPORAL_NAMESPACE",
  "LEWO_STORAGE_ROOT",
  "LEWO_EXECUTOR_BACKEND",
  "LEWO_REVIEWER_BACKEND",
  "LEWO_COMMIT_TARGET_REF",
] as const;

export type DevelopmentOperatorSharedEnvKey =
  (typeof DEVELOPMENT_OPERATOR_SHARED_ENV_KEYS)[number];

export type DevelopmentOperatorSharedEnv = {
  readonly [K in DevelopmentOperatorSharedEnvKey]: string;
};

/**
 * Apply non-secret local operator defaults for development:* CLI entrypoints.
 *
 * Mode semantics:
 * - `LEWO_RUNTIME_MODE=production` → env untouched (fail closed later).
 * - `LEWO_RUNTIME_MODE=development` → apply {@link applyDevelopmentLocalDefaults}.
 * - absent / empty → select development and apply local defaults.
 * - any other value → leave untouched (loaders fail closed on invalid mode).
 *
 * Explicit non-empty environment values always win when defaults are applied.
 */
export function applyDevelopmentOperatorEnvironment(
  env: NodeJS.ProcessEnv = process.env,
  options?: {
    readonly packageRoot?: string;
    readonly repositoryRoot?: string;
  },
): NodeJS.ProcessEnv {
  const raw = env.LEWO_RUNTIME_MODE?.trim();
  if (raw === "production") {
    return env;
  }
  if (raw !== undefined && raw.length > 0 && raw !== "development") {
    return env;
  }
  return applyDevelopmentLocalDefaults(env, options);
}

/**
 * Snapshot shared operator fields after the CLI environment boundary.
 * Used by parity tests and diagnostics — not a second defaults source.
 */
export function readDevelopmentOperatorSharedEnv(
  env: NodeJS.ProcessEnv,
): DevelopmentOperatorSharedEnv {
  const out = {} as {
    -readonly [K in DevelopmentOperatorSharedEnvKey]: string;
  };
  for (const key of DEVELOPMENT_OPERATOR_SHARED_ENV_KEYS) {
    const value = env[key]?.trim();
    if (value === undefined || value.length === 0) {
      throw new Error(`development operator shared env missing ${key}`);
    }
    out[key] = value;
  }
  return out;
}
