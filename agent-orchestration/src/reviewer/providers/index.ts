import type { ReviewerBackend } from "../config.js";
import { ClaudeReviewerProvider } from "./claude.js";
import { CodexReviewerProvider } from "./codex.js";
import { CursorReviewerProvider } from "./cursor.js";
import type { ReviewerProvider } from "./types.js";
import { failBoundary } from "../../storage/errors.js";

export type {
  BuildReviewerInvocationInput,
  ReviewerProvider,
  ReviewerProviderInvocation,
} from "./types.js";
export { CodexReviewerProvider } from "./codex.js";
export { CursorReviewerProvider } from "./cursor.js";
export {
  assertClaudeReviewerArgsReadOnly,
  ClaudeReviewerProvider,
  CLAUDE_REVIEWER_DISALLOWED_TOOLS,
  CLAUDE_REVIEWER_TOOLS,
} from "./claude.js";

export function createReviewerProvider(
  backend: ReviewerBackend,
): ReviewerProvider {
  if (backend === "codex") {
    return new CodexReviewerProvider();
  }
  if (backend === "cursor") {
    return new CursorReviewerProvider();
  }
  if (backend === "claude") {
    return new ClaudeReviewerProvider();
  }
  failBoundary(
    "orchestration_invariant_failed",
    "unsupported reviewer backend",
  );
}
