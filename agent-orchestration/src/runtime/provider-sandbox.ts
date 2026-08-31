import { accessSync, constants } from "node:fs";
import { failBoundary } from "../storage/errors.js";
import type { ProviderInvocation } from "../executor/providers/types.js";
import { isProductionMode, loadRuntimeMode } from "./mode.js";

/**
 * OS sandbox for model provider child processes (TA013.2 / TA029).
 *
 * Worker process and model subprocess are different trust levels.
 * TA008/TA010 provider argv controls are not enough — Linux isolation is
 * required for reviewer Cursor even in development.
 *
 * Default: production wraps with bubblewrap; development is a no-op.
 * Cursor reviewer: requirement `always` (development is not unsandboxed).
 * Production: fail closed if bubblewrap is unavailable.
 */

export const BUBBLEWRAP_EXECUTABLE = "bwrap";

export type ProviderSandboxRole = "executor" | "reviewer";

export interface ProviderSandboxMount {
  /** Absolute host path. */
  hostPath: string;
  /** Absolute path inside the sandbox (defaults to hostPath). */
  destPath?: string;
  readOnly?: boolean;
}

export interface ProviderSandboxPlan {
  role: ProviderSandboxRole;
  /** Owned worktree (executor) or sealed view/output dirs (reviewer). */
  readWriteMounts: readonly ProviderSandboxMount[];
  readOnlyMounts: readonly ProviderSandboxMount[];
  /** Extra args appended before `--` and the provider command. */
  extraArgs?: readonly string[];
}

const FORBIDDEN_CHILD_ENV_PREFIXES = [
  "TEMPORAL_",
  "LEWO_CAP_",
] as const;

const FORBIDDEN_CHILD_ENV_KEYS = [
  "LEWO_REPOSITORY_ROOT",
  "LEWO_STORAGE_ROOT",
  "GIT_DIR",
  "GIT_WORK_TREE",
  "GIT_COMMON_DIR",
  "GIT_INDEX_FILE",
  "GIT_OBJECT_DIRECTORY",
  "GIT_ALTERNATE_OBJECT_DIRECTORIES",
  "GIT_CONFIG",
  "GIT_CONFIG_COUNT",
  "GIT_CONFIG_GLOBAL",
  "GIT_CONFIG_SYSTEM",
  "GIT_SSH",
  "GIT_SSH_COMMAND",
  "GIT_ASKPASS",
  "SSH_AUTH_SOCK",
  "DOCKER_HOST",
  "DOCKER_CONTEXT",
  "DOCKER_CERT_PATH",
] as const;

/**
 * Assert a child environment never carries Worker Temporal / capability /
 * Git-routing / Docker authority. Used by production sandbox + unit tests.
 */
export function assertProviderChildEnvironmentClean(
  env: NodeJS.ProcessEnv,
): void {
  for (const key of Object.keys(env)) {
    for (const prefix of FORBIDDEN_CHILD_ENV_PREFIXES) {
      if (key.startsWith(prefix)) {
        failBoundary(
          "orchestration_invariant_failed",
          `provider child must not inherit ${prefix}*`,
        );
      }
    }
    if ((FORBIDDEN_CHILD_ENV_KEYS as readonly string[]).includes(key)) {
      failBoundary(
        "orchestration_invariant_failed",
        `provider child must not inherit ${key}`,
      );
    }
  }
}

export function isBubblewrapAvailable(
  executable: string = BUBBLEWRAP_EXECUTABLE,
): boolean {
  try {
    // resolve via PATH: check common locations if bare name
    if (executable.includes("/")) {
      accessSync(executable, constants.X_OK);
      return true;
    }
    const pathEnv = process.env.PATH ?? "";
    for (const dir of pathEnv.split(":")) {
      if (!dir) continue;
      try {
        accessSync(`${dir}/${executable}`, constants.X_OK);
        return true;
      } catch {
        // continue
      }
    }
    return false;
  } catch {
    return false;
  }
}

function mountArgs(mount: ProviderSandboxMount): string[] {
  const dest = mount.destPath ?? mount.hostPath;
  if (mount.readOnly) {
    return ["--ro-bind", mount.hostPath, dest];
  }
  return ["--bind", mount.hostPath, dest];
}

/**
 * Build bubblewrap argv that wraps a provider executable.
 *
 * Exposes only planned mounts. Does not inherit ambient FDs beyond stdio
 * (caller must spawn with stdio ignore/pipe and no passFd).
 */
export function buildBubblewrapArgv(
  plan: ProviderSandboxPlan,
  invocation: ProviderInvocation,
): { executable: string; args: string[] } {
  const args: string[] = [
    "--die-with-parent",
    "--new-session",
    "--unshare-pid",
    "--proc",
    "/proc",
    "--dev",
    "/dev",
    "--tmpfs",
    "/tmp",
    "--cap-drop",
    "ALL",
    // Runtime libraries (Node/provider binaries typically need these).
    "--ro-bind",
    "/usr",
    "/usr",
    "--ro-bind",
    "/lib",
    "/lib",
    "--ro-bind-try",
    "/lib64",
    "/lib64",
    "--ro-bind-try",
    "/bin",
    "/bin",
    "--ro-bind-try",
    "/sbin",
    "/sbin",
    "--ro-bind-try",
    "/etc/resolv.conf",
    "/etc/resolv.conf",
    "--ro-bind-try",
    "/etc/ssl",
    "/etc/ssl",
    "--ro-bind-try",
    "/etc/nsswitch.conf",
    "/etc/nsswitch.conf",
    "--ro-bind-try",
    "/etc/passwd",
    "/etc/passwd",
    "--ro-bind-try",
    "/etc/group",
    "/etc/group",
  ];

  for (const mount of plan.readOnlyMounts) {
    args.push(...mountArgs({ ...mount, readOnly: true }));
  }
  for (const mount of plan.readWriteMounts) {
    args.push(...mountArgs({ ...mount, readOnly: false }));
  }
  if (plan.extraArgs) {
    args.push(...plan.extraArgs);
  }

  // chdir after mounts so cwd is the bound inode, not a writable tmpfs
  // directory created to satisfy an early --chdir.
  args.push("--chdir", invocation.cwd);

  // Do not unshare network: the Cursor/Codex provider process needs
  // inference-service transport. That is distinct from model-driven
  // WebFetch / shell / MCP, which Cursor reviewer permissions deny.


  args.push("--", invocation.executable, ...invocation.args);
  return { executable: BUBBLEWRAP_EXECUTABLE, args };
}

export type ProviderSandboxRequirement = "production-only" | "always";

export interface WrapProviderInvocationOptions {
  env?: NodeJS.ProcessEnv;
  plan?: ProviderSandboxPlan | undefined;
  /** Override availability probe (tests). */
  bubblewrapAvailable?: boolean;
  /**
   * `production-only` (default): development returns the invocation unchanged.
   * `always`: wrap even in development (Cursor reviewer).
   */
  requirement?: ProviderSandboxRequirement;
}

/**
 * Wrap executor/reviewer provider invocations with bubblewrap when required.
 * Development executor/Codex reviewer remain production-only (Codex has its
 * own sealed permission profile). Cursor reviewer uses `requirement: always`.
 */
export function wrapProviderInvocationForSandbox(
  invocation: ProviderInvocation,
  options: WrapProviderInvocationOptions = {},
): ProviderInvocation {
  const env = options.env ?? process.env;
  const mode = loadRuntimeMode(env);
  assertProviderChildEnvironmentClean(invocation.env);

  const requirement = options.requirement ?? "production-only";
  const mustSandbox =
    requirement === "always" || isProductionMode(mode);
  if (!mustSandbox) {
    return invocation;
  }

  if (isProductionMode(mode)) {
    const sandboxFlag = env.LEWO_PROVIDER_SANDBOX?.trim();
    if (
      sandboxFlag !== undefined &&
      sandboxFlag.length > 0 &&
      sandboxFlag !== "bubblewrap"
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "LEWO_PROVIDER_SANDBOX must be bubblewrap in production",
      );
    }
  }

  if (options.plan === undefined) {
    failBoundary(
      "orchestration_invariant_failed",
      "provider sandbox requires an explicit mount plan",
    );
  }

  const available =
    options.bubblewrapAvailable ?? isBubblewrapAvailable();
  if (!available) {
    failBoundary(
      "orchestration_invariant_failed",
      requirement === "always"
        ? "Cursor reviewer sandbox substrate (bubblewrap) is unavailable"
        : "production provider sandbox substrate (bubblewrap) is unavailable",
    );
  }

  const wrapped = buildBubblewrapArgv(options.plan, invocation);
  return {
    ...invocation,
    executable: wrapped.executable,
    args: wrapped.args,
  };
}
