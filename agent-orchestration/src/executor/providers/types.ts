import type { ExecutorBackend } from "../../contracts/executor.js";
import type { ExecutorRuntimeConfig } from "../config.js";

/**
 * argv-style provider invocation — never a shell command string.
 */
export interface ProviderInvocation {
  backend: ExecutorBackend;
  executable: string;
  args: readonly string[];
  cwd: string;
  /**
   * Filtered child environment. Must not be serialized into Activity results
   * or evidence artifacts.
   */
  env: NodeJS.ProcessEnv;
}

export interface BuildInvocationInput {
  workspaceAbsPath: string;
  instruction: string;
  config: ExecutorRuntimeConfig;
  /** Parent env used only to copy allowlisted CLI-necessary variables. */
  parentEnv: NodeJS.ProcessEnv;
}

export type { BuildInvocationInput as AgentBuildInvocationInput };

/**
 * Minimal executor abstraction: exactly codex | cursor | claude.
 * No plugin registry, capability negotiation, or fallback graph.
 */
export interface AgentExecutor {
  readonly backend: ExecutorBackend;
  buildInvocation(input: BuildInvocationInput): ProviderInvocation;
}

/** Environment keys the child may inherit for normal CLI auth/operation. */
export const CHILD_ENV_ALLOWLIST = [
  "PATH",
  "HOME",
  "USER",
  "LOGNAME",
  "LANG",
  "LC_ALL",
  "LC_CTYPE",
  "TERM",
  "TMPDIR",
  "TMP",
  "TEMP",
  "XDG_CACHE_HOME",
  "XDG_CONFIG_HOME",
  "XDG_DATA_HOME",
  "XDG_RUNTIME_DIR",
  // Codex auth / home
  "CODEX_HOME",
  "CODEX_API_KEY",
  "OPENAI_API_KEY",
  // Cursor Agent auth
  "CURSOR_API_KEY",
  "CURSOR_API_ENDPOINT",
  "NO_OPEN_BROWSER",
  // Claude Code CLI auth. Unset by default: the subscription login lives in
  // the Claude config directory (`~/.claude`) and is read via HOME.
  "ANTHROPIC_API_KEY",
  "CLAUDE_CODE_OAUTH_TOKEN",
  "CLAUDE_CONFIG_DIR",
] as const;

export function buildChildEnvironment(
  parentEnv: NodeJS.ProcessEnv,
): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {
    // Force non-interactive defaults.
    CI: "1",
    NO_COLOR: "1",
  };
  for (const key of CHILD_ENV_ALLOWLIST) {
    const value = parentEnv[key];
    if (typeof value === "string" && value.length > 0) {
      env[key] = value;
    }
  }
  return env;
}
