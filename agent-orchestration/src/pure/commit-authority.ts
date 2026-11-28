import type { CommitExecutionAuthorityV1 } from "../contracts/commit.js";
import { buildTrustedCommitMessage } from "./commit-message.js";

/**
 * Build trusted commit execution authority from Worker config + ReadyForCommit
 * identity fields. Message bytes are computed here so the same string is both
 * digested into idempotency and passed into `git commit-tree`.
 */
export function buildCommitExecutionAuthority(input: {
  repositoryKey: string;
  targetRef: string;
  authorName: string;
  authorEmail: string;
  committerName: string;
  committerEmail: string;
  taskKey: string;
  executionScopeKey: string;
  acceptedRevision: string;
  header?: string;
  /**
   * Optional precomputed / test-injected message. Production leaves unset so
   * `buildTrustedCommitMessage` is the sole message authority.
   */
  trustedCommitMessage?: string;
}): CommitExecutionAuthorityV1 {
  const trustedCommitMessage =
    input.trustedCommitMessage ??
    buildTrustedCommitMessage({
      taskKey: input.taskKey,
      executionScopeKey: input.executionScopeKey,
      acceptedRevision: input.acceptedRevision,
      ...(input.header === undefined ? {} : { header: input.header }),
    });
  return {
    schemaVersion: "commit-execution-authority/1",
    repositoryKey: input.repositoryKey,
    targetRef: input.targetRef,
    authorName: input.authorName,
    authorEmail: input.authorEmail,
    committerName: input.committerName,
    committerEmail: input.committerEmail,
    trustedCommitMessage,
  };
}
