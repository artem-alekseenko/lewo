import type { ExecutorBackend } from "../../contracts/executor.js";
import { failBoundary } from "../../storage/errors.js";
import { ClaudeAgentExecutor } from "./claude.js";
import { CodexAgentExecutor } from "./codex.js";
import { CursorAgentExecutor } from "./cursor.js";
import type { AgentExecutor } from "./types.js";

export type {
  AgentExecutor,
  BuildInvocationInput,
  ProviderInvocation,
} from "./types.js";
export { buildChildEnvironment, CHILD_ENV_ALLOWLIST } from "./types.js";
export { CodexAgentExecutor } from "./codex.js";
export { CursorAgentExecutor } from "./cursor.js";
export {
  assertClaudeExecutorSandboxDependencies,
  ClaudeAgentExecutor,
  CLAUDE_EXECUTOR_DISALLOWED_TOOLS,
  CLAUDE_EXECUTOR_SANDBOX_SETTINGS,
} from "./claude.js";

export function createAgentExecutor(backend: ExecutorBackend): AgentExecutor {
  switch (backend) {
    case "codex":
      return new CodexAgentExecutor();
    case "cursor":
      return new CursorAgentExecutor();
    case "claude":
      return new ClaudeAgentExecutor();
    default: {
      const _exhaustive: never = backend;
      void _exhaustive;
      failBoundary(
        "orchestration_invariant_failed",
        "unsupported executor backend",
      );
    }
  }
}
