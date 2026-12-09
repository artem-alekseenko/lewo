import type { AgentExecutor, BuildInvocationInput, ProviderInvocation } from "./types.js";
import { buildChildEnvironment } from "./types.js";
import { failBoundary } from "../../storage/errors.js";

/**
 * Cursor Agent CLI adapter (discovered: `agent` 2026.07.23-e383d2b).
 *
 * Non-interactive invocation:
 *   agent --print --output-format json --trust --force [--model MODEL]
 *         --workspace <workspace> -- <prompt>
 *
 * The IDE `cursor` binary is not used for agent execution.
 * Prompt is a single argv element after `--`.
 */
export class CursorAgentExecutor implements AgentExecutor {
  readonly backend = "cursor" as const;

  buildInvocation(input: BuildInvocationInput): ProviderInvocation {
    if (input.instruction.length === 0) {
      failBoundary(
        "orchestration_invariant_failed",
        "executor instruction must be non-empty",
      );
    }
    if (input.config.cursorCliProtocol === "grok") {
      const model = input.config.cursorInvocationModel;
      const effort = input.config.reasoningEffort;
      if (!model || !effort) {
        failBoundary("orchestration_invariant_failed", "Grok executor requires a pinned model and effort");
      }
      return {
        backend: "cursor",
        executable: input.config.cursorAgentExecutable,
        args: ["--single", input.instruction, "--output-format", "json", "--model", model,
          "--reasoning-effort", effort, "--cwd", input.workspaceAbsPath, "--always-approve", "--no-subagents"],
        cwd: input.workspaceAbsPath,
        env: buildChildEnvironment(input.parentEnv),
      };
    }
    const args: string[] = [
      "--print",
      "--output-format",
      "json",
      "--trust",
      "--force",
    ];
    const cursorModel =
      input.config.cursorInvocationModel ?? input.config.cursorModel;
    if (cursorModel !== undefined) {
      args.push("--model", cursorModel);
    }
    args.push("--workspace", input.workspaceAbsPath);
    args.push("--", input.instruction);

    return {
      backend: "cursor",
      executable: input.config.cursorAgentExecutable,
      args,
      cwd: input.workspaceAbsPath,
      env: buildChildEnvironment(input.parentEnv),
    };
  }
}
