import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { AuthorizationDigest, EvidenceSetDigest } from "../contracts/digests.js";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import type { ArtifactStore } from "../storage/filesystem-artifact-store.js";
import { sha256HexDigest } from "../validate/hash.js";

/**
 * Logical reviewer artifact identity — changed implementation/evidence/
 * authorization/render attempt must not collide with a prior review artifact.
 */
export function reviewerLogicalArtifactIdentity(input: {
  logicalReviewAttempt: number;
  implementationReportDigest: string;
  evidenceSetDigest: EvidenceSetDigest;
  authorizationDigest: AuthorizationDigest;
  renderAttempt: number;
}): string {
  const keyMaterial = [
    "reviewer-result",
    String(input.logicalReviewAttempt),
    input.implementationReportDigest,
    input.evidenceSetDigest,
    input.authorizationDigest,
    "render",
    String(input.renderAttempt),
  ].join("\0");
  const digest = sha256HexDigest(new TextEncoder().encode(keyMaterial));
  return `reviewer:result:${digest.slice("sha256:".length)}`;
}

export function publishReviewResultArtifact(input: {
  artifactStore: ArtifactStore;
  executionScopeKey: ExecutionScopeKey;
  logicalReviewAttempt: number;
  implementationReportDigest: string;
  evidenceSetDigest: EvidenceSetDigest;
  authorizationDigest: AuthorizationDigest;
  renderAttempt: number;
  reviewResultBytes: Uint8Array;
}): ArtifactBinding {
  const logicalIdentity = reviewerLogicalArtifactIdentity({
    logicalReviewAttempt: input.logicalReviewAttempt,
    implementationReportDigest: input.implementationReportDigest,
    evidenceSetDigest: input.evidenceSetDigest,
    authorizationDigest: input.authorizationDigest,
    renderAttempt: input.renderAttempt,
  });
  return input.artifactStore.publish({
    executionScopeKey: input.executionScopeKey,
    logicalIdentity,
    bytes: input.reviewResultBytes,
  });
}
