/**
 * Canonical RemotePublicationWorkflow ID (TA018).
 *
 * `lewo:publication:v1:<repositoryKey>:<planDigestHex>:<publicationRevision>:<mode>`
 *
 * Binds source repository, plan digest, exact final committed revision, and
 * publication mode. Does not use Temporal Run ID as domain authority.
 */

import { SHA256_DIGEST_PATTERN } from "../contracts/digests.js";
import type { TaskPlanDigest } from "../contracts/digests.js";
import type { PublicationMode } from "../contracts/publication.js";
import { PUBLICATION_MODES } from "../contracts/publication.js";
import { assertValidRepositoryKey } from "./keys.js";
import { planDigestHex } from "./development-run-workflow-id.js";

export const REMOTE_PUBLICATION_WORKFLOW_ID_PREFIX = "lewo:publication:v1:";

const TREE_REVISION_PATTERN = /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/;
const PUBLICATION_MODE_SET = new Set<string>(PUBLICATION_MODES);

export function buildRemotePublicationWorkflowId(input: {
  sourceRepositoryKey: string;
  planDigest: TaskPlanDigest | string;
  publicationRevision: string;
  publicationMode: PublicationMode;
}): string {
  assertValidRepositoryKey(input.sourceRepositoryKey);
  if (
    typeof input.planDigest !== "string" ||
    !SHA256_DIGEST_PATTERN.test(input.planDigest)
  ) {
    throw new Error(
      "orchestration_invariant_failed: planDigest failed digest grammar",
    );
  }
  if (!TREE_REVISION_PATTERN.test(input.publicationRevision)) {
    throw new Error(
      "orchestration_invariant_failed: publicationRevision failed TreeRevision grammar",
    );
  }
  if (!PUBLICATION_MODE_SET.has(input.publicationMode)) {
    throw new Error(
      "orchestration_invariant_failed: publicationMode unknown",
    );
  }
  const hex = planDigestHex(input.planDigest);
  return (
    `${REMOTE_PUBLICATION_WORKFLOW_ID_PREFIX}` +
    `${input.sourceRepositoryKey}:${hex}:` +
    `${input.publicationRevision}:${input.publicationMode}`
  );
}

export function assertRemotePublicationWorkflowIdMatches(
  workflowId: string,
  input: {
    sourceRepositoryKey: string;
    planDigest: TaskPlanDigest | string;
    publicationRevision: string;
    publicationMode: PublicationMode;
  },
): void {
  const expected = buildRemotePublicationWorkflowId(input);
  if (workflowId !== expected) {
    throw new Error(
      "orchestration_invariant_failed: RemotePublication workflowId mismatch",
    );
  }
}
