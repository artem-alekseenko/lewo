import assert from "node:assert/strict";
import fs from "node:fs";
import { describe, it } from "node:test";
import {
  canonicalizeReviewSnapshotAuthorizationPayload,
  sha256AuthorizationDigest,
} from "../src/canonical/review-snapshot-authorization.js";
import type {
  ReviewSnapshotAuthorizationPayload,
} from "../src/contracts/review.js";
import { DecodeError } from "../src/decode/errors.js";
import { decodeArtifactRef } from "../src/decode/artifacts.js";
import {
  brandArtifactDigest,
  decodeAuthorizationDigest,
  decodeSnapshotContentDigest,
} from "../src/decode/digests.js";
import { OrchestrationBoundaryError } from "../src/storage/errors.js";
import { deriveSnapshotObjectId } from "../src/storage/opaque-id.js";
import { hashToSafeFileStem } from "../src/storage/opaque-id.js";
import { resolveContainedPath } from "../src/storage/safe-path.js";
import { runRootSegments } from "../src/storage/layout.js";
import {
  fakeImplementationReportBinding,
  makeGitRepo,
  makeWorkspaceService,
  newCorrelationId,
  scopeFor,
  TA007_REPO_KEY,
  TA007_TASK_KEY,
  writeWorktreeFile,
} from "./helpers/ta007-fixtures.js";

describe("TA007 Snapshot + Authorization", () => {
  it("21-29. snapshot from measured tree; reuse; mutation; digests", () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const { service } = makeWorkspaceService(repoRoot);
    const correlation = newCorrelationId();
    const scope = scopeFor({
      workflowId: `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`,
      requestCorrelationId: correlation,
    });
    const workspaceRef = service.prepareWorkspace({
      repositoryKey: TA007_REPO_KEY,
      baseRevision: headCommit,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
    });
    const worktree = service.workspaceRegistry.resolve({
      workspaceRef,
      executionScopeKey: scope,
    }).absPath;
    writeWorktreeFile(worktree, "snap.txt", "v1\n");
    const measured = service.measureWorkspaceRevision({
      workspaceRef,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
      logicalImplementationAttempt: 0,
    });
    const impl = fakeImplementationReportBinding("snap");
    const snap1 = service.prepareReviewSnapshot({
      workspaceRef,
      treeRevision: measured.treeRevision,
      implementationReport: impl,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
      logicalReviewAttempt: 0,
    });
    assert.match(
      snap1.authorization.objectRef.contentDigest,
      /^sha256:[0-9a-f]{64}$/,
    );

    // 24. Retry returns same ReviewSnapshotRef (before any workspace mutation).
    const snapRetry = service.prepareReviewSnapshot({
      workspaceRef,
      treeRevision: measured.treeRevision,
      implementationReport: impl,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
      logicalReviewAttempt: 0,
    });
    assert.deepEqual(snapRetry, snap1);

    // 25. New logical review attempt → new authorization handle (same tree;
    // must run while the worktree still matches the measured TreeRevision).
    const snap2 = service.prepareReviewSnapshot({
      workspaceRef,
      treeRevision: measured.treeRevision,
      implementationReport: impl,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
      logicalReviewAttempt: 1,
    });
    assert.notEqual(
      snap2.authorization.snapshotId,
      snap1.authorization.snapshotId,
    );
    assert.equal(
      snap2.authorization.objectRef.objectId,
      snap1.authorization.objectRef.objectId,
    );

    // 22. Snapshot from measured tree remains byte-identical after workspace mutation.
    const bytesAtSnapshot = Buffer.from(
      service.snapshotObjectStore.verify(snap1.authorization.objectRef),
    );
    writeWorktreeFile(worktree, "snap.txt", "v2-mutated-after-snapshot\n");
    const bytesAfterMutation = Buffer.from(
      service.snapshotObjectStore.verify(snap1.authorization.objectRef),
    );
    assert.deepEqual(bytesAfterMutation, bytesAtSnapshot);
    // Remeasure proves workspace changed while snapshot bytes stayed fixed.
    const measuredAfter = service.measureWorkspaceRevision({
      workspaceRef,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
      logicalImplementationAttempt: 1,
    });
    assert.notEqual(measuredAfter.treeRevision, measured.treeRevision);

    // Idempotent reuse of attempt 0 still returns the frozen authorization
    // even though the mutable worktree no longer matches that TreeRevision.
    const snapRetryAfterMutation = service.prepareReviewSnapshot({
      workspaceRef,
      treeRevision: measured.treeRevision,
      implementationReport: impl,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
      logicalReviewAttempt: 0,
    });
    assert.deepEqual(snapRetryAfterMutation, snap1);

    // 26-27 / R19-R20. Different scope: measure independently; reuse object only when trees match.
    const corrB = newCorrelationId();
    const scopeB = scopeFor({
      workflowId: `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`,
      requestCorrelationId: corrB,
    });
    const wsB = service.prepareWorkspace({
      repositoryKey: TA007_REPO_KEY,
      baseRevision: headCommit,
      executionScopeKey: scopeB,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: corrB,
    });
    const wtB = service.workspaceRegistry.resolve({
      workspaceRef: wsB,
      executionScopeKey: scopeB,
    }).absPath;
    writeWorktreeFile(wtB, "snap.txt", "v1\n");
    const measuredB = service.measureWorkspaceRevision({
      workspaceRef: wsB,
      executionScopeKey: scopeB,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: corrB,
      logicalImplementationAttempt: 0,
    });
    assert.equal(measuredB.treeRevision, measured.treeRevision);
    const snapB = service.prepareReviewSnapshot({
      workspaceRef: wsB,
      treeRevision: measuredB.treeRevision,
      implementationReport: impl,
      executionScopeKey: scopeB,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: corrB,
      logicalReviewAttempt: 0,
    });
    assert.notEqual(
      snapB.authorization.snapshotId,
      snap1.authorization.snapshotId,
    );
    assert.equal(
      snapB.authorization.objectRef.objectId,
      snap1.authorization.objectRef.objectId,
    );

    // 28. Snapshot bytes mutation → artifact_digest_mismatch
    const objectPath = resolveContainedPath(
      service.capabilities.snapshotObjectsRoot,
      ["snapshots", "objects", snap1.authorization.objectRef.objectId],
      { mustExist: true },
    );
    fs.chmodSync(objectPath, 0o600);
    fs.writeFileSync(objectPath, "corrupt-snapshot-bytes");
    assert.throws(
      () => service.snapshotObjectStore.verify(snap1.authorization.objectRef),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "artifact_digest_mismatch",
    );
  });

  it("R14. SnapshotObject objectId/contentDigest mismatch rejected", () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const { service } = makeWorkspaceService(repoRoot);
    const correlation = newCorrelationId();
    const scope = scopeFor({
      workflowId: `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`,
      requestCorrelationId: correlation,
    });
    const workspaceRef = service.prepareWorkspace({
      repositoryKey: TA007_REPO_KEY,
      baseRevision: headCommit,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
    });
    const measured = service.measureWorkspaceRevision({
      workspaceRef,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
      logicalImplementationAttempt: 0,
    });
    const snap = service.prepareReviewSnapshot({
      workspaceRef,
      treeRevision: measured.treeRevision,
      implementationReport: fakeImplementationReportBinding("oid"),
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
      logicalReviewAttempt: 0,
    });
    const badObjectId = deriveSnapshotObjectId("ab".repeat(32));
    assert.notEqual(badObjectId, snap.authorization.objectRef.objectId);
    assert.throws(
      () =>
        service.snapshotObjectStore.verify({
          ...snap.authorization.objectRef,
          objectId: badObjectId,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("30-36. Authorization canonicalization + persistence verification", () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const { service } = makeWorkspaceService(repoRoot);
    const correlation = newCorrelationId();
    const scope = scopeFor({
      workflowId: `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`,
      requestCorrelationId: correlation,
    });
    const workspaceRef = service.prepareWorkspace({
      repositoryKey: TA007_REPO_KEY,
      baseRevision: headCommit,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
    });
    const measured = service.measureWorkspaceRevision({
      workspaceRef,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
      logicalImplementationAttempt: 0,
    });
    const impl = fakeImplementationReportBinding("auth");
    const snap = service.prepareReviewSnapshot({
      workspaceRef,
      treeRevision: measured.treeRevision,
      implementationReport: impl,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
      logicalReviewAttempt: 0,
    });

    assert.equal(
      snap.authorization.schemaVersion,
      "review-snapshot-authorization/2",
    );
    assert.ok(snap.authorization.schemaVersion === "review-snapshot-authorization/2");
    const auth = snap.authorization;

    const rebuilt: ReviewSnapshotAuthorizationPayload = {
      createdForLogicalReviewAttempt: auth.createdForLogicalReviewAttempt,
      createdForRequestCorrelationId: auth.createdForRequestCorrelationId,
      createdForTaskKey: auth.createdForTaskKey,
      createdForExecutionScopeKey: auth.createdForExecutionScopeKey,
      sourceImplementationReport: auth.sourceImplementationReport,
      sourceBaseRevision: auth.sourceBaseRevision,
      sourceRepositoryKey: auth.sourceRepositoryKey,
      sourceWorkspaceRef: auth.sourceWorkspaceRef,
      objectRef: auth.objectRef,
      snapshotId: auth.snapshotId,
      schemaVersion: "review-snapshot-authorization/2",
    };
    assert.equal(
      canonicalizeReviewSnapshotAuthorizationPayload(rebuilt),
      canonicalizeReviewSnapshotAuthorizationPayload(auth),
    );
    assert.equal(sha256AuthorizationDigest(rebuilt), snap.authorizationDigest);
    assert.equal(auth.sourceRepositoryKey, TA007_REPO_KEY);
    assert.equal(auth.sourceBaseRevision, headCommit);

    assert.equal(
      canonicalizeReviewSnapshotAuthorizationPayload(auth).includes(
        "authorizationDigest",
      ),
      false,
    );

    // R21. every AuthorizationDigest authority-bearing field changes digest
    const foreignScope = scopeFor({
      workflowId: `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`,
      requestCorrelationId: newCorrelationId(),
    });
    const fieldMutations: Array<() => ReviewSnapshotAuthorizationPayload> = [
      () => ({
        ...auth,
        snapshotId: "rs1." + "0".repeat(64),
      }),
      () => ({
        ...auth,
        objectRef: {
          ...auth.objectRef,
          objectId:
            "so1.deadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeef",
        },
      }),
      () => ({
        ...auth,
        objectRef: {
          ...auth.objectRef,
          treeRevision: "b".repeat(40),
        },
      }),
      () => ({
        ...auth,
        objectRef: {
          ...auth.objectRef,
          contentDigest: decodeSnapshotContentDigest(
            `sha256:${"cd".repeat(32)}`,
          ),
        },
      }),
      () => ({
        ...auth,
        sourceWorkspaceRef: {
          __brand: "WorkspaceRef",
          id: "ws1." + "c".repeat(64),
        },
      }),
      () => ({
        ...auth,
        sourceRepositoryKey: "other-repo-key",
      }),
      () => ({
        ...auth,
        sourceBaseRevision: "c".repeat(40),
      }),
      () => ({
        ...auth,
        sourceImplementationReport: {
          ...auth.sourceImplementationReport,
          ref: decodeArtifactRef("ar1." + "d".repeat(64)),
        },
      }),
      () => ({
        ...auth,
        sourceImplementationReport: {
          ...auth.sourceImplementationReport,
          digest: brandArtifactDigest(`sha256:${"ee".repeat(32)}`),
        },
      }),
      () => ({
        ...auth,
        createdForExecutionScopeKey: foreignScope,
      }),
      () => ({
        ...auth,
        createdForTaskKey: "other-task",
      }),
      () => ({
        ...auth,
        createdForRequestCorrelationId: newCorrelationId(),
      }),
      () => ({
        ...auth,
        createdForLogicalReviewAttempt: 9,
      }),
    ];
    for (const build of fieldMutations) {
      assert.notEqual(
        sha256AuthorizationDigest(build()),
        snap.authorizationDigest,
      );
    }

    assert.throws(
      () =>
        canonicalizeReviewSnapshotAuthorizationPayload({
          ...auth,
          schemaVersion: "review-snapshot-authorization/0" as never,
        }),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () =>
        canonicalizeReviewSnapshotAuthorizationPayload({
          ...auth,
          createdForLogicalReviewAttempt: 1.5 as never,
        }),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () =>
        canonicalizeReviewSnapshotAuthorizationPayload({
          ...(auth as object),
          authorizationDigest: snap.authorizationDigest,
        } as never),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () =>
        canonicalizeReviewSnapshotAuthorizationPayload({
          ...auth,
          ...({ "ignored?": true } as object),
        } as never),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () =>
        canonicalizeReviewSnapshotAuthorizationPayload({
          ...auth,
          objectRef: {
            ...auth.objectRef,
            ...({ extra: true } as object),
          } as never,
        }),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () =>
        canonicalizeReviewSnapshotAuthorizationPayload({
          ...auth,
          sourceImplementationReport: {
            ...auth.sourceImplementationReport,
            ...({ extra: true } as object),
          } as never,
        }),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () =>
        canonicalizeReviewSnapshotAuthorizationPayload({
          ...auth,
          createdForTaskKey: "BAD KEY",
        }),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () =>
        canonicalizeReviewSnapshotAuthorizationPayload({
          ...auth,
          createdForRequestCorrelationId: "not-a-uuid",
        }),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () =>
        canonicalizeReviewSnapshotAuthorizationPayload({
          ...auth,
          snapshotId: "snap-not-rs1",
        }),
      (err: unknown) => err instanceof DecodeError,
    );

    const opened = service.openReviewSnapshotAuthorization({
      executionScopeKey: scope,
      reviewSnapshotRef: snap,
    });
    assert.equal(opened.authorizationDigest, snap.authorizationDigest);

    const fileStem = hashToSafeFileStem(snap.authorization.snapshotId);
    const authPath = resolveContainedPath(
      service.capabilities.snapshotAuthorizationsRoot,
      [
        ...runRootSegments(scope),
        "snapshot-authorizations",
        `${fileStem}.json`,
      ],
      { mustExist: true },
    );
    const stored = JSON.parse(fs.readFileSync(authPath, "utf8")) as {
      authorization: ReviewSnapshotAuthorizationPayload;
      authorizationDigest: string;
    };
    stored.authorizationDigest = decodeAuthorizationDigest(
      `sha256:${"ff".repeat(32)}`,
    );
    fs.chmodSync(authPath, 0o600);
    fs.writeFileSync(authPath, `${JSON.stringify(stored)}\n`);
    assert.throws(
      () =>
        service.authorizationStore.openAndVerify({
          executionScopeKey: scope,
          snapshotId: snap.authorization.snapshotId,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "artifact_digest_mismatch",
    );

    const { service: service2 } = makeWorkspaceService(repoRoot);
    const corr2 = newCorrelationId();
    const scope2 = scopeFor({
      workflowId: `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`,
      requestCorrelationId: corr2,
    });
    const ws2 = service2.prepareWorkspace({
      repositoryKey: TA007_REPO_KEY,
      baseRevision: headCommit,
      executionScopeKey: scope2,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: corr2,
    });
    const m2 = service2.measureWorkspaceRevision({
      workspaceRef: ws2,
      executionScopeKey: scope2,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: corr2,
      logicalImplementationAttempt: 0,
    });
    const snapClean = service2.prepareReviewSnapshot({
      workspaceRef: ws2,
      treeRevision: m2.treeRevision,
      implementationReport: impl,
      executionScopeKey: scope2,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: corr2,
      logicalReviewAttempt: 0,
    });
    const stem2 = hashToSafeFileStem(snapClean.authorization.snapshotId);
    const authPath2 = resolveContainedPath(
      service2.capabilities.snapshotAuthorizationsRoot,
      [
        ...runRootSegments(scope2),
        "snapshot-authorizations",
        `${stem2}.json`,
      ],
      { mustExist: true },
    );
    const stored2 = JSON.parse(fs.readFileSync(authPath2, "utf8")) as {
      authorization: ReviewSnapshotAuthorizationPayload;
      authorizationDigest: string;
    };
    stored2.authorization = {
      ...stored2.authorization,
      createdForTaskKey: "tampered-task",
    };
    fs.chmodSync(authPath2, 0o600);
    fs.writeFileSync(authPath2, `${JSON.stringify(stored2)}\n`);
    assert.throws(
      () =>
        service2.authorizationStore.openAndVerify({
          executionScopeKey: scope2,
          snapshotId: snapClean.authorization.snapshotId,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "artifact_digest_mismatch",
    );

    assert.throws(
      () =>
        service2.openReviewSnapshotAuthorization({
          executionScopeKey: scope2,
          reviewSnapshotRef: snap,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
  });
});
