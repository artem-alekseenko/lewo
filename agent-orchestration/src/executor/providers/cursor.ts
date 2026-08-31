import type { AgentExecutor, BuildInvocationInput, ProviderInvocation } from "./types.js";
import { buildChildEnvironment } from "./types.js";
import { failBoundary } from "../../storage/errors.js";

/**
 * Cursor Agent CLI adapter (discovered: `agent` 2026.07.23-e383d2b).
 *
 * Non-interactive invocation:
 *   agent --print --output-format text --trust --force [--model MODEL]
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
    const args: string[] = [
      "--print",
      "--output-format",
      "text",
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
