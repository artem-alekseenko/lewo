import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import { deriveExecutionScopeKey } from "./execution-scope.js";

/**
 * Stable publication LocalIdempotencyStore scope for a RemotePublicationWorkflow.
 *
 * Uses a fixed logical namespace (not Temporal namespace) so Activity storage
 * identity is bound to the canonical publication workflow ID alone.
 */
export function derivePublicationExecutionScopeKey(
  publicationWorkflowId: string,
): ExecutionScopeKey {
  return deriveExecutionScopeKey({
    namespace: "lewo-publication",
    workflowId: publicationWorkflowId,
    requestCorrelationId: "remote-publication/1",
  });
}

/**
 * Publication Activity idempotency key — begins with publication scope and
 * incorporates immutable publication identity (source campaign + revision + mode).
 */
export function publicationActivityKey(input: {
  executionScopeKey: ExecutionScopeKey;
  sourceDevelopmentRunWorkflowId: string;
  publicationRevision: string;
  publicationMode: string;
}): string {
  return (
    `${input.executionScopeKey}:publication:` +
    `${input.sourceDevelopmentRunWorkflowId}:` +
    `${input.publicationRevision}:${input.publicationMode}`
  );
}
