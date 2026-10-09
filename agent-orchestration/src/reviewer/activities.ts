import {
  ApplicationFailure,
  CancelledFailure,
  Context,
} from "@temporalio/activity";
import type { ReviewCandidateEnvelope } from "../contracts/review.js";
import { DecodeError } from "../decode/errors.js";
import { decodeRunReviewerInput } from "../decode/reviewer-activity.js";
import { rethrowKnownBoundaryAsNonRetryable } from "../runtime/activity-failure.js";
import { failBoundary } from "../storage/errors.js";
import { requireTrustedActivityScope } from "../workspace/activity-context.js";
import { ReviewerAttemptInterruptedError } from "./attempt-journal.js";
import type { ReviewerService } from "./service.js";

const REVIEWER_ACTIVITY_HEARTBEAT_INTERVAL_MS = 5_000;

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
      // Keep the Temporal lease alive for the complete Activity, including
      // pre-model verification and post-process provenance publication. The
      // lower process heartbeat remains useful phase telemetry, but must not be
      // the sole liveness path for a long-running reviewer Activity.
      ctx.heartbeat({ phase: "reviewer_activity_running" });
      const heartbeatTimer = setInterval(() => {
        try {
          ctx.heartbeat({ phase: "reviewer_activity_running" });
        } catch {
          // Temporal surfaces heartbeat transport/conversion failures. The
          // immutable attempt claim still prevents an unsafe duplicate spawn.
        }
      }, REVIEWER_ACTIVITY_HEARTBEAT_INTERVAL_MS);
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
        if (error instanceof ReviewerAttemptInterruptedError) {
          throw ApplicationFailure.nonRetryable(
            error.message,
            "reviewer_attempt_interrupted",
          );
        }
        rethrowKnownBoundaryAsNonRetryable(error);
      } finally {
        clearInterval(heartbeatTimer);
      }
    },
  };
}

export type ReviewerActivities = ReturnType<typeof createReviewerActivities>;
