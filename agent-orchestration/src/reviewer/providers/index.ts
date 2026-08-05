import type { ReviewerBackend } from "../config.js";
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

export function createReviewerProvider(
  backend: ReviewerBackend,
): ReviewerProvider {
  if (backend === "codex") {
    return new CodexReviewerProvider();
  }
  if (backend === "cursor") {
    return new CursorReviewerProvider();
  }
  failBoundary(
    "orchestration_invariant_failed",
    "unsupported reviewer backend",
  );
}
