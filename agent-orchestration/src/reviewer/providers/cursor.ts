import { failBoundary } from "../../storage/errors.js";
import type {
  BuildReviewerInvocationInput,
  ReviewerProvider,
  ReviewerProviderInvocation,
} from "./types.js";
import { buildChildEnvironment } from "./types.js";

const REVIEWER_FORBIDDEN_CURSOR_FLAGS = [
  "--force",
  "--yolo",
  "--auto-review",
  "--approve-mcps",
  "--sandbox",
  "--add-dir",
  "--plugin-dir",
  "--worktree",
  "--plan",
] as const;

/**
 * Cursor Agent CLI reviewer adapter (TA029).
 *
 * Non-interactive review argv:
 *   agent --print --output-format stream-json --mode ask --trust
 *         --model <catalog-id> --workspace <reviewer-view> -- <prompt>
 *
 * Catalog-proven Grok 4.6 high pin: `--model cursor-grok-4.6-high`.
 * Logical profile remains model=grok-4.6 reasoningEffort=high.
 *
 * `--mode ask` is documented read-only exploration. It is NOT equivalent to
 * the sealed reviewer readable-root policy. `--print` is powerful automation.
 * `--workspace` selects the project root, not a security sandbox. `--trust`
 * is workspace-trust handling, not filesystem confinement.
 *
 * Filesystem security is the LEWO bubblewrap reviewer sandbox (required in
 * development too). Ask-mode / help-text / absence of --force are
 * defense-in-depth only.
 *
 * Does NOT pass --force/--yolo. Does NOT enable web/browser/MCP.
 */
export class CursorReviewerProvider implements ReviewerProvider {
  readonly backend = "cursor" as const;

  buildInvocation(
    input: BuildReviewerInvocationInput,
  ): ReviewerProviderInvocation {
    if (input.instruction.length === 0) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer instruction must be non-empty",
      );
    }
    const invocationModel = resolveCursorReviewerInvocationModel(input.config);
    if (input.config.cursorCliProtocol === "grok") {
      const effort = input.config.reasoningEffort;
      if (!effort) {
        failBoundary("orchestration_invariant_failed", "Grok reviewer requires a pinned effort");
      }
      const args = ["--single", input.instruction, "--output-format", "stream-json",
        "--model", invocationModel, "--reasoning-effort", effort,
        "--cwd", input.snapshotAbsPath, "--permission-mode", "dontAsk",
        "--tools", "read_file,list_dir", "--deny", "MCPTool",
        "--no-memory", "--no-subagents", "--disable-web-search"];
      return { backend: "cursor", executable: input.config.cursorAgentExecutable,
        args, cwd: input.snapshotAbsPath, env: buildChildEnvironment(input.parentEnv),
        outputLastMessagePath: input.outputLastMessagePath };
    }
    const args: string[] = [
      "--print",
      "--output-format",
      "stream-json",
      "--mode",
      "ask",
      "--trust",
      "--model",
      invocationModel,
      "--workspace",
      input.snapshotAbsPath,
      "--",
      input.instruction,
    ];
    assertCursorReviewerArgsReadOnly(args);

    return {
      backend: "cursor",
      executable: input.config.cursorAgentExecutable,
      args,
      cwd: input.snapshotAbsPath,
      env: buildChildEnvironment(input.parentEnv),
      outputLastMessagePath: input.outputLastMessagePath,
    };
  }
}

function resolveCursorReviewerInvocationModel(config: {
  cursorModel?: string | undefined;
  cursorInvocationModel?: string | undefined;
}): string {
  const invocation = config.cursorInvocationModel?.trim();
  if (invocation !== undefined && invocation.length > 0) {
    return invocation;
  }
  const logical = config.cursorModel?.trim();
  if (logical === undefined || logical.length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Cursor invocation requires an explicit catalog model pin",
    );
  }
  failBoundary(
    "orchestration_invariant_failed",
    "reviewer Cursor logical model is set but catalog invocation model is missing; refuse default-effort",
  );
}

export function assertCursorReviewerArgsReadOnly(args: readonly string[]): void {
  for (const flag of REVIEWER_FORBIDDEN_CURSOR_FLAGS) {
    if (args.includes(flag)) {
      failBoundary(
        "orchestration_invariant_failed",
        `reviewer Cursor invocation must not include ${flag}`,
      );
    }
  }
  const modeIdx = args.indexOf("--mode");
  if (modeIdx < 0 || args[modeIdx + 1] !== "ask") {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Cursor invocation must use --mode ask",
    );
  }
  if (!args.includes("--print")) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Cursor invocation must be non-interactive --print",
    );
  }
  const modelIdx = args.indexOf("--model");
  if (modelIdx < 0 || (args[modelIdx + 1] ?? "").trim().length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Cursor invocation must pin --model",
    );
  }
}
