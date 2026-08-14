import type { TaskPlanDigest } from "./digests.js";
import type { TreeRevision } from "./identifiers.js";
import type { DevelopmentRunCampaignCompletedResult } from "./development-run.js";

/**
 * Closed remote-publication failure classification (TA018).
 * Distinct from CommitFailureCode / DevelopmentRun failure kinds.
 */
export type PublicationFailureCode =
  | "publication_source_not_completed"
  | "publication_revision_mismatch"
  | "publication_local_ref_conflict"
  | "publication_remote_ref_conflict"
  | "publication_remote_state_ambiguous"
  | "publication_authentication_failed"
  | "publication_remote_unavailable"
  | "publication_pr_conflict"
  | "publication_pr_state_ambiguous"
  | "publication_failed_technical"
  | "orchestration_invariant_failed";

export const PUBLICATION_FAILURE_CODES: readonly PublicationFailureCode[] = [
  "publication_source_not_completed",
  "publication_revision_mismatch",
  "publication_local_ref_conflict",
  "publication_remote_ref_conflict",
  "publication_remote_state_ambiguous",
  "publication_authentication_failed",
  "publication_remote_unavailable",
  "publication_pr_conflict",
  "publication_pr_state_ambiguous",
  "publication_failed_technical",
  "orchestration_invariant_failed",
] as const;

export type PublicationMode = "push" | "github_pr";

export const PUBLICATION_MODES: readonly PublicationMode[] = [
  "push",
  "github_pr",
] as const;

export type PublicationDisposition = "created" | "recovered";

/**
 * Trusted Client → RemotePublicationWorkflow input.
 *
 * Operator supplies only the source DevelopmentRun Workflow identity.
 * Trusted Client loads/decodes the completed campaign result and derives
 * publicationMode from Worker-trusted publisher configuration.
 * Caller MUST NOT supply revision/remote/PR/credential overrides.
 */
export interface RemotePublicationInput {
  sourceDevelopmentRunWorkflowId: string;
  developmentRunResult: DevelopmentRunCampaignCompletedResult;
  publicationMode: PublicationMode;
}

/**
 * Workflow → publishRemoteRevision Activity input.
 * Identical trusted authority surface; Activity adds no caller overrides.
 */
export interface PublishRemoteRevisionInput {
  sourceDevelopmentRunWorkflowId: string;
  developmentRunResult: DevelopmentRunCampaignCompletedResult;
  publicationMode: PublicationMode;
}

/**
 * Trusted semantic publication authority frozen into the Activity idempotency
 * digest before any network mutation.
 *
 * Originates ONLY from publisher Worker configuration + completed DevelopmentRun
 * result. Never from CLI, LLM, or operator-supplied remote/PR/credential fields.
 * Raw secrets and absolute credential paths are intentionally omitted.
 */
export interface RemotePublicationExecutionAuthorityV1 {
  schemaVersion: "remote-publication-execution-authority/1";
  sourceRepositoryKey: string;
  planDigest: TaskPlanDigest;
  sourceDevelopmentRunWorkflowId: string;
  publicationRevision: TreeRevision;
  publicationMode: PublicationMode;
  localRef: string;
  /** Credential-free remote destination identity (sha256 of normalized URL). */
  remoteDestinationDigest: `sha256:${string}`;
  remoteRef: string;
  /** Present only for github_pr mode. */
  githubOwner?: string;
  githubRepo?: string;
  githubBaseRef?: string;
  /**
   * Stable public-GitHub REST provider/API policy id (github_pr only).
   * Credentials and arbitrary endpoint overrides are intentionally omitted.
   */
  githubApiProviderId?: "github.com/rest/2022-11-28";
  /**
   * Digest of the exact GitHub API base URL bound before any bearer-token
   * request (github_pr only). Config drift that changes the endpoint changes
   * this digest and fails closed before another mutation.
   */
  githubApiEndpointDigest?: `sha256:${string}`;
  /** Deterministic PR metadata policy version (github_pr only). */
  prMetadataPolicyVersion?: "publication-pr-metadata/1";
}

export interface PublishedPullRequest {
  provider: "github";
  number: number;
  url: string;
  headRef: string;
  baseRef: string;
  disposition: PublicationDisposition;
}

export interface PublishedResult {
  schemaVersion: "remote-publication-result/1";
  outcome: "published";
  sourceDevelopmentRunWorkflowId: string;
  planDigest: TaskPlanDigest;
  sourceRepositoryKey: string;
  publicationRevision: TreeRevision;
  publicationMode: PublicationMode;
  remoteRef: string;
  pushDisposition: PublicationDisposition;
  pullRequest?: PublishedPullRequest;
}

export interface PublicationFailedResult {
  schemaVersion: "remote-publication-result/1";
  outcome: "failed";
  publicationFailureCode: PublicationFailureCode;
  sourceDevelopmentRunWorkflowId: string;
  planDigest?: TaskPlanDigest;
  sourceRepositoryKey?: string;
  publicationRevision?: TreeRevision;
  publicationMode?: PublicationMode;
}

export type RemotePublicationResult = PublishedResult | PublicationFailedResult;
