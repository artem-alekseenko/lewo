import { failBoundary } from "../../storage/errors.js";
import type {
  BuildReviewerInvocationInput,
  ReviewerProvider,
  ReviewerProviderInvocation,
} from "./types.js";

/**
 * Cursor Agent CLI reviewer adapter.
 *
 * TA010 production-disables Cursor: combining non-interactive `--print`
 * (documented full tool/write access) with `--mode ask` does not prove an
 * exact workspace-only readable-root filesystem policy.
 *
 * {@link buildInvocation} always fails closed so a misconfigured Worker cannot
 * silently launch a weaker boundary.
 */
export class CursorReviewerProvider implements ReviewerProvider {
  readonly backend = "cursor" as const;

  buildInvocation(
    _input: BuildReviewerInvocationInput,
  ): ReviewerProviderInvocation {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Cursor backend is production-disabled for TA010: exact workspace-only filesystem read policy cannot be proven under non-interactive Ask mode",
    );
  }
}
