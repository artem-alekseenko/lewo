import {
  ApplicationFailure,
  CancellationScope,
  proxyActivities,
  workflowInfo,
} from "@temporalio/workflow";
import type { PublicationActivities } from "../publication/activities.js";
import type { RemotePublicationResult } from "../contracts/publication.js";
import { decodeRemotePublicationInput } from "../decode/publication.js";
import { buildDevelopmentRunWorkflowId } from "../pure/development-run-workflow-id.js";
import { buildRemotePublicationWorkflowId } from "../pure/publication-workflow-id.js";
import { publishRemoteRevisionActivityOptions } from "../runtime/publication-activity-options.js";

const publication = proxyActivities<PublicationActivities>(
  publishRemoteRevisionActivityOptions(),
);

/**
 * Optional remote publication Workflow (TA018).
 *
 * Does not host filesystem/Git/GitHub authority. Irreversible external
 * settlement runs in a non-cancellable scope so cancellation cannot report
 * "cancelled" while a push/PR may already have occurred unresolved.
 *
 * Must NOT be started by DevelopmentRunWorkflow. Explicit operator Client only.
 */
export async function RemotePublicationWorkflow(
  rawInput: unknown,
): Promise<RemotePublicationResult> {
  let input;
  try {
    input = decodeRemotePublicationInput(rawInput);
  } catch (error) {
    const message =
      error instanceof Error
        ? error.message
        : "RemotePublicationInput decode failed";
    throw ApplicationFailure.nonRetryable(
      message,
      "orchestration_invariant_failed",
    );
  }

  const completed = input.developmentRunResult;
  const expectedId = buildRemotePublicationWorkflowId({
    sourceRepositoryKey: completed.sourceRepositoryKey,
    planDigest: completed.planDigest,
    publicationRevision: completed.executionBaseRevision,
    publicationMode: input.publicationMode,
  });
  if (workflowInfo().workflowId !== expectedId) {
    throw ApplicationFailure.nonRetryable(
      "RemotePublication workflowId mismatch versus completed DevelopmentRun identity",
      "orchestration_invariant_failed",
    );
  }

  let canonicalSourceId: string;
  try {
    canonicalSourceId = buildDevelopmentRunWorkflowId(
      completed.sourceRepositoryKey,
      completed.planDigest,
    );
  } catch {
    throw ApplicationFailure.nonRetryable(
      "cannot derive canonical DevelopmentRun Workflow ID",
      "publication_source_not_completed",
    );
  }
  if (input.sourceDevelopmentRunWorkflowId !== canonicalSourceId) {
    throw ApplicationFailure.nonRetryable(
      "sourceDevelopmentRunWorkflowId does not match canonical DevelopmentRun identity",
      "publication_source_not_completed",
    );
  }

  return await CancellationScope.nonCancellable(async () =>
    publication.publishRemoteRevision({
      sourceDevelopmentRunWorkflowId: input.sourceDevelopmentRunWorkflowId,
      developmentRunResult: input.developmentRunResult,
      publicationMode: input.publicationMode,
    }),
  );
}
