import type {
  PublicationFailedResult,
  PublishRemoteRevisionInput,
  PublishedResult,
  RemotePublicationExecutionAuthorityV1,
  RemotePublicationResult,
} from "../contracts/publication.js";
import { digestPublishRemoteRevisionInvocation } from "../canonical/activity-input-publication.js";
import { decodePublishedResult } from "../decode/publication.js";
import { DecodeError } from "../decode/errors.js";
import { buildDevelopmentRunWorkflowId } from "../pure/development-run-workflow-id.js";
import {
  buildRemotePublicationExecutionAuthority,
  digestGithubApiEndpoint,
} from "../pure/publication-authority.js";
import {
  derivePublicationExecutionScopeKey,
  publicationActivityKey,
} from "../pure/publication-activity-key.js";
import { buildRemotePublicationWorkflowId } from "../pure/publication-workflow-id.js";
import { FilesystemLocalIdempotencyStore } from "../storage/local-idempotency-store.js";
import {
  isOrchestrationBoundaryError,
} from "../storage/errors.js";
import type { PublisherRuntimeConfig } from "./config.js";
import {
  failPublication,
  isPublicationBoundaryError,
} from "./errors.js";
import {
  observeRemoteRef,
  openPrivatePublishContext,
  proveLocalCommitExists,
  pushExactRevision,
  readLocalRefCommit,
} from "./git-publish.js";
import { createOrRecoverPullRequest } from "./github-adapter.js";

export interface PublicationServiceDeps {
  config: PublisherRuntimeConfig;
  /**
   * Fault-injection seams for crash-window tests. Production leaves unset.
   */
  hooks?: {
    /** After successful push, before Activity output persistence. */
    afterSuccessfulPush?: (publicationRevision: string) => void;
    /** After GitHub accepts PR create, before persistence. */
    afterGithubPrCreateAccepted?: () => void;
    /**
     * Test-only: rewrite remote URL after authority build so config-drift
     * regressions can change destination without changing Activity input.
     */
    rewriteRemoteUrl?: (url: string) => string;
    /**
     * Test-only: rewrite GitHub API base URL after authority is conceptually
     * bound so endpoint-drift regressions prove the token is not sent to a
     * drifted host. Production leaves unset.
     */
    rewriteGithubApiBaseUrl?: (url: string) => string;
    fetchImpl?: typeof fetch;
  };
}

function decodeCachedOrInvariant<T>(fn: () => T): T {
  try {
    return fn();
  } catch (error) {
    if (error instanceof DecodeError) {
      failPublication(
        "orchestration_invariant_failed",
        "corrupt persisted publication activity output",
      );
    }
    throw error;
  }
}

function failedResult(
  input: PublishRemoteRevisionInput,
  code: PublicationFailedResult["publicationFailureCode"],
): PublicationFailedResult {
  const completed = input.developmentRunResult;
  return {
    schemaVersion: "remote-publication-result/1",
    outcome: "failed",
    publicationFailureCode: code,
    sourceDevelopmentRunWorkflowId: input.sourceDevelopmentRunWorkflowId,
    planDigest: completed.planDigest,
    sourceRepositoryKey: completed.sourceRepositoryKey,
    publicationRevision: completed.executionBaseRevision,
    publicationMode: input.publicationMode,
  };
}

/**
 * Trusted publication Activity core.
 *
 * Binds RemotePublicationExecutionAuthorityV1 before any network mutation.
 * Push + optional GitHub PR create/recover are deterministic and recoverable.
 */
export class PublicationService {
  readonly config: PublisherRuntimeConfig;
  readonly idempotencyStore: FilesystemLocalIdempotencyStore;
  private readonly hooks: NonNullable<PublicationServiceDeps["hooks"]>;

  constructor(deps: PublicationServiceDeps) {
    this.config = deps.config;
    this.hooks = deps.hooks ?? {};
    this.idempotencyStore = new FilesystemLocalIdempotencyStore(
      deps.config.capabilities.idempotencyRoot,
    );
  }

  async publishRemoteRevision(
    input: PublishRemoteRevisionInput,
  ): Promise<RemotePublicationResult> {
    try {
      return await this.publishRemoteRevisionInner(input);
    } catch (error) {
      if (isPublicationBoundaryError(error)) {
        return failedResult(input, error.code);
      }
      if (isOrchestrationBoundaryError(error)) {
        return failedResult(input, "orchestration_invariant_failed");
      }
      throw error;
    }
  }

  private async publishRemoteRevisionInner(
    input: PublishRemoteRevisionInput,
  ): Promise<RemotePublicationResult> {
    this.assertSourceAndConfig(input);

    const completed = input.developmentRunResult;
    const publicationRevision = completed.executionBaseRevision;
    const publicationWorkflowId = buildRemotePublicationWorkflowId({
      sourceRepositoryKey: completed.sourceRepositoryKey,
      planDigest: completed.planDigest,
      publicationRevision,
      publicationMode: input.publicationMode,
    });
    const executionScopeKey =
      derivePublicationExecutionScopeKey(publicationWorkflowId);
    const key = publicationActivityKey({
      executionScopeKey,
      sourceDevelopmentRunWorkflowId: input.sourceDevelopmentRunWorkflowId,
      publicationRevision,
      publicationMode: input.publicationMode,
    });

    const authority = this.buildAuthority(input, publicationRevision);
    const canonicalInputDigest = digestPublishRemoteRevisionInvocation({
      input,
      authority,
    });

    const cached = this.idempotencyStore.beginOrReuse<unknown>({
      executionScopeKey,
      idempotencyKey: key,
      activityName: "publishRemoteRevision",
      canonicalInputDigest,
    });
    if (cached.kind === "reuse") {
      return decodeCachedOrInvariant(() => decodePublishedResult(cached.output));
    }

    // Freeze semantic authority before any network mutation.
    this.idempotencyStore.bindCanonicalAuthority({
      executionScopeKey,
      idempotencyKey: key,
      activityName: "publishRemoteRevision",
      canonicalInputDigest,
    });

    const published = await this.performPublication(
      input,
      authority,
      publicationRevision,
    );
    return this.idempotencyStore.commit({
      executionScopeKey,
      idempotencyKey: key,
      activityName: "publishRemoteRevision",
      canonicalInputDigest,
      output: published,
    });
  }

  private assertSourceAndConfig(input: PublishRemoteRevisionInput): void {
    const completed = input.developmentRunResult;
    if (completed.outcome !== "completed") {
      failPublication(
        "publication_source_not_completed",
        "source DevelopmentRun is not completed",
      );
    }
    let canonicalSourceId: string;
    try {
      canonicalSourceId = buildDevelopmentRunWorkflowId(
        completed.sourceRepositoryKey,
        completed.planDigest,
      );
    } catch {
      failPublication(
        "publication_source_not_completed",
        "cannot derive canonical DevelopmentRun Workflow ID",
      );
    }
    if (input.sourceDevelopmentRunWorkflowId !== canonicalSourceId) {
      failPublication(
        "publication_source_not_completed",
        "sourceDevelopmentRunWorkflowId does not match canonical DevelopmentRun identity",
      );
    }
    if (
      completed.sourceRepositoryKey !==
      this.config.capabilities.repository.repositoryKey
    ) {
      failPublication(
        "orchestration_invariant_failed",
        "source repositoryKey mismatch versus publisher config",
      );
    }
    if (input.publicationMode !== this.config.publicationMode) {
      failPublication(
        "orchestration_invariant_failed",
        "publicationMode mismatch versus publisher config",
      );
    }
    if (completed.completed.length === 0) {
      failPublication(
        "publication_source_not_completed",
        "completed campaign has no trusted completions",
      );
    }
    const last = completed.completed[completed.completed.length - 1]!;
    if (last.committedRevision !== completed.executionBaseRevision) {
      failPublication(
        "publication_revision_mismatch",
        "executionBaseRevision does not equal last trusted committedRevision",
      );
    }
  }

  private buildAuthority(
    input: PublishRemoteRevisionInput,
    publicationRevision: string,
  ): RemotePublicationExecutionAuthorityV1 {
    const completed = input.developmentRunResult;
    const remoteUrl =
      this.hooks.rewriteRemoteUrl === undefined
        ? this.config.remoteUrl
        : this.hooks.rewriteRemoteUrl(this.config.remoteUrl);
    const authorityInput: Parameters<
      typeof buildRemotePublicationExecutionAuthority
    >[0] = {
      sourceRepositoryKey: completed.sourceRepositoryKey,
      planDigest: completed.planDigest,
      sourceDevelopmentRunWorkflowId: input.sourceDevelopmentRunWorkflowId,
      publicationRevision,
      publicationMode: input.publicationMode,
      localRef: this.config.localRef,
      remoteUrl,
      remoteRef: this.config.remoteRef,
    };
    if (this.config.github !== undefined) {
      authorityInput.githubOwner = this.config.github.owner;
      authorityInput.githubRepo = this.config.github.repo;
      authorityInput.githubBaseRef = this.config.github.baseRef;
      authorityInput.githubApiBaseUrl = this.config.github.apiBaseUrl;
    }
    return buildRemotePublicationExecutionAuthority(authorityInput);
  }

  private async performPublication(
    input: PublishRemoteRevisionInput,
    authority: RemotePublicationExecutionAuthorityV1,
    publicationRevision: string,
  ): Promise<PublishedResult> {
    const repositoryRoot =
      this.config.capabilities.repository.repositoryRoot;

    // 1. Prove exact revision exists locally as a commit.
    proveLocalCommitExists(repositoryRoot, publicationRevision);

    // 2. Prove trusted configured local ref currently equals that revision.
    const localOid = readLocalRefCommit(repositoryRoot, authority.localRef);
    if (localOid === null) {
      failPublication(
        "publication_local_ref_conflict",
        "configured local publication ref is absent",
      );
    }
    if (localOid !== publicationRevision) {
      failPublication(
        "publication_local_ref_conflict",
        "configured local publication ref does not equal publication revision",
      );
    }

    // 3. Observe remote / recover-or-push.
    const pushDisposition = this.ensureRemoteRevision(
      authority,
      publicationRevision,
    );

    // 4. Optional GitHub PR only after exact remote head is proven.
    let pullRequest: PublishedResult["pullRequest"];
    if (authority.publicationMode === "github_pr") {
      pullRequest = await this.ensurePullRequest(
        input,
        authority,
        publicationRevision,
      );
    }

    return {
      schemaVersion: "remote-publication-result/1",
      outcome: "published",
      sourceDevelopmentRunWorkflowId: input.sourceDevelopmentRunWorkflowId,
      planDigest: authority.planDigest,
      sourceRepositoryKey: authority.sourceRepositoryKey,
      publicationRevision,
      publicationMode: authority.publicationMode,
      remoteRef: authority.remoteRef,
      pushDisposition,
      ...(pullRequest !== undefined ? { pullRequest } : {}),
    };
  }

  private ensureRemoteRevision(
    authority: RemotePublicationExecutionAuthorityV1,
    publicationRevision: string,
  ): "created" | "recovered" {
    const remoteUrl =
      this.hooks.rewriteRemoteUrl === undefined
        ? this.config.remoteUrl
        : this.hooks.rewriteRemoteUrl(this.config.remoteUrl);

    const before = observeRemoteRef({
      remoteUrl,
      remoteRef: authority.remoteRef,
      ssh: this.config.ssh,
    });

    if (before.kind === "ambiguous") {
      failPublication(
        "publication_remote_state_ambiguous",
        "remote ref observation ambiguous before push",
      );
    }
    if (before.kind === "present" && before.oid === publicationRevision) {
      return "recovered";
    }
    if (before.kind === "present" && before.oid !== publicationRevision) {
      // May still fast-forward; attempt normal push. Non-FF → typed conflict.
      // Do not force.
    }

    const context = openPrivatePublishContext({
      repositoryRoot: this.config.capabilities.repository.repositoryRoot,
      ssh: this.config.ssh,
    });
    try {
      try {
        pushExactRevision({
          context,
          remoteUrl,
          publicationRevision,
          remoteRef: authority.remoteRef,
        });
      } catch (error) {
        if (
          isPublicationBoundaryError(error) &&
          (error.code === "publication_remote_ref_conflict" ||
            error.code === "publication_remote_unavailable" ||
            error.code === "publication_failed_technical" ||
            error.code === "publication_authentication_failed")
        ) {
          // After any mutation-possible failure, observe exact remote state.
          const afterConflict = observeRemoteRef({
            remoteUrl,
            remoteRef: authority.remoteRef,
            ssh: this.config.ssh,
          });
          if (
            afterConflict.kind === "present" &&
            afterConflict.oid === publicationRevision
          ) {
            return "recovered";
          }
          if (afterConflict.kind === "ambiguous") {
            failPublication(
              "publication_remote_state_ambiguous",
              "remote ref observation ambiguous after push failure",
            );
          }
          if (
            error.code === "publication_remote_ref_conflict" ||
            (afterConflict.kind === "present" &&
              afterConflict.oid !== publicationRevision)
          ) {
            failPublication(
              "publication_remote_ref_conflict",
              "remote ref conflicts with publication revision",
            );
          }
        }
        throw error;
      }

      this.hooks.afterSuccessfulPush?.(publicationRevision);

      // Prove remote equals publication revision after push.
      const after = observeRemoteRef({
        remoteUrl,
        remoteRef: authority.remoteRef,
        ssh: this.config.ssh,
      });
      if (after.kind === "ambiguous") {
        failPublication(
          "publication_remote_state_ambiguous",
          "remote ref observation ambiguous after push",
        );
      }
      if (after.kind !== "present" || after.oid !== publicationRevision) {
        failPublication(
          "publication_remote_state_ambiguous",
          "remote ref does not equal publication revision after push",
        );
      }
      return before.kind === "present" ? "created" : "created";
    } finally {
      context.cleanup();
    }
  }

  private async ensurePullRequest(
    input: PublishRemoteRevisionInput,
    authority: RemotePublicationExecutionAuthorityV1,
    publicationRevision: string,
  ): Promise<NonNullable<PublishedResult["pullRequest"]>> {
    const github = this.config.github;
    if (github === undefined) {
      failPublication(
        "orchestration_invariant_failed",
        "github_pr mode missing GitHub config",
      );
    }
    if (
      authority.githubOwner === undefined ||
      authority.githubRepo === undefined ||
      authority.githubBaseRef === undefined
    ) {
      failPublication(
        "orchestration_invariant_failed",
        "github_pr authority missing GitHub fields",
      );
    }

    // Re-prove exact remote head before PR create/recover.
    const remoteUrl =
      this.hooks.rewriteRemoteUrl === undefined
        ? this.config.remoteUrl
        : this.hooks.rewriteRemoteUrl(this.config.remoteUrl);
    const head = observeRemoteRef({
      remoteUrl,
      remoteRef: authority.remoteRef,
      ssh: this.config.ssh,
    });
    if (head.kind !== "present" || head.oid !== publicationRevision) {
      failPublication(
        "publication_remote_state_ambiguous",
        "remote head not proven before pull request",
      );
    }

    const configuredApiBaseUrl = github.apiBaseUrl;
    const effectiveApiBaseUrl =
      this.hooks.rewriteGithubApiBaseUrl === undefined
        ? configuredApiBaseUrl
        : this.hooks.rewriteGithubApiBaseUrl(configuredApiBaseUrl);

    // Fail closed before any bearer-token request when endpoint drifts from
    // the identity frozen into RemotePublicationExecutionAuthorityV1.
    if (
      authority.githubApiEndpointDigest === undefined ||
      digestGithubApiEndpoint(effectiveApiBaseUrl) !==
        authority.githubApiEndpointDigest
    ) {
      failPublication(
        "orchestration_invariant_failed",
        "GitHub API endpoint drift versus bound publication authority",
      );
    }

    const deps: import("./github-adapter.js").GithubAdapterDeps = {
      apiBaseUrl: effectiveApiBaseUrl,
      owner: github.owner,
      repo: github.repo,
      tokenPath: github.tokenPath,
    };
    if (this.hooks.fetchImpl !== undefined) {
      deps.fetchImpl = this.hooks.fetchImpl;
    }

    const result = await createOrRecoverPullRequest({
      deps,
      headRef: authority.remoteRef,
      baseRef: authority.githubBaseRef,
      expectedHeadSha: publicationRevision,
      planDigest: authority.planDigest,
      sourceDevelopmentRunWorkflowId: input.sourceDevelopmentRunWorkflowId,
      publicationRevision,
      afterCreateAccepted: () => {
        this.hooks.afterGithubPrCreateAccepted?.();
      },
    });
    return result.pullRequest;
  }
}
