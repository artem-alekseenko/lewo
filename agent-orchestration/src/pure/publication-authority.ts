import { sha256 } from "@noble/hashes/sha2.js";
import type { TaskPlanDigest } from "../contracts/digests.js";
import type {
  PublicationMode,
  RemotePublicationExecutionAuthorityV1,
} from "../contracts/publication.js";
import type { TreeRevision } from "../contracts/identifiers.js";

function toHex(bytes: Uint8Array): string {
  let out = "";
  for (const b of bytes) {
    out += b.toString(16).padStart(2, "0");
  }
  return out;
}

/**
 * Credential-free remote destination identity bound into publication authority.
 * Digests the exact configured remote URL after credential-embedding rejection.
 */
export function digestRemoteDestinationUrl(remoteUrl: string): `sha256:${string}` {
  const digest = sha256(new TextEncoder().encode(`remote-destination/1\0${remoteUrl}`));
  return `sha256:${toHex(digest)}`;
}

/**
 * Credential-free GitHub API endpoint identity bound into publication authority.
 * Digests the exact API base URL used for bearer-token requests.
 */
export function digestGithubApiEndpoint(apiBaseUrl: string): `sha256:${string}` {
  const digest = sha256(
    new TextEncoder().encode(`github-api-endpoint/1\0${apiBaseUrl}`),
  );
  return `sha256:${toHex(digest)}`;
}

export const PUBLICATION_PR_METADATA_POLICY_VERSION =
  "publication-pr-metadata/1" as const;

/** Canonical public-GitHub REST API base URL (TA018 v1 production). */
export const CANONICAL_GITHUB_API_BASE_URL = "https://api.github.com" as const;

/**
 * Stable provider/API policy identifier for public GitHub REST.
 * No credentials; endpoint redirection is not a production env authority.
 */
export const GITHUB_API_PROVIDER_ID = "github.com/rest/2022-11-28" as const;

/**
 * Build trusted RemotePublicationExecutionAuthorityV1 from Worker config +
 * completed DevelopmentRun identity. Never accepts caller/LLM overrides.
 */
export function buildRemotePublicationExecutionAuthority(input: {
  sourceRepositoryKey: string;
  planDigest: TaskPlanDigest;
  sourceDevelopmentRunWorkflowId: string;
  publicationRevision: TreeRevision;
  publicationMode: PublicationMode;
  localRef: string;
  remoteUrl: string;
  remoteRef: string;
  githubOwner?: string;
  githubRepo?: string;
  githubBaseRef?: string;
  /** Exact API base URL used for GitHub HTTP (production: canonical). */
  githubApiBaseUrl?: string;
}): RemotePublicationExecutionAuthorityV1 {
  const base: RemotePublicationExecutionAuthorityV1 = {
    schemaVersion: "remote-publication-execution-authority/1",
    sourceRepositoryKey: input.sourceRepositoryKey,
    planDigest: input.planDigest,
    sourceDevelopmentRunWorkflowId: input.sourceDevelopmentRunWorkflowId,
    publicationRevision: input.publicationRevision,
    publicationMode: input.publicationMode,
    localRef: input.localRef,
    remoteDestinationDigest: digestRemoteDestinationUrl(input.remoteUrl),
    remoteRef: input.remoteRef,
  };

  if (input.publicationMode === "github_pr") {
    if (
      input.githubOwner === undefined ||
      input.githubRepo === undefined ||
      input.githubBaseRef === undefined ||
      input.githubApiBaseUrl === undefined
    ) {
      throw new Error(
        "orchestration_invariant_failed: github_pr authority missing GitHub identity",
      );
    }
    return {
      ...base,
      githubOwner: input.githubOwner,
      githubRepo: input.githubRepo,
      githubBaseRef: input.githubBaseRef,
      githubApiProviderId: GITHUB_API_PROVIDER_ID,
      githubApiEndpointDigest: digestGithubApiEndpoint(input.githubApiBaseUrl),
      prMetadataPolicyVersion: PUBLICATION_PR_METADATA_POLICY_VERSION,
    };
  }

  return base;
}
