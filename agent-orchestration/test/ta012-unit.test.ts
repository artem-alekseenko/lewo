import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import {
  loadCommitRuntimeConfig,
  validateCommitTargetRef,
} from "../src/commit/config.js";
import { verifyTrustedCommitActivityScope } from "../src/commit/activity-context.js";
import { isCommitBoundaryError } from "../src/commit/errors.js";
import { readCommitMetadata, readRefCommit } from "../src/commit/git-commit.js";
import {
  decodeCommitTaskInput,
  decodeCommitAcceptedRevisionInput,
} from "../src/decode/commit.js";
import { DecodeError } from "../src/decode/errors.js";
import {
  brandAuthorizationDigest,
  decodeEvidenceSetDigest,
} from "../src/decode/digests.js";
import { brandExecutionScopeKey } from "../src/decode/artifacts.js";
import { buildTrustedCommitMessage } from "../src/pure/commit-message.js";
import { buildCommitWorkflowId } from "../src/pure/commit-workflow-id.js";
import { reverifyReadyForCommitProvenance } from "../src/pure/commit-provenance.js";
import {
  isOrchestrationBoundaryError,
  OrchestrationBoundaryError,
} from "../src/storage/errors.js";
import { makeTempStorageRoot } from "../src/storage/atomic-file.js";
import {
  assertCommitWorkerIsActivityOnly,
  buildCommitWorkerOptions,
} from "../src/workers/commit-worker-options.js";
import {
  assertOrchestrationWorkerIsWorkflowOnly,
  buildOrchestrationWorkerOptions,
} from "../src/workers/orchestration-worker-options.js";
import { TASK_QUEUES } from "../src/runtime/task-queues.js";
import { createCommitActivities } from "../src/commit/activities.js";
import { CommitService } from "../src/commit/service.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";
import {
  advanceHeadToNewCommit,
  artifactBytesPath,
  authorizePath,
  commitAcceptedRevisionInput,
  commitTaskInput,
  gitCatFileCommit,
  gitRevParse,
  makeCommitRuntimeConfig,
  makeCommitService,
  overwriteAuthorizationAsV1,
  overwriteCleanupTombstoneBaseRevision,
  overwriteCleanupTombstoneV1,
  prepareReadyForCommitFixture,
  readCleanupTombstoneRaw,
  rewriteAuthorizationWithDigest,
  tamperAuthorizationField,
  tamperFileBytes,
  TA012_AUTHOR_EMAIL,
  TA012_AUTHOR_NAME,
  TA012_NAMESPACE,
  TA012_REPO_KEY,
  TA012_TARGET_REF,
  TA012_TASK_KEY,
} from "./helpers/ta012-fixtures.js";
import { makeGitRepo } from "./helpers/ta007-fixtures.js";
import { NON_RETRYABLE_BOUNDARY_FAILURE_TYPES } from "../src/pure/activity-failure-types.js";
import {
  COMMIT_ACCEPTED_REVISION_START_TO_CLOSE_TIMEOUT,
  commitAcceptedRevisionActivityOptions,
} from "../src/runtime/commit-activity-options.js";
import { sha256AuthorizationDigest } from "../src/canonical/review-snapshot-authorization.js";
import type { ReviewSnapshotAuthorizationPayloadV2 } from "../src/contracts/review.js";
import type { CommitRuntimeConfig } from "../src/commit/config.js";

function assertFailed(
  result: { outcome: string; commitFailureCode?: string },
  code: string,
): void {
  assert.equal(result.outcome, "failed");
  if (result.outcome === "failed") {
    assert.equal(result.commitFailureCode, code);
  }
}

describe("TA012 config / target ref (#24)", () => {
  it("rejects HEAD, tags, remotes, path traversal, and git check-ref-format failures", () => {
    for (const bad of [
      "HEAD",
      "refs/tags/v1",
      "refs/remotes/origin/main",
      "refs/heads/foo.",
      "refs/heads/foo.lock",
      "refs/heads/foo/",
      "refs/heads/.foo",
      "refs/heads/foo//bar",
      "refs/heads/foo..bar",
      "refs/heads/../main",
      "refs/heads/../config",
      "refs/heads/../../config",
      "refs/heads//main",
      "refs/heads/./main",
      "refs/heads/main.lock",
      "refs/heads/foo/../main",
      "refs/heads/",
      "main",
      "refs/heads/foo bar",
    ]) {
      assert.throws(
        () => validateCommitTargetRef(bad),
        (err: unknown) =>
          isOrchestrationBoundaryError(err) &&
          err.code === "orchestration_invariant_failed",
      );
    }
  });

  it("loadCommitRuntimeConfig rejects malformed target ref before mutation", () => {
    const { repoRoot } = makeGitRepo();
    const storageRoot = makeTempStorageRoot("lewo-ta012-cfg-");
    const before = gitRevParse(repoRoot, "HEAD");
    assert.throws(
      () =>
        loadCommitRuntimeConfig({
          LEWO_STORAGE_ROOT: storageRoot,
          LEWO_REPOSITORY_KEY: TA012_REPO_KEY,
          LEWO_REPOSITORY_ROOT: repoRoot,
          LEWO_COMMIT_TARGET_REF: "refs/heads/foo.lock",
          LEWO_COMMIT_AUTHOR_NAME: TA012_AUTHOR_NAME,
          LEWO_COMMIT_AUTHOR_EMAIL: TA012_AUTHOR_EMAIL,
        }),
      (err: unknown) =>
        isOrchestrationBoundaryError(err) &&
        err.code === "orchestration_invariant_failed",
    );
    assert.equal(gitRevParse(repoRoot, "HEAD"), before);
  });

  it("accepts path-safe fully-qualified heads refs", () => {
    assert.equal(validateCommitTargetRef("refs/heads/main"), "refs/heads/main");
    assert.equal(
      validateCommitTargetRef("refs/heads/release/v1"),
      "refs/heads/release/v1",
    );
  });
});

describe("TA012 decodeCommitTaskInput forbidden overrides (#4-8)", () => {
  it("rejects caller override fields", () => {
    const prepared = prepareReadyForCommitFixture();
    const base = commitTaskInput(prepared);
    for (const banned of [
      "repositoryRoot",
      "targetRef",
      "baseRevision",
      "commitMessage",
      "author",
      "committer",
      "acceptedRevision",
      "workspacePath",
    ] as const) {
      assert.throws(
        () =>
          decodeCommitTaskInput({
            ...base,
            [banned]: "attacker-value",
          }),
        (err: unknown) =>
          err instanceof DecodeError && err.message.includes(banned),
      );
    }
  });

  it("also rejects banned fields on Activity input", () => {
    const prepared = prepareReadyForCommitFixture();
    const base = commitAcceptedRevisionInput(prepared);
    assert.throws(
      () =>
        decodeCommitAcceptedRevisionInput({
          ...base,
          targetRef: "refs/heads/evil",
        }),
      DecodeError,
    );
  });
});

describe("TA012 commit Activity scope (#9-11)", () => {
  it("rejects wrong sourceWorkflowId vs repository/task (#9)", () => {
    const prepared = prepareReadyForCommitFixture();
    assert.throws(
      () =>
        verifyTrustedCommitActivityScope({
          namespace: TA012_NAMESPACE,
          commitWorkflowId: prepared.commitWorkflowId,
          sourceWorkflowId: "lewo:v1:other-repo:other-task",
          sourceFirstExecutionRunId: prepared.sourceFirstExecutionRunId,
          readyForCommit: prepared.readyForCommit,
          configuredRepositoryKey: TA012_REPO_KEY,
        }),
      (err: unknown) =>
        isCommitBoundaryError(err) &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("rejects wrong sourceFirstExecutionRunId / commit workflowId (#10)", () => {
    const prepared = prepareReadyForCommitFixture();
    const wrongRun = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    assert.throws(
      () =>
        verifyTrustedCommitActivityScope({
          namespace: TA012_NAMESPACE,
          commitWorkflowId: buildCommitWorkflowId(wrongRun),
          sourceWorkflowId: prepared.sourceWorkflowId,
          sourceFirstExecutionRunId: prepared.sourceFirstExecutionRunId,
          readyForCommit: prepared.readyForCommit,
          configuredRepositoryKey: TA012_REPO_KEY,
        }),
      (err: unknown) =>
        isCommitBoundaryError(err) &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("rejects cross-scope ReadyForCommit (#11)", () => {
    const prepared = prepareReadyForCommitFixture();
    const foreignScope = brandExecutionScopeKey(
      "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ",
    );
    assert.throws(
      () =>
        verifyTrustedCommitActivityScope({
          namespace: TA012_NAMESPACE,
          commitWorkflowId: prepared.commitWorkflowId,
          sourceWorkflowId: prepared.sourceWorkflowId,
          sourceFirstExecutionRunId: prepared.sourceFirstExecutionRunId,
          readyForCommit: {
            ...prepared.readyForCommit,
            executionScopeKey: foreignScope,
            implementation: {
              ...prepared.implementation,
              executionScopeKey: foreignScope,
            },
            review: {
              ...prepared.review,
              executionScopeKey: foreignScope,
            },
          },
          configuredRepositoryKey: TA012_REPO_KEY,
        }),
      (err: unknown) =>
        isCommitBoundaryError(err) &&
        err.code === "orchestration_invariant_failed",
    );
  });
});

describe("TA012 ReadyForCommit provenance (#12-13)", () => {
  it("tampered acceptedRevision fails closed (#12)", () => {
    const prepared = prepareReadyForCommitFixture();
    const bad = {
      ...prepared.readyForCommit,
      acceptedRevision: "ffffffffffffffffffffffffffffffffffffffff" as const,
    };
    assert.equal(
      reverifyReadyForCommitProvenance(bad),
      "review_revision_mismatch",
    );
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(commitAcceptedRevisionInput(prepared, {
        readyForCommit: bad,
      })),
      "review_revision_mismatch",
    );
  });

  it("acceptedRevision != reviewedTreeRevision → review_revision_mismatch (#13)", () => {
    const prepared = prepareReadyForCommitFixture();
    const bad = {
      ...prepared.readyForCommit,
      review: {
        ...prepared.review,
        reviewedTreeRevision:
          "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee" as const,
      },
    };
    assert.equal(
      reverifyReadyForCommitProvenance(bad),
      "review_revision_mismatch",
    );
  });
});

describe("TA012 authorization / artifact / evidence tamper (#14-20)", () => {
  it("authorization digest tamper → artifact_digest_mismatch (#14)", () => {
    const prepared = prepareReadyForCommitFixture();
    tamperAuthorizationField({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
      mutate: (auth) => {
        auth.createdForTaskKey = "tampered-task";
      },
    });
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(commitAcceptedRevisionInput(prepared)),
      "artifact_digest_mismatch",
    );
  });

  it("wrong expected authorization digest → artifact_digest_mismatch (#15)", () => {
    const prepared = prepareReadyForCommitFixture();
    const bad = {
      ...prepared.readyForCommit,
      review: {
        ...prepared.review,
        reviewedSnapshotAuthorizationDigest: brandAuthorizationDigest(
          `sha256:${"ab".repeat(32)}`,
        ),
      },
    };
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(
        commitAcceptedRevisionInput(prepared, { readyForCommit: bad }),
      ),
      "artifact_digest_mismatch",
    );
  });

  it("wrong snapshotId → fail closed before ref mutation", () => {
    const prepared = prepareReadyForCommitFixture();
    const before = gitRevParse(prepared.repoRoot, TA012_TARGET_REF);
    const bad = {
      ...prepared.readyForCommit,
      review: {
        ...prepared.review,
        reviewedSnapshotId: `rs1.${"0".repeat(64)}`,
      },
    };
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(
        commitAcceptedRevisionInput(prepared, { readyForCommit: bad }),
      ),
      "commit_authorization_invalid",
    );
    assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), before);
  });

  it("mutated authorization.objectRef.treeRevision → review_revision_mismatch", () => {
    const prepared = prepareReadyForCommitFixture();
    const before = gitRevParse(prepared.repoRoot, TA012_TARGET_REF);
    rewriteAuthorizationWithDigest({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
      mutate: (auth) => {
        const objectRef = auth.objectRef as Record<string, unknown>;
        objectRef.treeRevision = "ffffffffffffffffffffffffffffffffffffffff";
      },
    });
    const abs = authorizePath({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
    });
    const stored = JSON.parse(fs.readFileSync(abs, "utf8")) as {
      authorizationDigest: string;
    };
    const bad = {
      ...prepared.readyForCommit,
      review: {
        ...prepared.review,
        reviewedSnapshotAuthorizationDigest: brandAuthorizationDigest(
          stored.authorizationDigest as `sha256:${string}`,
        ),
      },
    };
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(
        commitAcceptedRevisionInput(prepared, { readyForCommit: bad }),
      ),
      "review_revision_mismatch",
    );
    assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), before);
  });

  it("mutated authorization.objectRef.contentDigest → commit_authorization_invalid", () => {
    const prepared = prepareReadyForCommitFixture();
    const before = gitRevParse(prepared.repoRoot, TA012_TARGET_REF);
    rewriteAuthorizationWithDigest({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
      mutate: (auth) => {
        const objectRef = auth.objectRef as Record<string, unknown>;
        objectRef.contentDigest = `sha256:${"cd".repeat(32)}`;
      },
    });
    const abs = authorizePath({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
    });
    const stored = JSON.parse(fs.readFileSync(abs, "utf8")) as {
      authorizationDigest: string;
    };
    const bad = {
      ...prepared.readyForCommit,
      review: {
        ...prepared.review,
        reviewedSnapshotAuthorizationDigest: brandAuthorizationDigest(
          stored.authorizationDigest as `sha256:${string}`,
        ),
      },
    };
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(
        commitAcceptedRevisionInput(prepared, { readyForCommit: bad }),
      ),
      "commit_authorization_invalid",
    );
    assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), before);
  });

  it("mutated sourceWorkspaceRef → commit_authorization_invalid", () => {
    const prepared = prepareReadyForCommitFixture();
    const before = gitRevParse(prepared.repoRoot, TA012_TARGET_REF);
    rewriteAuthorizationWithDigest({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
      mutate: (auth) => {
        auth.sourceWorkspaceRef = { id: "ws1." + "c".repeat(64) };
      },
    });
    const abs = authorizePath({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
    });
    const stored = JSON.parse(fs.readFileSync(abs, "utf8")) as {
      authorizationDigest: string;
    };
    const bad = {
      ...prepared.readyForCommit,
      review: {
        ...prepared.review,
        reviewedSnapshotAuthorizationDigest: brandAuthorizationDigest(
          stored.authorizationDigest as `sha256:${string}`,
        ),
      },
    };
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(
        commitAcceptedRevisionInput(prepared, { readyForCommit: bad }),
      ),
      "commit_authorization_invalid",
    );
    assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), before);
  });

  it("mutated sourceBaseRevision without digest update → artifact_digest_mismatch", () => {
    const prepared = prepareReadyForCommitFixture();
    const before = gitRevParse(prepared.repoRoot, TA012_TARGET_REF);
    tamperAuthorizationField({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
      mutate: (auth) => {
        auth.sourceBaseRevision = "dddddddddddddddddddddddddddddddddddddddd";
      },
    });
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(commitAcceptedRevisionInput(prepared)),
      "artifact_digest_mismatch",
    );
    assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), before);
  });

  it("mutated sourceBaseRevision with digest ≠ tombstone → commit_authorization_invalid", () => {
    const prepared = prepareReadyForCommitFixture();
    const before = gitRevParse(prepared.repoRoot, TA012_TARGET_REF);
    const forged = advanceHeadToNewCommit(prepared.repoRoot, "forged-base");
    // Reset branch to original base for commit attempt
    spawnSync("git", ["update-ref", TA012_TARGET_REF, prepared.baseRevision], {
      cwd: prepared.repoRoot,
    });
    rewriteAuthorizationWithDigest({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
      mutate: (auth) => {
        auth.sourceBaseRevision = forged;
      },
    });
    const abs = authorizePath({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
    });
    const stored = JSON.parse(fs.readFileSync(abs, "utf8")) as {
      authorizationDigest: string;
    };
    const bad = {
      ...prepared.readyForCommit,
      review: {
        ...prepared.review,
        reviewedSnapshotAuthorizationDigest: brandAuthorizationDigest(
          stored.authorizationDigest as `sha256:${string}`,
        ),
      },
    };
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(
        commitAcceptedRevisionInput(prepared, { readyForCommit: bad }),
      ),
      "commit_authorization_invalid",
    );
    assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), before);
  });

  it("mutated sourceRepositoryKey → fail closed", () => {
    const prepared = prepareReadyForCommitFixture();
    const before = gitRevParse(prepared.repoRoot, TA012_TARGET_REF);
    rewriteAuthorizationWithDigest({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
      mutate: (auth) => {
        auth.sourceRepositoryKey = "other-repo-key";
      },
    });
    const abs = authorizePath({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
    });
    const stored = JSON.parse(fs.readFileSync(abs, "utf8")) as {
      authorizationDigest: string;
    };
    const bad = {
      ...prepared.readyForCommit,
      review: {
        ...prepared.review,
        reviewedSnapshotAuthorizationDigest: brandAuthorizationDigest(
          stored.authorizationDigest as `sha256:${string}`,
        ),
      },
    };
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(
        commitAcceptedRevisionInput(prepared, { readyForCommit: bad }),
      ),
      "orchestration_invariant_failed",
    );
    assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), before);
  });

  it("missing retained authorization → commit_authorization_invalid (#16)", () => {
    const prepared = prepareReadyForCommitFixture();
    const authPath = authorizePath({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
    });
    fs.chmodSync(authPath, 0o600);
    fs.unlinkSync(authPath);
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(commitAcceptedRevisionInput(prepared)),
      "commit_authorization_invalid",
    );
  });

  it("implementation artifact bytes tampered → artifact_digest_mismatch (#17)", () => {
    const prepared = prepareReadyForCommitFixture();
    const p = artifactBytesPath({
      layout: prepared.layout,
      scope: prepared.scope,
      artifactRef: prepared.implementation.report.ref,
    });
    tamperFileBytes(p, "mutated-impl");
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(commitAcceptedRevisionInput(prepared)),
      "artifact_digest_mismatch",
    );
  });

  it("review artifact bytes tampered → artifact_digest_mismatch (#18)", () => {
    const prepared = prepareReadyForCommitFixture();
    const p = artifactBytesPath({
      layout: prepared.layout,
      scope: prepared.scope,
      artifactRef: prepared.review.review.ref,
    });
    tamperFileBytes(p, "mutated-review");
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(commitAcceptedRevisionInput(prepared)),
      "artifact_digest_mismatch",
    );
  });

  it("evidence item bytes tampered → artifact_digest_mismatch (#19)", () => {
    const prepared = prepareReadyForCommitFixture();
    const evidenceItem =
      prepared.implementation.reviewerEvidenceSet.payload.items[0]!;
    const p = artifactBytesPath({
      layout: prepared.layout,
      scope: prepared.scope,
      artifactRef: evidenceItem.ref,
    });
    tamperFileBytes(p, "mutated-evidence");
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(commitAcceptedRevisionInput(prepared)),
      "artifact_digest_mismatch",
    );
  });

  it("ReviewerEvidenceSet digest field changed → commit_authorization_invalid (#20)", () => {
    const prepared = prepareReadyForCommitFixture();
    const badDigest = decodeEvidenceSetDigest(`sha256:${"cd".repeat(32)}`);
    const bad = {
      ...prepared.readyForCommit,
      implementation: {
        ...prepared.implementation,
        reviewerEvidenceSet: {
          ...prepared.implementation.reviewerEvidenceSet,
          digest: badDigest,
        },
      },
      review: {
        ...prepared.review,
        reviewedEvidenceSetDigest: badDigest,
      },
    };
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(
        commitAcceptedRevisionInput(prepared, { readyForCommit: bad }),
      ),
      "commit_authorization_invalid",
    );
  });
});

describe("TA012 cleanup tombstone / authorization v2 base binding (#21-23)", () => {
  it("authorization v1 cannot authorize commit", () => {
    const prepared = prepareReadyForCommitFixture();
    overwriteAuthorizationAsV1({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
    });
    const abs = authorizePath({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
    });
    const stored = JSON.parse(fs.readFileSync(abs, "utf8")) as {
      authorizationDigest: string;
    };
    const bad = {
      ...prepared.readyForCommit,
      review: {
        ...prepared.review,
        reviewedSnapshotAuthorizationDigest: brandAuthorizationDigest(
          stored.authorizationDigest as `sha256:${string}`,
        ),
      },
    };
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(
        commitAcceptedRevisionInput(prepared, { readyForCommit: bad }),
      ),
      "commit_authorization_invalid",
    );
  });

  it("authorization v2 happy commit uses sourceBaseRevision as parent", () => {
    const prepared = prepareReadyForCommitFixture();
    const abs = authorizePath({
      layout: prepared.layout,
      scope: prepared.scope,
      snapshotId: prepared.review.reviewedSnapshotId,
    });
    const stored = JSON.parse(fs.readFileSync(abs, "utf8")) as {
      authorization: ReviewSnapshotAuthorizationPayloadV2;
    };
    assert.equal(
      stored.authorization.schemaVersion,
      "review-snapshot-authorization/2",
    );
    assert.equal(stored.authorization.sourceBaseRevision, prepared.baseRevision);
    assert.equal(stored.authorization.sourceRepositoryKey, TA012_REPO_KEY);
    assert.equal(
      sha256AuthorizationDigest(stored.authorization),
      prepared.review.reviewedSnapshotAuthorizationDigest,
    );

    const service = makeCommitService(prepared.config);
    const result = service.commitAcceptedRevision(
      commitAcceptedRevisionInput(prepared),
    );
    assert.equal(result.outcome, "committed");
    if (result.outcome === "committed") {
      assert.equal(result.baseRevision, prepared.baseRevision);
      const meta = readCommitMetadata(prepared.repoRoot, result.commitRevision);
      assert.equal(meta.parents[0], prepared.baseRevision);
    }
  });

  it("v1 tombstone cannot authorize commit (#21)", () => {
    const prepared = prepareReadyForCommitFixture();
    overwriteCleanupTombstoneV1({
      layout: prepared.layout,
      scope: prepared.scope,
      workspaceRef: prepared.workspaceRef,
    });
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(commitAcceptedRevisionInput(prepared)),
      "commit_authorization_invalid",
    );
  });

  it("v2 tombstone persists original baseRevision (#22)", () => {
    const prepared = prepareReadyForCommitFixture();
    const raw = readCleanupTombstoneRaw({
      layout: prepared.layout,
      scope: prepared.scope,
      workspaceRef: prepared.workspaceRef,
    }) as {
      schemaVersion: string;
      baseRevision: string;
      repositoryKey: string;
    };
    assert.equal(raw.schemaVersion, "workspace-cleanup/2");
    assert.equal(raw.baseRevision, prepared.baseRevision);
    assert.equal(raw.repositoryKey, TA012_REPO_KEY);
  });

  it("forged tombstone baseRevision alone is rejected", () => {
    const prepared = prepareReadyForCommitFixture();
    const forged = advanceHeadToNewCommit(prepared.repoRoot, "tombstone-forge");
    spawnSync("git", ["update-ref", TA012_TARGET_REF, prepared.baseRevision], {
      cwd: prepared.repoRoot,
    });
    overwriteCleanupTombstoneBaseRevision({
      layout: prepared.layout,
      scope: prepared.scope,
      workspaceRef: prepared.workspaceRef,
      baseRevision: forged,
    });
    const before = gitRevParse(prepared.repoRoot, TA012_TARGET_REF);
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(commitAcceptedRevisionInput(prepared)),
      "commit_authorization_invalid",
    );
    assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), before);
  });

  it("forged tombstone base + moved branch still rejected", () => {
    const prepared = prepareReadyForCommitFixture();
    const forged = advanceHeadToNewCommit(prepared.repoRoot, "tombstone-move");
    overwriteCleanupTombstoneBaseRevision({
      layout: prepared.layout,
      scope: prepared.scope,
      workspaceRef: prepared.workspaceRef,
      baseRevision: forged,
    });
    assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), forged);
    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(commitAcceptedRevisionInput(prepared)),
      "commit_authorization_invalid",
    );
    assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), forged);
  });

  it("repository config mismatch (#23)", () => {
    const prepared = prepareReadyForCommitFixture();
    const service = makeCommitService({
      ...prepared.config,
      capabilities: {
        ...prepared.config.capabilities,
        repository: {
          ...prepared.config.capabilities.repository,
          repositoryKey: "other-configured-repo",
        },
      },
    });
    assertFailed(
      service.commitAcceptedRevision(commitAcceptedRevisionInput(prepared)),
      "orchestration_invariant_failed",
    );
  });
});

describe("TA012 worker options (#34-35)", () => {
  it("commit Worker is Activity-only on agent-commit (#34)", () => {
    const prepared = prepareReadyForCommitFixture();
    const service = makeCommitService(prepared.config);
    const options = buildCommitWorkerOptions({
      connection: {} as never,
      namespace: TA012_NAMESPACE,
      activities: createCommitActivities(service),
    });
    assertCommitWorkerIsActivityOnly(options);
    assert.equal(options.taskQueue, TASK_QUEUES.commit);
    assert.equal(TASK_QUEUES.commit, "agent-commit");
  });

  it("orchestration Worker remains Workflow-only (#35)", () => {
    const options = buildOrchestrationWorkerOptions({
      connection: {} as never,
      namespace: TA012_NAMESPACE,
      workflowsPath: "/tmp/fake-workflows.js",
    });
    assertOrchestrationWorkerIsWorkflowOnly(options);
    assert.equal(options.taskQueue, TASK_QUEUES.orchestration);
  });
});

describe("TA012 happy commit + message/author/parent (#1 unit, #29-32, #2/#40)", () => {
  it("commits exact accepted tree with trusted message/author/one parent", () => {
    const prepared = prepareReadyForCommitFixture();
    assert.equal(fs.existsSync(prepared.worktreeAbs), false);

    const service = makeCommitService(prepared.config);
    const input = commitAcceptedRevisionInput(prepared);
    const result = service.commitAcceptedRevision(input);

    assert.equal(result.outcome, "committed");
    if (result.outcome !== "committed") {
      throw new Error("unreachable");
    }
    assert.equal(result.acceptedRevision, prepared.acceptedRevision);
    assert.equal(result.baseRevision, prepared.baseRevision);
    assert.equal(result.targetRef, TA012_TARGET_REF);
    assert.equal(result.disposition, "created");

    const head = gitRevParse(prepared.repoRoot, TA012_TARGET_REF);
    assert.equal(head, result.commitRevision);

    const meta = readCommitMetadata(prepared.repoRoot, result.commitRevision);
    assert.equal(meta.tree, prepared.acceptedRevision);
    assert.equal(meta.parents.length, 1);
    assert.equal(meta.parents[0], prepared.baseRevision);

    const expectedMessage = buildTrustedCommitMessage({
      taskKey: TA012_TASK_KEY,
      executionScopeKey: prepared.scope,
      acceptedRevision: prepared.acceptedRevision,
    });
    assert.equal(meta.message, expectedMessage);
    assert.equal(
      meta.author,
      `${TA012_AUTHOR_NAME} <${TA012_AUTHOR_EMAIL}> ${input.commitTimestampUnixSeconds} +0000`,
    );
    assert.equal(
      meta.committer,
      `${TA012_AUTHOR_NAME} <${TA012_AUTHOR_EMAIL}> ${input.commitTimestampUnixSeconds} +0000`,
    );
  });

  it("worktree removed still commits via snapshot (#2, #40)", () => {
    const prepared = prepareReadyForCommitFixture();
    assert.equal(fs.existsSync(prepared.worktreeAbs), false);
    const service = makeCommitService(prepared.config);
    const result = service.commitAcceptedRevision(
      commitAcceptedRevisionInput(prepared),
    );
    assert.equal(result.outcome, "committed");
    if (result.outcome === "committed") {
      assert.equal(result.acceptedRevision, prepared.acceptedRevision);
    }
  });
});

describe("TA012 crash windows / idempotency (#25-28, #31)", () => {
  it("retry after commit object before update-ref uses same OID (#25, #31)", () => {
    const prepared = prepareReadyForCommitFixture();
    let firstOid: string | undefined;
    let crashOnce = true;
    const service = makeCommitService(prepared.config, {
      beforeUpdateRef: (commitOid) => {
        if (crashOnce) {
          crashOnce = false;
          firstOid = commitOid;
          throw new Error("injected crash before update-ref");
        }
      },
    });
    const input = commitAcceptedRevisionInput(prepared);
    assert.throws(() => service.commitAcceptedRevision(input), /injected crash/);
    assert.ok(firstOid);

    const retry = service.commitAcceptedRevision(input);
    assert.equal(retry.outcome, "committed");
    if (retry.outcome === "committed") {
      assert.equal(retry.commitRevision, firstOid);
      assert.equal(retry.disposition, "created");
    }
  });

  it("retry after update-ref before persist recovers (#26)", () => {
    const prepared = prepareReadyForCommitFixture();
    let firstOid: string | undefined;
    let crashOnce = true;
    const service = makeCommitService(prepared.config, {
      afterUpdateRef: (commitOid) => {
        if (crashOnce) {
          crashOnce = false;
          firstOid = commitOid;
          throw new Error("injected crash after update-ref");
        }
      },
    });
    const input = commitAcceptedRevisionInput(prepared);
    assert.throws(
      () => service.commitAcceptedRevision(input),
      /injected crash after update-ref/,
    );
    assert.ok(firstOid);
    assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), firstOid);

    // No successful idempotency result persisted yet — beginOrReuse should not reuse.
    const retry = service.commitAcceptedRevision(input);
    assert.equal(retry.outcome, "committed");
    if (retry.outcome === "committed") {
      assert.equal(retry.commitRevision, firstOid);
      assert.equal(retry.disposition, "recovered");
      assert.equal(retry.baseRevision, prepared.baseRevision);
      const meta = readCommitMetadata(prepared.repoRoot, retry.commitRevision);
      assert.equal(meta.tree, prepared.acceptedRevision);
      assert.equal(meta.parents.length, 1);
      assert.equal(meta.parents[0], prepared.baseRevision);
    }
    // Exactly one branch commit tip (deterministic OID, no second commit).
    assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), firstOid);
  });

  it("same key + different canonical input digest fails closed (#27)", () => {
    const prepared = prepareReadyForCommitFixture();
    const service = makeCommitService(prepared.config);
    const first = service.commitAcceptedRevision(
      commitAcceptedRevisionInput(prepared, { commitTimestampUnixSeconds: 100 }),
    );
    assert.equal(first.outcome, "committed");

    assert.throws(
      () =>
        service.commitAcceptedRevision(
          commitAcceptedRevisionInput(prepared, {
            commitTimestampUnixSeconds: 200,
          }),
        ),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("cached successful commit output reuses safely (#28)", () => {
    const prepared = prepareReadyForCommitFixture();
    const service = makeCommitService(prepared.config);
    const input = commitAcceptedRevisionInput(prepared);
    const first = service.commitAcceptedRevision(input);
    const second = service.commitAcceptedRevision(input);
    assert.deepEqual(second, first);
    assert.equal(first.outcome, "committed");
  });
});

describe("TA012 commit authority freeze across retries", () => {
  function crashAfterCommitObjectBeforeRef(config: CommitRuntimeConfig) {
    let firstOid: string | undefined;
    let crashOnce = true;
    const service = makeCommitService(config, {
      beforeUpdateRef: (commitOid) => {
        if (crashOnce) {
          crashOnce = false;
          firstOid = commitOid;
          throw new Error("injected crash before update-ref");
        }
      },
    });
    return { service, getFirstOid: () => firstOid };
  }

  it("crash before ref → identical config retry → same OID → success", () => {
    const prepared = prepareReadyForCommitFixture();
    const { service, getFirstOid } = crashAfterCommitObjectBeforeRef(
      prepared.config,
    );
    const input = commitAcceptedRevisionInput(prepared);
    assert.throws(() => service.commitAcceptedRevision(input), /injected crash/);
    const firstOid = getFirstOid();
    assert.ok(firstOid);
    assert.equal(
      gitRevParse(prepared.repoRoot, TA012_TARGET_REF),
      prepared.baseRevision,
    );

    const retry = service.commitAcceptedRevision(input);
    assert.equal(retry.outcome, "committed");
    if (retry.outcome === "committed") {
      assert.equal(retry.commitRevision, firstOid);
    }
    assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), firstOid);
  });

  it("crash before ref → changed authorName → orchestration_invariant_failed; ref unchanged", () => {
    const prepared = prepareReadyForCommitFixture();
    const { service } = crashAfterCommitObjectBeforeRef(prepared.config);
    const input = commitAcceptedRevisionInput(prepared);
    assert.throws(() => service.commitAcceptedRevision(input), /injected crash/);
    assert.equal(
      gitRevParse(prepared.repoRoot, TA012_TARGET_REF),
      prepared.baseRevision,
    );

    const drifted = makeCommitService({
      ...prepared.config,
      authorName: "Drifted Author",
    });
    assert.throws(
      () => drifted.commitAcceptedRevision(input),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
    assert.equal(
      gitRevParse(prepared.repoRoot, TA012_TARGET_REF),
      prepared.baseRevision,
    );
  });

  it("crash before ref → changed committer identity → orchestration_invariant_failed; ref unchanged", () => {
    const prepared = prepareReadyForCommitFixture();
    const { service } = crashAfterCommitObjectBeforeRef(prepared.config);
    const input = commitAcceptedRevisionInput(prepared);
    assert.throws(() => service.commitAcceptedRevision(input), /injected crash/);

    const drifted = makeCommitService({
      ...prepared.config,
      committerName: "Drifted Committer",
      committerEmail: "drifted-committer@lewo.test",
    });
    assert.throws(
      () => drifted.commitAcceptedRevision(input),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
    assert.equal(
      gitRevParse(prepared.repoRoot, TA012_TARGET_REF),
      prepared.baseRevision,
    );
  });

  it("crash before ref → changed targetRef → orchestration_invariant_failed; neither ref mutated", () => {
    const prepared = prepareReadyForCommitFixture();
    const altRef = "refs/heads/ta012-alt";
    // Create alternate heads ref at the same base tip.
    const createAlt = spawnSync(
      "git",
      ["update-ref", altRef, prepared.baseRevision],
      {
        cwd: prepared.repoRoot,
        encoding: "utf8",
        env: {
          PATH: process.env.PATH,
          HOME: process.env.HOME,
          LANG: "C",
          LC_ALL: "C",
          GIT_TERMINAL_PROMPT: "0",
        },
      },
    );
    assert.equal(createAlt.status, 0, createAlt.stderr);

    const { service } = crashAfterCommitObjectBeforeRef(prepared.config);
    const input = commitAcceptedRevisionInput(prepared);
    assert.throws(() => service.commitAcceptedRevision(input), /injected crash/);

    const drifted = makeCommitService({
      ...prepared.config,
      targetRef: altRef,
    });
    assert.throws(
      () => drifted.commitAcceptedRevision(input),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
    assert.equal(
      gitRevParse(prepared.repoRoot, TA012_TARGET_REF),
      prepared.baseRevision,
    );
    assert.equal(gitRevParse(prepared.repoRoot, altRef), prepared.baseRevision);
  });

  it("same idempotency key + changed trusted commit message → orchestration_invariant_failed", () => {
    const prepared = prepareReadyForCommitFixture();
    let crashOnce = true;
    const service = makeCommitService(prepared.config, {
      beforeUpdateRef: () => {
        if (crashOnce) {
          crashOnce = false;
          throw new Error("injected crash before update-ref");
        }
      },
    });
    const input = commitAcceptedRevisionInput(prepared);
    assert.throws(() => service.commitAcceptedRevision(input), /injected crash/);

    const drifted = makeCommitService(prepared.config, {
      rewriteTrustedCommitMessage: (message) => `${message}\nLEWO-Drift: 1\n`,
    });
    assert.throws(
      () => drifted.commitAcceptedRevision(input),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
    assert.equal(
      gitRevParse(prepared.repoRoot, TA012_TARGET_REF),
      prepared.baseRevision,
    );
  });

  it("same idempotency key + unchanged semantic authority → ordinary recovery unchanged", () => {
    const prepared = prepareReadyForCommitFixture();
    let firstOid: string | undefined;
    let crashOnce = true;
    const service = makeCommitService(prepared.config, {
      beforeUpdateRef: (commitOid) => {
        if (crashOnce) {
          crashOnce = false;
          firstOid = commitOid;
          throw new Error("injected crash before update-ref");
        }
      },
    });
    const input = commitAcceptedRevisionInput(prepared);
    assert.throws(() => service.commitAcceptedRevision(input), /injected crash/);

    // Fresh service instance with identical config (worker restart simulation).
    const restarted = makeCommitService(prepared.config);
    const retry = restarted.commitAcceptedRevision(input);
    assert.equal(retry.outcome, "committed");
    if (retry.outcome === "committed") {
      assert.equal(retry.commitRevision, firstOid);
    }
  });

  it("afterUpdateRef crash → identical config retry → recovered", () => {
    const prepared = prepareReadyForCommitFixture();
    let firstOid: string | undefined;
    let crashOnce = true;
    const service = makeCommitService(prepared.config, {
      afterUpdateRef: (commitOid) => {
        if (crashOnce) {
          crashOnce = false;
          firstOid = commitOid;
          throw new Error("injected crash after update-ref");
        }
      },
    });
    const input = commitAcceptedRevisionInput(prepared);
    assert.throws(
      () => service.commitAcceptedRevision(input),
      /injected crash after update-ref/,
    );
    assert.ok(firstOid);

    const restarted = makeCommitService(prepared.config);
    const retry = restarted.commitAcceptedRevision(input);
    assert.equal(retry.outcome, "committed");
    if (retry.outcome === "committed") {
      assert.equal(retry.commitRevision, firstOid);
      assert.equal(retry.disposition, "recovered");
    }
    assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), firstOid);
  });
});

describe("TA012 commit Activity schedule options", () => {
  it("startToCloseTimeout retained; heartbeatTimeout absent", () => {
    const opts = commitAcceptedRevisionActivityOptions();
    assert.equal(opts.startToCloseTimeout, "10m");
    assert.equal(
      Object.prototype.hasOwnProperty.call(opts, "heartbeatTimeout"),
      false,
    );
    assert.equal(
      COMMIT_ACCEPTED_REVISION_START_TO_CLOSE_TIMEOUT,
      opts.startToCloseTimeout,
    );
  });
});

describe("TA012 retry policy uniqueness", () => {
  it("NON_RETRYABLE_BOUNDARY_FAILURE_TYPES has unique entries", () => {
    const list = [...NON_RETRYABLE_BOUNDARY_FAILURE_TYPES];
    assert.equal(list.length, new Set(list).size);
    for (const code of [
      "commit_source_not_ready",
      "commit_authorization_invalid",
      "commit_ref_conflict",
      "commit_tree_unavailable",
      "commit_failed_technical",
    ]) {
      assert.ok(list.includes(code as never));
    }
  });
});
describe("TA012 ref conflict (#3, #39)", () => {
  it("different target HEAD after acceptance → commit_ref_conflict, no mutation", () => {
    const prepared = prepareReadyForCommitFixture();
    const before = gitRevParse(prepared.repoRoot, TA012_TARGET_REF);
    assert.equal(before, prepared.baseRevision);
    const foreign = advanceHeadToNewCommit(prepared.repoRoot, "foreign advance");
    assert.notEqual(foreign, prepared.baseRevision);

    const service = makeCommitService(prepared.config);
    assertFailed(
      service.commitAcceptedRevision(commitAcceptedRevisionInput(prepared)),
      "commit_ref_conflict",
    );
    assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), foreign);
  });
});

describe("TA012 no push (#33)", () => {
  it("git-commit module and CommitService do not invoke git push", () => {
    const gitCommitSrc = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/commit/git-commit.ts"),
      "utf8",
    );
    // Exclude `parents.push` array method — no git push command.
    assert.equal(/\bgit\s+push\b|"push"/.test(gitCommitSrc), false);
    assert.equal(
      /\bpush\b/.test(gitCommitSrc.replace(/parents\.push/g, "")),
      false,
    );

    const prepared = prepareReadyForCommitFixture();
    const service = makeCommitService(prepared.config);
    const result = service.commitAcceptedRevision(
      commitAcceptedRevisionInput(prepared),
    );
    assert.equal(result.outcome, "committed");
    if (result.outcome !== "committed") {
      throw new Error("unreachable");
    }
    const tip = gitCatFileCommit(prepared.repoRoot, result.commitRevision);
    assert.match(tip, /^tree /);
  });
});

describe("TA012 CommitService is constructible via activities factory", () => {
  it("createCommitActivities binds CommitService", () => {
    const prepared = prepareReadyForCommitFixture();
    const activities = createCommitActivities(
      new CommitService({ config: prepared.config }),
    );
    assert.equal(typeof activities.commitAcceptedRevision, "function");
    assert.equal(typeof activities.proveCheckedOutTargetCoherent, "function");
  });
});
