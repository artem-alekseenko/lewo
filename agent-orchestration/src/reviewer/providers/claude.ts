import { failBoundary } from "../../storage/errors.js";
import type {
  BuildReviewerInvocationInput,
  ReviewerProvider,
  ReviewerProviderInvocation,
} from "./types.js";
import { buildChildEnvironment } from "./types.js";

/** The only built-in tools the Claude reviewer may load. */
export const CLAUDE_REVIEWER_TOOLS = "Read,Glob,Grep";

/** Defense in depth: explicitly denied even though `--tools` omits them. */
export const CLAUDE_REVIEWER_DISALLOWED_TOOLS =
  "Bash,Edit,Write,NotebookEdit,WebFetch,WebSearch,Agent";

const REVIEWER_FORBIDDEN_CLAUDE_FLAGS = [
  "--dangerously-skip-permissions",
  "--allow-dangerously-skip-permissions",
  "--allowedTools",
  "--allowed-tools",
  "--add-dir",
  "--mcp-config",
  "--plugin-dir",
  "--plugin-url",
  "--settings",
  "--worktree",
  "-w",
  "--continue",
  "--resume",
  "--chrome",
] as const;

/**
 * Claude Code CLI reviewer adapter (discovered: claude 2.1.353).
 *
 *   claude -p --output-format json --model <pin> --effort <effort>
 *     --restricted --tools Read,Glob,Grep
 *     --disallowedTools Bash,Edit,Write,NotebookEdit,WebFetch,WebSearch,Agent
 *     --permission-mode dontAsk --permission-prompts none
 *     --strict-mcp-config --no-session-persistence --disable-slash-commands
 *     -- <prompt>
 *
 * Read-only by construction:
 * - `--tools Read,Glob,Grep` loads no write, shell, web or subagent tool.
 * - `--restricted` confines the file tools to the working directory (the
 *   sealed reviewer view), ignores user/project/local settings files and
 *   refuses bypassPermissions.
 * - `dontAsk` + `--permission-prompts none` deny anything not pre-approved
 *   without waiting for a person.
 * - No MCP servers, plugins, skills or session files.
 *
 * Verified live: reads outside the view and writes are denied. This plays
 * the role of Codex's sealed readable-root profile. There is no LEWO
 * bubblewrap layer in development: the CLI must reach the Claude config
 * directory to refresh the subscription login in place (it writes the
 * credentials file by atomic rename under a lock), and a copied or
 * read-only credential would rotate the owner's refresh token away.
 *
 * The final review is the `result` field of the JSON terminal object.
 */
export class ClaudeReviewerProvider implements ReviewerProvider {
  readonly backend = "claude" as const;

  buildInvocation(
    input: BuildReviewerInvocationInput,
  ): ReviewerProviderInvocation {
    if (input.instruction.length === 0) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer instruction must be non-empty",
      );
    }
    const model = input.config.claudeInvocationModel;
    const effort = input.config.reasoningEffort;
    if (model === undefined || effort === undefined) {
      failBoundary(
        "orchestration_invariant_failed",
        "Claude reviewer requires a proven model pin and reasoning effort",
      );
    }
    if (input.config.claudeModel !== model) {
      failBoundary(
        "orchestration_invariant_failed",
        "Claude reviewer invocation pin differs from the profile model",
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
      "--restricted",
      "--tools",
      CLAUDE_REVIEWER_TOOLS,
      "--disallowedTools",
      CLAUDE_REVIEWER_DISALLOWED_TOOLS,
      "--permission-mode",
      "dontAsk",
      "--permission-prompts",
      "none",
      "--strict-mcp-config",
      "--no-session-persistence",
      "--disable-slash-commands",
      "--",
      input.instruction,
    ];
    assertClaudeReviewerArgsReadOnly(args);

    return {
      backend: "claude",
      executable: input.config.claudeExecutable,
      args,
      cwd: input.snapshotAbsPath,
      env: buildChildEnvironment(input.parentEnv),
      outputLastMessagePath: input.outputLastMessagePath,
    };
  }
}

function flagValue(args: readonly string[], flag: string): string | undefined {
  const idx = args.indexOf(flag);
  return idx < 0 ? undefined : args[idx + 1];
}

/** Fail closed unless the argv is the exact read-only reviewer shape. */
export function assertClaudeReviewerArgsReadOnly(args: readonly string[]): void {
  const end = args.indexOf("--");
  const flags = end < 0 ? args : args.slice(0, end);
  for (const flag of REVIEWER_FORBIDDEN_CLAUDE_FLAGS) {
    if (flags.includes(flag)) {
      failBoundary(
        "orchestration_invariant_failed",
        `reviewer Claude invocation must not include ${flag}`,
      );
    }
  }
  if (!flags.includes("-p") && !flags.includes("--print")) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Claude invocation must be non-interactive -p",
    );
  }
  if (!flags.includes("--restricted")) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Claude invocation must use --restricted",
    );
  }
  if (flagValue(flags, "--tools") !== CLAUDE_REVIEWER_TOOLS) {
    failBoundary(
      "orchestration_invariant_failed",
      `reviewer Claude invocation must load only ${CLAUDE_REVIEWER_TOOLS}`,
    );
  }
  if (flagValue(flags, "--disallowedTools") !== CLAUDE_REVIEWER_DISALLOWED_TOOLS) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Claude invocation must deny write, shell, web and subagent tools",
    );
  }
  if (flagValue(flags, "--permission-mode") !== "dontAsk") {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Claude invocation must use --permission-mode dontAsk",
    );
  }
  if (flagValue(flags, "--permission-prompts") !== "none") {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Claude invocation must use --permission-prompts none",
    );
  }
  if (!flags.includes("--strict-mcp-config")) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Claude invocation must use --strict-mcp-config",
    );
  }
  const model = flagValue(flags, "--model");
  if (model === undefined || model.trim().length === 0 || model.startsWith("-")) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Claude invocation must pin --model",
    );
  }
}
