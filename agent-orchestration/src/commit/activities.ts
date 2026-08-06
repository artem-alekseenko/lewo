import type { CommitAcceptedRevisionInput, CommitTaskResult } from "../contracts/commit.js";
import { decodeCommitAcceptedRevisionInput } from "../decode/commit.js";
import { rethrowKnownBoundaryAsNonRetryable } from "../runtime/activity-failure.js";
import { requireTrustedCommitActivityScope } from "./activity-context.js";
import type { CommitService } from "./service.js";

export interface CommitActivities {
  commitAcceptedRevision: (input: unknown) => Promise<CommitTaskResult>;
}

export function createCommitActivities(service: CommitService): CommitActivities {
  return {
    async commitAcceptedRevision(input: unknown): Promise<CommitTaskResult> {
      try {
        const decoded: CommitAcceptedRevisionInput =
          decodeCommitAcceptedRevisionInput(input);
        requireTrustedCommitActivityScope({
          sourceWorkflowId: decoded.sourceWorkflowId,
          sourceFirstExecutionRunId: decoded.sourceFirstExecutionRunId,
          readyForCommit: decoded.readyForCommit,
          configuredRepositoryKey:
            service.config.capabilities.repository.repositoryKey,
        });
        return service.commitAcceptedRevision(decoded);
      } catch (error) {
        rethrowKnownBoundaryAsNonRetryable(error);
      }
    },
  };
}
