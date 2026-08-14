import type {
  PublishRemoteRevisionInput,
  RemotePublicationExecutionAuthorityV1,
} from "../contracts/publication.js";
import type { ActivityInputDigest } from "../contracts/digests.js";
import { sha256ActivityInputDigest } from "./activity-input.js";

export function canonicalizeRemotePublicationExecutionAuthority(
  authority: RemotePublicationExecutionAuthorityV1,
): unknown {
  const base: Record<string, unknown> = {
    schemaVersion: authority.schemaVersion,
    sourceRepositoryKey: authority.sourceRepositoryKey,
    planDigest: authority.planDigest,
    sourceDevelopmentRunWorkflowId: authority.sourceDevelopmentRunWorkflowId,
    publicationRevision: authority.publicationRevision,
    publicationMode: authority.publicationMode,
    localRef: authority.localRef,
    remoteDestinationDigest: authority.remoteDestinationDigest,
    remoteRef: authority.remoteRef,
  };
  if (authority.publicationMode === "github_pr") {
    base.githubOwner = authority.githubOwner;
    base.githubRepo = authority.githubRepo;
    base.githubBaseRef = authority.githubBaseRef;
    base.githubApiProviderId = authority.githubApiProviderId;
    base.githubApiEndpointDigest = authority.githubApiEndpointDigest;
    base.prMetadataPolicyVersion = authority.prMetadataPolicyVersion;
  }
  return base;
}

function publishRemoteRevisionInputShape(
  input: PublishRemoteRevisionInput,
): unknown {
  const completed = input.developmentRunResult;
  return {
    schemaVersion: "activity-input/publish-remote-revision/1",
    sourceDevelopmentRunWorkflowId: input.sourceDevelopmentRunWorkflowId,
    publicationMode: input.publicationMode,
    developmentRunResult: {
      schemaVersion: completed.schemaVersion,
      outcome: completed.outcome,
      planDigest: completed.planDigest,
      sourceRepositoryKey: completed.sourceRepositoryKey,
      planSourceRevision: completed.planSourceRevision,
      sourcePlanLocator: completed.sourcePlanLocator,
      executionBaseRevision: completed.executionBaseRevision,
      completed: completed.completed.map((c) => ({
        planDigest: c.planDigest,
        taskKey: c.taskKey,
        definitionDigest: c.definitionDigest,
        acceptedRevision: c.acceptedRevision,
        committedRevision: c.committedRevision,
        sourceRunTaskWorkflowId: c.sourceRunTaskWorkflowId,
        sourceRunTaskFirstExecutionRunId: c.sourceRunTaskFirstExecutionRunId,
        commitWorkflowId: c.commitWorkflowId,
      })),
    },
  };
}

/**
 * Canonical publication Activity identity: publish input + trusted
 * RemotePublicationExecutionAuthorityV1 (no secrets).
 */
export function canonicalizePublishRemoteRevisionInvocation(input: {
  input: PublishRemoteRevisionInput;
  authority: RemotePublicationExecutionAuthorityV1;
}): string {
  return JSON.stringify({
    schemaVersion: "activity-input/publish-remote-revision-invocation/1",
    publishRemoteRevisionInput: publishRemoteRevisionInputShape(input.input),
    authority: canonicalizeRemotePublicationExecutionAuthority(input.authority),
  });
}

export function digestPublishRemoteRevisionInvocation(input: {
  input: PublishRemoteRevisionInput;
  authority: RemotePublicationExecutionAuthorityV1;
}): ActivityInputDigest {
  return sha256ActivityInputDigest(
    canonicalizePublishRemoteRevisionInvocation(input),
  );
}
