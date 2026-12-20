import type { AgentExecutor, BuildInvocationInput, ProviderInvocation } from "./types.js";
import { buildChildEnvironment } from "./types.js";
import { failBoundary } from "../../storage/errors.js";
import { isBubblewrapAvailable } from "../../runtime/provider-sandbox.js";

/**
 * Claude Code sandbox settings for the executor, passed with `--settings`.
 *
 * `enabled` runs every Bash command inside Claude Code's OS sandbox
 * (bubblewrap + socat on Linux): the filesystem is read-only except the
 * working directory, and network hosts are blocked. `failIfUnavailable`
 * makes a missing sandbox backend an error instead of running the shell
 * unconfined. `allowUnsandboxedCommands: false` removes the model's escape
 * hatch (`dangerouslyDisableSandbox`). `autoAllowBashIfSandboxed` lets
 * sandboxed commands run without a permission prompt.
 */
export const CLAUDE_EXECUTOR_SANDBOX_SETTINGS = {
  sandbox: {
    enabled: true,
    failIfUnavailable: true,
    autoAllowBashIfSandboxed: true,
    allowUnsandboxedCommands: false,
  },
} as const;

/** Tool settings for a child whose sandbox has no network access. */
export const CLAUDE_EXECUTOR_OFFLINE_ENV = { CARGO_NET_OFFLINE: "true" } as const;

export const CLAUDE_EXECUTOR_DISALLOWED_TOOLS = "WebFetch,WebSearch";

/** Linux programs Claude Code's sandbox needs (`failIfUnavailable` aborts without them). */
export const CLAUDE_SANDBOX_DEPENDENCIES = ["bwrap", "socat"] as const;

/**
 * Executor Worker startup check: refuse to accept tasks when the Claude
 * sandbox cannot start, instead of failing every task at run time.
 */
export function assertClaudeExecutorSandboxDependencies(
  isOnPath: (executable: string) => boolean = isBubblewrapAvailable,
): void {
  const missing = CLAUDE_SANDBOX_DEPENDENCIES.filter((dep) => !isOnPath(dep));
  if (missing.length > 0) {
    failBoundary(
      "orchestration_invariant_failed",
      `Claude executor sandbox requires ${missing.join(" and ")} on PATH (install: sudo apt install bubblewrap socat)`,
    );
  }
}

/**
 * Claude Code CLI executor adapter (discovered: claude 2.1.353).
 *
 * Non-interactive invocation, run with cwd = the owned task worktree:
 *   claude -p --output-format json --model <pin> --effort <effort>
 *     --permission-mode acceptEdits --permission-prompts none
 *     --setting-sources project --strict-mcp-config --no-session-persistence
 *     --disallowedTools WebFetch,WebSearch
 *     --settings <CLAUDE_EXECUTOR_SANDBOX_SETTINGS> -- <prompt>
 *
 * Permission choice:
 * - `acceptEdits` auto-approves Edit/Write only inside the working
 *   directory (the worktree). Edits elsewhere need approval.
 * - `--permission-prompts none` denies anything that would prompt, so a
 *   headless run never waits for a person and never gains extra authority.
 * - Bash runs only inside Claude Code's sandbox (see settings above), so
 *   shell writes are confined to the worktree as well. This is the
 *   equivalent of `codex exec --sandbox workspace-write`. Unlike Cursor's
 *   `--force`, `bypassPermissions` is never used.
 * - Web tools are denied; user-level settings, plugins and MCP servers are
 *   not loaded (`--setting-sources project`, `--strict-mcp-config`).
 *
 * Auth comes from the Claude config directory found via HOME (subscription
 * login) or from ANTHROPIC_API_KEY / CLAUDE_CODE_OAUTH_TOKEN when set. The
 * CLI refreshes the login in place under its own lock, so the config
 * directory is used directly and never copied.
 *
 * The prompt is one argv element after `--`.
 *
 * The sandbox blocks every network host, so the child gets
 * `CARGO_NET_OFFLINE=true`: Cargo resolves from the registry cache the
 * trusted worker warmed, instead of failing on an index update.
 */
export class ClaudeAgentExecutor implements AgentExecutor {
  readonly backend = "claude" as const;

  buildInvocation(input: BuildInvocationInput): ProviderInvocation {
    if (input.instruction.length === 0) {
      failBoundary(
        "orchestration_invariant_failed",
        "executor instruction must be non-empty",
      );
    }
    const model = input.config.claudeInvocationModel;
    const effort = input.config.reasoningEffort;
    if (model === undefined || effort === undefined) {
      failBoundary(
        "orchestration_invariant_failed",
        "Claude executor requires a proven model pin and reasoning effort",
      );
    }
    if (input.config.claudeModel !== model) {
      failBoundary(
        "orchestration_invariant_failed",
        "Claude executor invocation pin differs from the profile model",
      );
    }
    const args: string[] = [
      "-p",
      "--output-format",
      "json",
      "--model",
      model,
      "--effort",
      effort,
      "--permission-mode",
      "acceptEdits",
      "--permission-prompts",
      "none",
      "--setting-sources",
      "project",
      "--strict-mcp-config",
      "--no-session-persistence",
      "--disallowedTools",
      CLAUDE_EXECUTOR_DISALLOWED_TOOLS,
      "--settings",
      JSON.stringify(CLAUDE_EXECUTOR_SANDBOX_SETTINGS),
      "--",
      input.instruction,
    ];

    return {
      backend: "claude",
      executable: input.config.claudeExecutable,
      args,
      cwd: input.workspaceAbsPath,
      env: { ...buildChildEnvironment(input.parentEnv), ...CLAUDE_EXECUTOR_OFFLINE_ENV },
    };
  }
}
