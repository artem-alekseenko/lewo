import type {
  CommitAcceptedRevisionInput,
  CommitExecutionAuthorityV1,
  CommitFailedResult,
  CommitTaskResult,
  CommittedResult,
  CheckoutSynchronizationOutcome,
  ProveCheckedOutTargetCoherentInput,
  CheckoutCoherenceProofResult,
} from "../contracts/commit.js";
import type { ReadyForCommitResult } from "../contracts/results.js";
import { digestCommitAcceptedRevisionInvocation } from "../canonical/activity-input.js";
import { decodeCommittedResult } from "../decode/commit.js";
import { DecodeError } from "../decode/errors.js";
import { commitActivityKey } from "../pure/activity-keys.js";
import { buildCommitExecutionAuthority } from "../pure/commit-authority.js";
import { campaignCommitHeader, standaloneCommitTaskId } from "../pure/commit-message.js";
import { isPlanAuthorityError } from "../plan/errors.js";
import { resolveExactTaskDefinitionFromAuthority } from "../plan/resolve-from-authority.js";
import { reverifyReadyForCommitProvenance } from "../pure/commit-provenance.js";
import { deriveWorkspaceRefId } from "../storage/opaque-id.js";
import { FilesystemArtifactStore } from "../storage/filesystem-artifact-store.js";
import { FilesystemLocalIdempotencyStore } from "../storage/local-idempotency-store.js";
import { FilesystemSnapshotAuthorizationStore } from "../storage/snapshot-authorization-store.js";
import { FilesystemSnapshotObjectStore } from "../storage/snapshot-object-store.js";
import {
  isOrchestrationBoundaryError,
  type OrchestrationBoundaryError,
} from "../storage/errors.js";
import { digestReviewerEvidenceSetPayload } from "../validate/evidence-set.js";
import { artifactBindingsEqual } from "../validate/artifact-binding.js";
import { FilesystemWorkspaceRegistry } from "../workspace/workspace-registry.js";
import type { CommitRuntimeConfig } from "./config.js";
import {
  CommitBoundaryError,
  failCommit,
  isCommitBoundaryError,
} from "./errors.js";
import {
  createCommitTreeObject,
  ensureTreeInRepository,
  readCommitMetadata,
  readRefCommit,
  updateRefCas,
} from "./git-commit.js";
import {
  proveCheckedOutTargetCoherent,
  synchronizeCheckedOutTarget,
} from "./checkout-sync.js";
import { observeTreeRevisionFromGitArchiveTar } from "../reviewer/snapshot-observe.js";
import { lintCommitMessage } from "./lint-message.js";

export interface CommitServiceDeps {
  config: CommitRuntimeConfig;
  /**
   * Fault-injection seams for crash-window tests. Production leaves unset.
   * Must not alter successful-path semantics when unset.
   */
  hooks?: {
    afterCommitObjectCreated?: (commitOid: string) => void;
    beforeUpdateRef?: (commitOid: string) => void;
    /**
     * Invoked immediately after successful CAS update-ref and before any
     * committed-result / idempotency persistence. Production leaves unset.
     */
    afterUpdateRef?: (commitOid: string) => void;
    /**
     * Test-only: rewrite trusted message after build so authority-drift
     * regressions can change message bytes without changing Activity input.
     */
    rewriteTrustedCommitMessage?: (message: string) => string;
    /**
     * Test-only: run immediately before `git read-tree` during checkout sync
     * (TOCTOU / concurrent modification coverage).
     */
    beforeCheckoutReadTree?: () => void;
  };
}

function decodeCachedOrInvariant<T>(fn: () => T): T {
  try {
    return fn();
  } catch (error) {
    if (error instanceof DecodeError) {
      failCommit(
        "orchestration_invariant_failed",
        "corrupt persisted commit activity output",
      );
    }
    throw error;
  }
}

function failedResult(
  input: CommitAcceptedRevisionInput,
  code: CommitFailedResult["commitFailureCode"],
  ready?: ReadyForCommitResult,
): CommitFailedResult {
  const result: CommitFailedResult = {
    outcome: "failed",
    commitFailureCode: code,
    sourceWorkflowId: input.sourceWorkflowId,
    sourceFirstExecutionRunId: input.sourceFirstExecutionRunId,
  };
  if (ready !== undefined) {
    result.executionScopeKey = ready.executionScopeKey;
    result.taskKey = ready.taskKey;
    result.requestCorrelationId = ready.requestCorrelationId;
  }
  return result;
}

/**
 * Trusted commit Activity core. Performs provenance revalidation and the
 * irreversible Git transition in ONE Activity boundary (no Workflow gap).
 *
 * Semantic commit authority (repositoryKey / targetRef / author / committer /
 * trusted message) is built before opening the LocalIdempotencyStore record and
 * bound into the canonical Activity input digest so Worker config drift during
 * the same commit execution cannot silently change target ref or commit identity.
 */
export class CommitService {
  readonly config: CommitRuntimeConfig;
  readonly artifactStore: FilesystemArtifactStore;
  readonly idempotencyStore: FilesystemLocalIdempotencyStore;
  readonly snapshotObjectStore: FilesystemSnapshotObjectStore;
  readonly authorizationStore: FilesystemSnapshotAuthorizationStore;
  readonly workspaceRegistry: FilesystemWorkspaceRegistry;
  private readonly hooks: NonNullable<CommitServiceDeps["hooks"]>;

  constructor(deps: CommitServiceDeps) {
    this.config = deps.config;
    this.hooks = deps.hooks ?? {};
    const caps = deps.config.capabilities;
    this.artifactStore = new FilesystemArtifactStore(caps.artifacts);
    this.idempotencyStore = new FilesystemLocalIdempotencyStore(
      caps.idempotencyRoot,
    );
    this.snapshotObjectStore = new FilesystemSnapshotObjectStore(
      caps.snapshotObjectsRoot,
    );
    this.authorizationStore = new FilesystemSnapshotAuthorizationStore(
      caps.snapshotAuthorizationsRoot,
    );
    this.workspaceRegistry = new FilesystemWorkspaceRegistry({
      cleanupRoot: caps.workspaceCleanupRoot,
    });
  }

  commitAcceptedRevision(input: CommitAcceptedRevisionInput): CommitTaskResult {
    const ready = input.readyForCommit;
    const scope = ready.executionScopeKey;
    const key = commitActivityKey({
      executionScopeKey: scope,
      sourceFirstExecutionRunId: input.sourceFirstExecutionRunId,
      acceptedRevision: ready.acceptedRevision,
    });

    const authority = this.buildAuthority(input);
    const canonicalInputDigest = digestCommitAcceptedRevisionInvocation({
      input,
      authority,
    });

    const cached = this.idempotencyStore.beginOrReuse<unknown>({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "commitAcceptedRevision",
      canonicalInputDigest,
    });
    if (cached.kind === "reuse") {
      const reused = decodeCachedOrInvariant(() =>
        decodeCommittedResult(cached.output),
      );
      // Always re-observe checkout sync on reuse — never treat a stale sync
      // outcome as durable authority after operator repair.
      return this.withFreshCheckoutSynchronization(reused);
    }

    // Freeze semantic authority before any Git mutation. Same key + drifted
    // authority fails closed (no new commit object / ref mutation).
    this.idempotencyStore.bindCanonicalAuthority({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "commitAcceptedRevision",
      canonicalInputDigest,
    });

    try {
      const committed = this.performCommit(input, authority);
      const withSync = this.withFreshCheckoutSynchronization(committed);
      return this.idempotencyStore.commit({
        executionScopeKey: scope,
        idempotencyKey: key,
        activityName: "commitAcceptedRevision",
        canonicalInputDigest,
        output: withSync,
      });
    } catch (error) {
      if (isCommitBoundaryError(error)) {
        return failedResult(input, error.code, ready);
      }
      if (isOrchestrationBoundaryError(error)) {
        return failedResult(
          input,
          mapStorageCode(error),
          ready,
        );
      }
      throw error;
    }
  }

  /**
   * Resume-time proof that the original CommitTask target checkout is coherent
   * at the already-committed revision.
   *
   * Semantic authority is the frozen Activity input (`sourceRepositoryKey` +
   * `targetRef` + `expectedCommitRevision`), not ambient Worker config alone.
   * Config drift versus that frozen authority yields
   * `checkout_configuration_mismatch` (coherent=false; never retryable throw).
   * Never mutates refs or creates commits.
   */
  proveCheckedOutTargetCoherent(
    input: ProveCheckedOutTargetCoherentInput,
  ): CheckoutCoherenceProofResult {
    const configuredRepositoryKey =
      this.config.capabilities.repository.repositoryKey;
    const configuredTargetRef = this.config.targetRef;
    if (
      input.sourceRepositoryKey !== configuredRepositoryKey ||
      input.targetRef !== configuredTargetRef
    ) {
      return {
        coherent: false,
        failureCode: "checkout_configuration_mismatch",
      };
    }
    // Use frozen input.targetRef (not config) after the equality gate so Worker
    // config can never silently substitute a different ref into the proof.
    return proveCheckedOutTargetCoherent({
      repositoryRoot: this.config.capabilities.repository.repositoryRoot,
      targetRef: input.targetRef,
      expectedCommitRevision: input.expectedCommitRevision,
    });
  }

  private withFreshCheckoutSynchronization(
    committed: CommittedResult,
  ): CommittedResult {
    const checkoutSynchronization = this.synchronizeAfterCommit(committed);
    return { ...committed, checkoutSynchronization };
  }

  private synchronizeAfterCommit(
    committed: CommittedResult,
  ): CheckoutSynchronizationOutcome {
    return synchronizeCheckedOutTarget({
      repositoryRoot: this.config.capabilities.repository.repositoryRoot,
      targetRef: committed.targetRef,
      oldCommit: committed.baseRevision,
      newCommit: committed.commitRevision,
      ...(this.hooks.beforeCheckoutReadTree !== undefined
        ? { beforeReadTree: this.hooks.beforeCheckoutReadTree }
        : {}),
    });
  }

  private buildAuthority(input: CommitAcceptedRevisionInput): CommitExecutionAuthorityV1 {
    const ready = input.readyForCommit;
    const header = input.commitMessageFormat === undefined ? undefined : this.buildHeader(input);
    const base = buildCommitExecutionAuthority({
      repositoryKey: this.config.capabilities.repository.repositoryKey,
      targetRef: this.config.targetRef,
      authorName: this.config.authorName,
      authorEmail: this.config.authorEmail,
      committerName: this.config.committerName,
      committerEmail: this.config.committerEmail,
      taskKey: ready.taskKey,
      executionScopeKey: ready.executionScopeKey,
      acceptedRevision: ready.acceptedRevision,
      ...(header === undefined ? {} : { header }),
    });
    if (this.hooks.rewriteTrustedCommitMessage === undefined) {
      return base;
    }
    return {
      ...base,
      trustedCommitMessage: this.hooks.rewriteTrustedCommitMessage(
        base.trustedCommitMessage,
      ),
    };
  }

  private buildHeader(input: CommitAcceptedRevisionInput): string {
    const { taskKey } = input.readyForCommit;
    const definition = input.taskDefinitionAuthority;
    if (definition === undefined) {
      const id = standaloneCommitTaskId(input.sourceFirstExecutionRunId);
      return `chore(agent): apply accepted task changes (${id})`;
    }

    const repository = this.config.capabilities.repository;
    if (definition.taskKey !== taskKey || definition.sourceRepositoryKey !== repository.repositoryKey) {
      failCommit("commit_authorization_invalid", "commit task definition does not match the accepted task or repository");
    }
    try {
      const resolved = resolveExactTaskDefinitionFromAuthority(definition, {
        resolveRepositoryRoot: () => repository.repositoryRoot,
      });
      return campaignCommitHeader({ ...definition, instruction: resolved.canonical.instruction });
    } catch (error) {
      if (isPlanAuthorityError(error)) {
        failCommit("commit_authorization_invalid", `cannot prove commit task definition: ${error.code}`);
      }
      throw error;
    }
  }

  private performCommit(
    input: CommitAcceptedRevisionInput,
    authority: CommitExecutionAuthorityV1,
  ): CommittedResult {
    const ready = input.readyForCommit;

    const provenanceFailure = reverifyReadyForCommitProvenance(ready);
    if (provenanceFailure !== null) {
      failCommit(provenanceFailure, "ReadyForCommit provenance reverify failed");
    }

    // Reverify retained ReviewSnapshot authorization
    let authorization;
    try {
      authorization = this.authorizationStore.openAndVerify({
        executionScopeKey: ready.executionScopeKey,
        snapshotId: ready.review.reviewedSnapshotId,
        expectedDigest: ready.review.reviewedSnapshotAuthorizationDigest,
      }).authorization;
    } catch (error) {
      if (isOrchestrationBoundaryError(error)) {
        if (error.code === "artifact_digest_mismatch") {
          failCommit(
            "artifact_digest_mismatch",
            "review snapshot authorization digest mismatch",
          );
        }
        failCommit(
          "commit_authorization_invalid",
          "review snapshot authorization unavailable or invalid",
        );
      }
      throw error;
    }

    if (
      authorization.createdForExecutionScopeKey !== ready.executionScopeKey ||
      authorization.createdForTaskKey !== ready.taskKey ||
      authorization.createdForRequestCorrelationId !==
        ready.requestCorrelationId ||
      authorization.createdForLogicalReviewAttempt !==
        ready.review.logicalReviewAttempt
    ) {
      failCommit(
        "commit_authorization_invalid",
        "authorization identity fields mismatch ReadyForCommit",
      );
    }

    if (
      !artifactBindingsEqual(
        authorization.sourceImplementationReport,
        ready.implementation.report,
      )
    ) {
      failCommit(
        "commit_authorization_invalid",
        "authorization sourceImplementationReport mismatch",
      );
    }

    if (authorization.objectRef.treeRevision !== ready.acceptedRevision) {
      failCommit(
        "review_revision_mismatch",
        "authorization objectRef.treeRevision mismatch acceptedRevision",
      );
    }

    if (
      authorization.objectRef.contentDigest !==
      ready.review.reviewedSnapshotContentDigest
    ) {
      failCommit(
        "commit_authorization_invalid",
        "authorization contentDigest mismatch",
      );
    }

    // v1 lacks digest-bound base provenance — fail closed for TA012 commit.
    if (authorization.schemaVersion !== "review-snapshot-authorization/2") {
      failCommit(
        "commit_authorization_invalid",
        "review snapshot authorization v1 cannot authorize commit",
      );
    }

    // Reverify stored artifacts / evidence digests
    try {
      this.artifactStore.verify({
        executionScopeKey: ready.executionScopeKey,
        binding: ready.implementation.report,
      });
      this.artifactStore.verify({
        executionScopeKey: ready.executionScopeKey,
        binding: ready.review.review,
      });
      for (const item of ready.implementation.reviewerEvidenceSet.payload.items) {
        this.artifactStore.verify({
          executionScopeKey: ready.executionScopeKey,
          binding: item,
        });
      }
    } catch (error) {
      if (isOrchestrationBoundaryError(error)) {
        if (error.code === "artifact_digest_mismatch") {
          failCommit(
            "artifact_digest_mismatch",
            "artifact binding digest mismatch during commit authorization",
          );
        }
        failCommit(
          "commit_authorization_invalid",
          "artifact unavailable during commit authorization",
        );
      }
      throw error;
    }

    const recomputedEvidence = digestReviewerEvidenceSetPayload(
      ready.implementation.reviewerEvidenceSet.payload,
    );
    if (
      recomputedEvidence.digest !==
      ready.implementation.reviewerEvidenceSet.digest
    ) {
      failCommit(
        "commit_authorization_invalid",
        "ReviewerEvidenceSet digest mismatch on recompute",
      );
    }
    if (
      recomputedEvidence.digest !== ready.review.reviewedEvidenceSetDigest
    ) {
      failCommit(
        "commit_authorization_invalid",
        "ReviewerEvidenceSet digest mismatch versus review",
      );
    }

    // Open + byte-verify snapshot; observe exact accepted tree
    let snapshotBytes: Uint8Array;
    try {
      snapshotBytes = this.snapshotObjectStore.verify(
        authorization.objectRef,
      );
    } catch (error) {
      if (isOrchestrationBoundaryError(error)) {
        if (error.code === "artifact_digest_mismatch") {
          failCommit(
            "artifact_digest_mismatch",
            "snapshot object content digest mismatch",
          );
        }
        failCommit(
          "commit_tree_unavailable",
          "accepted SnapshotObject unavailable",
        );
      }
      throw error;
    }

    const observedTree = observeTreeRevisionFromGitArchiveTar(snapshotBytes);
    if (observedTree !== ready.acceptedRevision) {
      failCommit(
        "review_revision_mismatch",
        "snapshot archive TreeRevision does not match acceptedRevision",
      );
    }

    ensureTreeInRepository({
      repositoryRoot: this.config.capabilities.repository.repositoryRoot,
      acceptedRevision: ready.acceptedRevision,
      archiveBytes: snapshotBytes,
    });

    // Trusted parent from authorization v2; tombstone is a second consistency check.
    const workspaceRef = {
      __brand: "WorkspaceRef" as const,
      id: deriveWorkspaceRefId({
        executionScopeKey: ready.executionScopeKey,
        workspaceSlot: "workspace:0",
      }),
    };
    if (authorization.sourceWorkspaceRef.id !== workspaceRef.id) {
      failCommit(
        "commit_authorization_invalid",
        "authorization sourceWorkspaceRef mismatch versus derived workspace",
      );
    }
    if (authorization.sourceRepositoryKey !== authority.repositoryKey) {
      failCommit(
        "orchestration_invariant_failed",
        "authorization sourceRepositoryKey mismatch versus configured authority",
      );
    }

    const tombstoneLookup = this.workspaceRegistry.lookupCleanupTombstone({
      workspaceRef,
      executionScopeKey: ready.executionScopeKey,
    });
    if (tombstoneLookup.kind === "missing") {
      failCommit(
        "commit_authorization_invalid",
        "workspace cleanup tombstone missing for commit",
      );
    }
    const tombstone = tombstoneLookup.value;
    if (tombstone.schemaVersion !== "workspace-cleanup/2") {
      failCommit(
        "commit_authorization_invalid",
        "workspace cleanup tombstone v1 cannot authorize commit",
      );
    }
    if (tombstone.repositoryKey !== authority.repositoryKey) {
      failCommit(
        "orchestration_invariant_failed",
        "cleanup tombstone repositoryKey mismatch versus configured authority",
      );
    }
    if (authorization.sourceRepositoryKey !== tombstone.repositoryKey) {
      failCommit(
        "commit_authorization_invalid",
        "authorization sourceRepositoryKey mismatch versus cleanup tombstone",
      );
    }
    if (authorization.sourceBaseRevision !== tombstone.baseRevision) {
      failCommit(
        "commit_authorization_invalid",
        "authorization sourceBaseRevision mismatch versus cleanup tombstone",
      );
    }

    // Authoritative parent is digest-bound authorization.sourceBaseRevision.
    const trustedBaseRevision = authorization.sourceBaseRevision;

    // Use the exact authority values that entered the idempotency digest.
    const message = authority.trustedCommitMessage;
    if (input.commitMessageFormat !== undefined) {
      lintCommitMessage(message);
    }
    const expectedAuthor = formatIdentityLine(
      authority.authorName,
      authority.authorEmail,
      input.commitTimestampUnixSeconds,
    );
    const expectedCommitter = formatIdentityLine(
      authority.committerName,
      authority.committerEmail,
      input.commitTimestampUnixSeconds,
    );

    // Pre-create deterministic commit object (retry-safe identity)
    const commitOid = createCommitTreeObject({
      repositoryRoot: this.config.capabilities.repository.repositoryRoot,
      tree: ready.acceptedRevision,
      parent: trustedBaseRevision,
      message,
      authorName: authority.authorName,
      authorEmail: authority.authorEmail,
      committerName: authority.committerName,
      committerEmail: authority.committerEmail,
      timestampUnixSeconds: input.commitTimestampUnixSeconds,
    });

    // Verify produced commit object before any ref mutation
    const produced = readCommitMetadata(
      this.config.capabilities.repository.repositoryRoot,
      commitOid,
    );
    if (
      produced.tree !== ready.acceptedRevision ||
      produced.parents.length !== 1 ||
      produced.parents[0] !== trustedBaseRevision ||
      produced.message !== message ||
      produced.author !== expectedAuthor ||
      produced.committer !== expectedCommitter
    ) {
      failCommit(
        "commit_failed_technical",
        "produced commit object metadata mismatch",
      );
    }

    this.hooks.afterCommitObjectCreated?.(commitOid);

    // Immediate re-read of target ref before CAS
    const currentRef = readRefCommit(
      this.config.capabilities.repository.repositoryRoot,
      authority.targetRef,
    );

    if (currentRef === commitOid) {
      // Crash window C: ref already advanced to our deterministic commit
      this.assertExactDeterministicCommit({
        commitOid,
        ready,
        trustedBaseRevision,
        message,
        expectedAuthor,
        expectedCommitter,
      });
      return this.buildCommitted(input, authority, {
        baseRevision: trustedBaseRevision,
        commitRevision: commitOid,
        disposition: "recovered",
      });
    }

    if (currentRef !== trustedBaseRevision) {
      failCommit(
        "commit_ref_conflict",
        "target ref does not equal trusted baseRevision",
      );
    }

    this.hooks.beforeUpdateRef?.(commitOid);

    try {
      updateRefCas({
        repositoryRoot: this.config.capabilities.repository.repositoryRoot,
        ref: authority.targetRef,
        newCommit: commitOid,
        expectedOldCommit: trustedBaseRevision,
      });
    } catch (error) {
      if (isCommitBoundaryError(error) && error.code === "commit_ref_conflict") {
        // Re-check recovery: another retry may have won the CAS with same OID
        const after = readRefCommit(
          this.config.capabilities.repository.repositoryRoot,
          authority.targetRef,
        );
        if (after === commitOid) {
          return this.buildCommitted(input, authority, {
            baseRevision: trustedBaseRevision,
            commitRevision: commitOid,
            disposition: "recovered",
          });
        }
      }
      throw error;
    }

    this.hooks.afterUpdateRef?.(commitOid);

    return this.buildCommitted(input, authority, {
      baseRevision: trustedBaseRevision,
      commitRevision: commitOid,
      disposition: "created",
    });
  }

  private assertExactDeterministicCommit(input: {
    commitOid: string;
    ready: ReadyForCommitResult;
    trustedBaseRevision: string;
    message: string;
    expectedAuthor: string;
    expectedCommitter: string;
  }): void {
    const meta = readCommitMetadata(
      this.config.capabilities.repository.repositoryRoot,
      input.commitOid,
    );
    if (
      meta.tree !== input.ready.acceptedRevision ||
      meta.parents.length !== 1 ||
      meta.parents[0] !== input.trustedBaseRevision ||
      meta.message !== input.message ||
      meta.author !== input.expectedAuthor ||
      meta.committer !== input.expectedCommitter
    ) {
      failCommit(
        "commit_ref_conflict",
        "target ref commit is not the deterministic commit for this input",
      );
    }
  }

  private buildCommitted(
    input: CommitAcceptedRevisionInput,
    authority: CommitExecutionAuthorityV1,
    parts: {
      baseRevision: string;
      commitRevision: string;
      disposition: "created" | "recovered";
    },
  ): CommittedResult {
    const ready = input.readyForCommit;
    return {
      outcome: "committed",
      sourceWorkflowId: input.sourceWorkflowId,
      sourceFirstExecutionRunId: input.sourceFirstExecutionRunId,
      executionScopeKey: ready.executionScopeKey,
      taskKey: ready.taskKey,
      requestCorrelationId: ready.requestCorrelationId,
      acceptedRevision: ready.acceptedRevision,
      baseRevision: parts.baseRevision,
      commitRevision: parts.commitRevision,
      targetRef: authority.targetRef,
      implementationReport: ready.implementation.report,
      review: ready.review.review,
      reviewedSnapshotId: ready.review.reviewedSnapshotId,
      reviewedSnapshotAuthorizationDigest:
        ready.review.reviewedSnapshotAuthorizationDigest,
      disposition: parts.disposition,
      // Placeholder replaced by withFreshCheckoutSynchronization before return.
      checkoutSynchronization: { status: "not_required" },
    };
  }
}

function formatIdentityLine(
  name: string,
  email: string,
  timestampUnixSeconds: number,
): string {
  return `${name} <${email}> ${timestampUnixSeconds} +0000`;
}

function mapStorageCode(
  error: OrchestrationBoundaryError,
): CommitFailedResult["commitFailureCode"] {
  if (error.code === "artifact_digest_mismatch") {
    return "artifact_digest_mismatch";
  }
  if (error.code === "review_revision_mismatch") {
    return "review_revision_mismatch";
  }
  return "orchestration_invariant_failed";
}

export type { CommitBoundaryError };
