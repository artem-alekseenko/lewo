import {
  ApplicationFailure,
  CancellationScope,
  proxyActivities,
  workflowInfo,
} from "@temporalio/workflow";
import type { CommitActivities } from "../commit/activities.js";
import type { CommitTaskResult } from "../contracts/commit.js";
import { decodeCommitTaskInput } from "../decode/commit.js";
import { commitAcceptedRevisionActivityOptions } from "../runtime/commit-activity-options.js";

const commit = proxyActivities<CommitActivities>(
  commitAcceptedRevisionActivityOptions(),
);

/**
 * Explicit trusted commit Workflow. Does not host filesystem/Git authority.
 * Irreversible settlement runs in a non-cancellable scope so admin cancellation
 * cannot report "cancelled" while silently leaving the ref changed.
 *
 * No requestCancellation Signal — commit is a short irreversible operation.
 *
 * Raw Temporal input is decoded at the Workflow boundary before any Activity
 * scheduling (never trust TypeScript typing at the payload boundary).
 *
 * CommitTaskWorkflow execution freezes semantic commit authority through
 * LocalIdempotencyStore canonical authority binding. Worker configuration drift
 * during the same commit execution cannot silently change target ref or commit
 * identity.
 */
export async function CommitTaskWorkflow(
  rawInput: unknown,
): Promise<CommitTaskResult> {
  let input;
  try {
    input = decodeCommitTaskInput(rawInput);
  } catch (error) {
    const message =
      error instanceof Error ? error.message : "CommitTaskInput decode failed";
    throw ApplicationFailure.nonRetryable(
      message,
      "orchestration_invariant_failed",
    );
  }

  const startTime = workflowInfo().startTime;
  const commitTimestampUnixSeconds = Math.floor(startTime.getTime() / 1000);

  return await CancellationScope.nonCancellable(async () =>
    commit.commitAcceptedRevision({
      sourceWorkflowId: input.sourceWorkflowId,
      sourceFirstExecutionRunId: input.sourceFirstExecutionRunId,
      readyForCommit: input.readyForCommit,
      commitTimestampUnixSeconds,
    }),
  );
}
