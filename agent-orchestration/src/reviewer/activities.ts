import { CancelledFailure, Context } from "@temporalio/activity";
import type { ReviewCandidateEnvelope } from "../contracts/review.js";
import { DecodeError } from "../decode/errors.js";
import { decodeRunReviewerInput } from "../decode/reviewer-activity.js";
import { rethrowKnownBoundaryAsNonRetryable } from "../runtime/activity-failure.js";
import { failBoundary } from "../storage/errors.js";
import { requireTrustedActivityScope } from "../workspace/activity-context.js";
import type { ReviewerService } from "./service.js";

function decodeActivityInputOrFail<T>(fn: () => T): T {
  try {
    return fn();
  } catch (error) {
    if (error instanceof DecodeError) {
      failBoundary(
        "orchestration_invariant_failed",
        "malformed Activity input",
      );
    }
    throw error;
  }
}

/**
 * Production Temporal Activities for agent-reviewer.
 * Registers only TA010 reviewer-owned Activities.
 */
export function createReviewerActivities(service: ReviewerService): {
  runReviewer: (input: unknown) => Promise<ReviewCandidateEnvelope>;
} {
  return {
    async runReviewer(input: unknown): Promise<ReviewCandidateEnvelope> {
      const decoded = decodeActivityInputOrFail(() =>
        decodeRunReviewerInput(input),
      );
      const trusted = requireTrustedActivityScope({
        requestCorrelationId: decoded.requestCorrelationId,
        claimedExecutionScopeKey: decoded.executionScopeKey,
      });

      const ctx = Context.current();
      try {
        return await service.runReviewer(decoded, {
          trustedExecutionScopeKey: trusted.executionScopeKey,
          cancellationSignal: ctx.cancellationSignal,
          onHeartbeat: (details) => {
            ctx.heartbeat(details);
          },
        });
      } catch (error) {
        if (error instanceof CancelledFailure) {
          throw error;
        }
        rethrowKnownBoundaryAsNonRetryable(error);
      }
    },
  };
}

export type ReviewerActivities = ReturnType<typeof createReviewerActivities>;
