import type { TaskPlanDigest } from "../contracts/digests.js";
import type { TreeRevision } from "../contracts/identifiers.js";
import { PUBLICATION_PR_METADATA_POLICY_VERSION } from "./publication-authority.js";

/**
 * Deterministic trusted PR title/body (TA018).
 *
 * Contains only stable audit-safe identifiers. Never includes LLM prose,
 * local paths, credentials, reports, or Temporal internals.
 */
export function buildPublicationPullRequestMetadata(input: {
  planDigest: TaskPlanDigest;
  sourceDevelopmentRunWorkflowId: string;
  publicationRevision: TreeRevision;
}): { title: string; body: string } {
  const shortDigest = input.planDigest.slice("sha256:".length, "sha256:".length + 12);
  const title = `lewo: publish ${shortDigest} @ ${input.publicationRevision.slice(0, 12)}`;
  const body = [
    `policy: ${PUBLICATION_PR_METADATA_POLICY_VERSION}`,
    `planDigest: ${input.planDigest}`,
    `sourceDevelopmentRunWorkflowId: ${input.sourceDevelopmentRunWorkflowId}`,
    `publicationRevision: ${input.publicationRevision}`,
  ].join("\n");
  return { title, body };
}
