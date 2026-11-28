import type { AgentExecutor, BuildInvocationInput, ProviderInvocation } from "./types.js";
import { buildChildEnvironment } from "./types.js";
import { failBoundary } from "../../storage/errors.js";

/**
 * Codex CLI adapter (discovered: codex-cli 0.146.0).
 *
 * Non-interactive invocation:
 *   codex exec --json --color never --sandbox workspace-write [-m MODEL] -C <workspace> -- <prompt>
 *
 * `-C` tells Codex its working root; spawn `cwd` is the same owned worktree.
 * Prompt is a single argv element (not a shell string).
 */
export class CodexAgentExecutor implements AgentExecutor {
  readonly backend = "codex" as const;

  buildInvocation(input: BuildInvocationInput): ProviderInvocation {
    if (input.instruction.length === 0) {
      failBoundary(
        "orchestration_invariant_failed",
        "executor instruction must be non-empty",
      );
    }
    const args: string[] = [
      "exec",
      "--json",
      "--color",
      "never",
      "--sandbox",
      "workspace-write",
    ];
    if (input.config.codexModel !== undefined) {
      args.push("-m", input.config.codexModel);
    }
    if (input.config.reasoningEffort !== undefined) {
      args.push(
        "-c",
        `model_reasoning_effort=${JSON.stringify(input.config.reasoningEffort)}`,
      );
    }
    args.push("-C", input.workspaceAbsPath);
    // `--` ensures prompt text cannot be parsed as flags.
    args.push("--", input.instruction);

    return {
      backend: "codex",
      executable: input.config.codexExecutable,
      args,
      cwd: input.workspaceAbsPath,
      env: buildChildEnvironment(input.parentEnv),
    };
  }
}
