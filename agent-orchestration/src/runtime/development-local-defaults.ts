/**
 * Non-secret local development defaults for agent-orchestration (TA020).
 *
 * Environment always wins when a key is already set. Never writes secrets
 * (Codex tokens, GitHub tokens, SSH private keys).
 *
 * Production semantics are unchanged — callers must only apply this under
 * development mode / local runtime supervisor. Operator CLI entrypoints
 * (`development:preflight|start|adopt|pause|resume|query|result|publish|models`)
 * MUST go through `applyDevelopmentOperatorEnvironment` so production
 * mode stays fail-closed (TA021).
 */

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import {
  DEFAULT_TEMPORAL_ADDRESS,
  DEFAULT_TEMPORAL_NAMESPACE,
} from "./temporal-connection.js";

export const DEFAULT_DEVELOPMENT_STORAGE_ROOT = path.join(
  os.homedir(),
  ".local",
  "share",
  "lewo-agent-orchestration",
);

export const DEFAULT_DEVELOPMENT_REPOSITORY_KEY = "lewo";
export const DEFAULT_DEVELOPMENT_COMMIT_TARGET_REF = "refs/heads/main";
export const DEFAULT_DEVELOPMENT_COMMIT_AUTHOR_NAME = "LEWO Local Agent";
export const DEFAULT_DEVELOPMENT_COMMIT_AUTHOR_EMAIL = "agent@lewo.local";
export const DEFAULT_DEVELOPMENT_EXECUTOR_BACKEND = "codex";
export const DEFAULT_DEVELOPMENT_REVIEWER_BACKEND = "codex";

function resolveGitTopLevel(cwd: string): string | undefined {
  const result = spawnSync("git", ["rev-parse", "--show-toplevel"], {
    cwd,
    encoding: "utf8",
    shell: false,
  });
  if (result.status !== 0) {
    return undefined;
  }
  const root = (result.stdout ?? "").trim();
  return root.length > 0 ? root : undefined;
}

function setDefault(
  env: NodeJS.ProcessEnv,
  key: string,
  value: string,
): void {
  const current = env[key];
  if (current !== undefined && current.trim().length > 0) {
    return;
  }
  env[key] = value;
}

/**
 * Fill missing non-secret development env keys in-place.
 *
 * Safe to call repeatedly. Does not overwrite explicit operator values.
 */
export function applyDevelopmentLocalDefaults(
  env: NodeJS.ProcessEnv = process.env,
  options?: {
    readonly packageRoot?: string;
    readonly repositoryRoot?: string;
  },
): NodeJS.ProcessEnv {
  setDefault(env, "LEWO_RUNTIME_MODE", "development");
  setDefault(env, "TEMPORAL_ADDRESS", DEFAULT_TEMPORAL_ADDRESS);
  setDefault(env, "TEMPORAL_NAMESPACE", DEFAULT_TEMPORAL_NAMESPACE);
  setDefault(env, "LEWO_REPOSITORY_KEY", DEFAULT_DEVELOPMENT_REPOSITORY_KEY);
  setDefault(env, "LEWO_STORAGE_ROOT", DEFAULT_DEVELOPMENT_STORAGE_ROOT);
  setDefault(env, "LEWO_EXECUTOR_BACKEND", DEFAULT_DEVELOPMENT_EXECUTOR_BACKEND);
  setDefault(env, "LEWO_REVIEWER_BACKEND", DEFAULT_DEVELOPMENT_REVIEWER_BACKEND);
  setDefault(
    env,
    "LEWO_COMMIT_TARGET_REF",
    DEFAULT_DEVELOPMENT_COMMIT_TARGET_REF,
  );
  setDefault(
    env,
    "LEWO_COMMIT_AUTHOR_NAME",
    DEFAULT_DEVELOPMENT_COMMIT_AUTHOR_NAME,
  );
  setDefault(
    env,
    "LEWO_COMMIT_AUTHOR_EMAIL",
    DEFAULT_DEVELOPMENT_COMMIT_AUTHOR_EMAIL,
  );

  if (
    env.LEWO_REPOSITORY_ROOT === undefined ||
    env.LEWO_REPOSITORY_ROOT.trim().length === 0
  ) {
    const packageRoot =
      options?.packageRoot ?? path.resolve(__dirname, "../..");
    const repoRoot =
      options?.repositoryRoot ??
      resolveGitTopLevel(packageRoot) ??
      path.resolve(packageRoot, "..");
    env.LEWO_REPOSITORY_ROOT = repoRoot;
  }

  // Ensure storage root exists for development capability derivation.
  const storageRoot = env.LEWO_STORAGE_ROOT!.trim();
  try {
    fs.mkdirSync(storageRoot, { recursive: true });
  } catch {
    // Config loaders will fail closed if the root is unusable.
  }

  return env;
}
