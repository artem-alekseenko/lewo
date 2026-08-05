import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import { describe, it } from "node:test";
import { digestRunReviewerInput } from "../src/canonical/activity-input.js";
import { createReviewerProvider } from "../src/reviewer/providers/index.js";
import { FakeReviewerModel } from "../src/reviewer/model.js";
import { ReviewerService } from "../src/reviewer/service.js";
import { buildReviewerInstruction } from "../src/reviewer/instruction.js";
import { decodeRunReviewerInput } from "../src/decode/reviewer-activity.js";
import { DecodeError } from "../src/decode/errors.js";
import {
  brandAuthorizationDigest,
} from "../src/decode/digests.js";
import { brandEvidenceSetDigest } from "../src/validate/hash.js";
import {
  assertValidTaskKey,
  decodeAgentReportTaskId,
} from "../src/pure/keys.js";
import {
  reviewerActivityKey,
  validateReviewActivityKey,
} from "../src/pure/activity-keys.js";
import { isOrchestrationBoundaryError } from "../src/storage/errors.js";
import { FilesystemArtifactStore } from "../src/storage/filesystem-artifact-store.js";
import { validateReviewResult } from "../src/validate/review-result.js";
import {
  assertReportValidatorWorkerIsActivityOnly,
  buildReportValidatorWorkerOptions,
} from "../src/workers/report-validator-worker-options.js";
import {
  assertReviewerWorkerIsActivityOnly,
  buildReviewerWorkerOptions,
} from "../src/workers/reviewer-worker-options.js";
import { createReportValidatorActivities } from "../src/report-validator/activities.js";
import { createReviewerActivities } from "../src/reviewer/activities.js";
import { TASK_QUEUES } from "../src/runtime/task-queues.js";
import {
  acceptedReviewResult,
  blockedImplementationReport,
  blockedReviewResult,
  changesRequiredReviewResult,
  makeReviewInput,
  memoryReader,
  REPORT_TASK_ID,
  TASK,
} from "./helpers/ta006-fixtures.js";
import {
  makeReviewerConfig,
  prepareReviewerFixture,
  reorderEvidenceSet,
  reviewerHooks,
  TA010_REPORT_TASK_ID,
  TA010_TASK_KEY,
} from "./helpers/ta010-fixtures.js";
import { writeWorktreeFile } from "./helpers/ta007-fixtures.js";

function boundary(code?: string) {
  return (err: unknown) =>
    isOrchestrationBoundaryError(err) &&
    (code === undefined || err.code === code);
}

describe("TA010 acceptance matrix", () => {
  it("split identity: taskKey=demo-task and reportTaskId=T010 coexist; grammar not weakened", async () => {
    assert.equal(decodeAgentReportTaskId("T010"), "T010");
    assert.throws(() => assertValidTaskKey("T010"), DecodeError);
    assert.throws(() => decodeAgentReportTaskId("demo-task"), DecodeError);
    assert.doesNotThrow(() => assertValidTaskKey("demo-task"));

    const f = await prepareReviewerFixture();
    assert.equal(f.implementation.taskKey, TA010_TASK_KEY);
    assert.equal(f.implementation.reportTaskId, TA010_REPORT_TASK_ID);
    const instruction = buildReviewerInstruction(f.runInput);
    assert.match(instruction, /task_id": "T010"/);
    assert.doesNotMatch(instruction, /task_id": "demo-task"/);
  });

  it("exact evidence equality allows progress (model invoked once)", async () => {
    const f = await prepareReviewerFixture();
    const envelope = await f.reviewer.runReviewer(
      f.runInput,
      reviewerHooks(f.scope),
    );
    assert.equal(f.fakeModel.invocationCount, 1);
    assert.equal(envelope.review.ref.length > 0, true);
    assert.equal(
      envelope.reviewedEvidenceSetDigest,
      f.implementation.reviewerEvidenceSet.digest,
    );
    assert.equal(envelope.sourceTaskKey, TA010_TASK_KEY);
    assert.ok(
      f.fakeModel.lastSnapshotAbsPath !== undefined &&
        !f.fakeModel.lastSnapshotAbsPath.includes("/workspaces/"),
    );
  });

  it("reordered different-but-valid evidence set → invariant; model=0; no later artifact reads required", async () => {
    const f = await prepareReviewerFixture();
    const different = reorderEvidenceSet(f.implementation.reviewerEvidenceSet);
    assert.notEqual(different.digest, f.implementation.reviewerEvidenceSet.digest);
    await assert.rejects(
      () =>
        f.reviewer.runReviewer(
          { ...f.runInput, evidenceSet: different },
          reviewerHooks(f.scope),
        ),
      boundary("orchestration_invariant_failed"),
    );
    assert.equal(f.fakeModel.invocationCount, 0);
  });

  it("stale evidence digest (items equal forged digest) → artifact_digest_mismatch; model=0", async () => {
    const f = await prepareReviewerFixture();
    const forgedDigest = brandEvidenceSetDigest(`sha256:${"ab".repeat(32)}`);
    const stale = {
      payload: f.implementation.reviewerEvidenceSet.payload,
      digest: forgedDigest,
    };
    // Force both sides to carry the same stale digest so equality passes.
    const impl = {
      ...f.implementation,
      reviewerEvidenceSet: stale,
    };
    await assert.rejects(
      () =>
        f.reviewer.runReviewer(
          { ...f.runInput, implementation: impl, evidenceSet: stale },
          reviewerHooks(f.scope),
        ),
      boundary("artifact_digest_mismatch"),
    );
    assert.equal(f.fakeModel.invocationCount, 0);
  });

  it("mutated evidence bytes → artifact_digest_mismatch; model=0", async () => {
    const f = await prepareReviewerFixture();
    const evidenceItem = f.implementation.reviewerEvidenceSet.payload.items[0]!;
    // Mutate published bytes under the binding digest.
    const pathSegments = [
      "runs",
      f.scope,
      "artifacts",
    ];
    // Use store API: republish different bytes under a new identity, then
    // replace the on-disk bytes for the existing ref via low-level overwrite.
    const abs = (f.reviewer.artifactStore as FilesystemArtifactStore).read({
      executionScopeKey: f.scope,
      ref: evidenceItem.ref,
    });
    void abs;
    // Corrupt by writing through the private path layout used by the store.
    const storeRoot = f.storageRoot;
    const { hashToSafeFileStem } = await import("../src/storage/opaque-id.js");
    const stem = hashToSafeFileStem(evidenceItem.ref);
    const file = `${storeRoot}/runs/${f.scope}/artifacts/${stem}`;
    fs.chmodSync(file, 0o644);
    fs.writeFileSync(file, Buffer.from("mutated-evidence-bytes"));
    fs.chmodSync(file, 0o440);

    await assert.rejects(
      () => f.reviewer.runReviewer(f.runInput, reviewerHooks(f.scope)),
      boundary("artifact_digest_mismatch"),
    );
    assert.equal(f.fakeModel.invocationCount, 0);
    void pathSegments;
  });

  it("duplicate / bare evidence rejected by decoder", () => {
    assert.throws(
      () =>
        decodeRunReviewerInput({
          implementation: {},
          reviewSnapshotRef: {},
          evidenceSet: [{ ref: "a", digest: `sha256:${"11".repeat(32)}` }],
          executionScopeKey: "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ",
          taskKey: "demo-task",
          requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
          logicalReviewAttempt: 0,
          renderAttempt: 0,
        }),
      DecodeError,
    );
  });

  it("cross-scope snapshot authorization rejected before model; model=0", async () => {
    const f = await prepareReviewerFixture();
    const other = await prepareReviewerFixture();
    await assert.rejects(
      () =>
        f.reviewer.runReviewer(
          {
            ...f.runInput,
            reviewSnapshotRef: other.reviewSnapshotRef,
          },
          reviewerHooks(f.scope),
        ),
      boundary("orchestration_invariant_failed"),
    );
    assert.equal(f.fakeModel.invocationCount, 0);
  });

  it("stale logical review attempt with altered auth payload → artifact_digest_mismatch (digest>invariant); model=0", async () => {
    const f = await prepareReviewerFixture();
    const staleAuth = {
      ...f.reviewSnapshotRef,
      authorization: {
        ...f.reviewSnapshotRef.authorization,
        createdForLogicalReviewAttempt: 99,
      },
    };
    // Payload altered without rehash → digest class; digest beats invariant.
    await assert.rejects(
      () =>
        f.reviewer.runReviewer(
          { ...f.runInput, reviewSnapshotRef: staleAuth, logicalReviewAttempt: 0 },
          reviewerHooks(f.scope),
        ),
      boundary("artifact_digest_mismatch"),
    );
    assert.equal(f.fakeModel.invocationCount, 0);
  });

  it("altered authorization digest → artifact_digest_mismatch; model=0", async () => {
    const f = await prepareReviewerFixture();
    const tampered = {
      ...f.reviewSnapshotRef,
      authorizationDigest: brandAuthorizationDigest(
        `sha256:${"cd".repeat(32)}`,
      ),
    };
    await assert.rejects(
      () =>
        f.reviewer.runReviewer(
          { ...f.runInput, reviewSnapshotRef: tampered },
          reviewerHooks(f.scope),
        ),
      boundary("artifact_digest_mismatch"),
    );
    assert.equal(f.fakeModel.invocationCount, 0);
  });

  it("altered snapshot object bytes → artifact_digest_mismatch; model=0", async () => {
    const f = await prepareReviewerFixture();
    const objectId = f.reviewSnapshotRef.authorization.objectRef.objectId;
    const objectPath = `${f.storageRoot}/snapshots/objects/${objectId}`;
    fs.chmodSync(objectPath, 0o644);
    fs.writeFileSync(objectPath, Buffer.from("tampered-snapshot-archive"));
    fs.chmodSync(objectPath, 0o440);
    await assert.rejects(
      () => f.reviewer.runReviewer(f.runInput, reviewerHooks(f.scope)),
      boundary("artifact_digest_mismatch"),
    );
    assert.equal(f.fakeModel.invocationCount, 0);
  });

  it("observed snapshot tree mismatch → review_revision_mismatch; model=0", async () => {
    // Genuine revision-mismatch coverage lives in ta010-boundary.test.ts
    // (auth claims other tree; snapshot bytes observe original; model=0).
    // Keep a lightweight acceptance pointer that still asserts the code.
    const f = await prepareReviewerFixture();
    const { observeTreeRevisionFromGitArchiveTar } = await import(
      "../src/reviewer/snapshot-observe.js"
    );
    const { sha256AuthorizationDigest } = await import(
      "../src/canonical/review-snapshot-authorization.js"
    );
    const { hashToSafeFileStem } = await import("../src/storage/opaque-id.js");
    writeWorktreeFile(f.worktreeAbs, "note.txt", "different tree content\n");
    const { measureTrustedTreeRevision } = await import(
      "../src/workspace/git-workspace.js"
    );
    const otherTree = measureTrustedTreeRevision(f.worktreeAbs);
    const snapshotBytes = f.reviewer.snapshotObjectStore.verify(
      f.reviewSnapshotRef.authorization.objectRef,
    );
    const observed = observeTreeRevisionFromGitArchiveTar(snapshotBytes);
    assert.equal(observed, f.treeRevision);
    assert.notEqual(observed, otherTree);

    const wrongAuthPayload = {
      ...f.reviewSnapshotRef.authorization,
      objectRef: {
        ...f.reviewSnapshotRef.authorization.objectRef,
        treeRevision: otherTree,
      },
    };
    const wrongRef = {
      authorization: wrongAuthPayload,
      authorizationDigest: sha256AuthorizationDigest(wrongAuthPayload),
    };
    const stem = hashToSafeFileStem(wrongAuthPayload.snapshotId);
    const authPath = `${f.storageRoot}/runs/${f.scope}/snapshot-authorizations/${stem}.json`;
    fs.chmodSync(authPath, 0o644);
    fs.writeFileSync(authPath, `${JSON.stringify(wrongRef)}\n`);
    fs.chmodSync(authPath, 0o440);

    const wrongImpl = {
      ...f.implementation,
      validatedTreeRevision: otherTree,
      source: { ...f.implementation.source, treeRevision: otherTree },
    };
    await assert.rejects(
      () =>
        f.reviewer.runReviewer(
          {
            ...f.runInput,
            implementation: wrongImpl,
            reviewSnapshotRef: wrongRef,
          },
          reviewerHooks(f.scope),
        ),
      boundary("review_revision_mismatch"),
    );
    assert.equal(f.fakeModel.invocationCount, 0);
  });

  it("wrong taskKey → orchestration_invariant_failed; model=0", async () => {
    const f = await prepareReviewerFixture();
    await assert.rejects(
      () =>
        f.reviewer.runReviewer(
          { ...f.runInput, taskKey: "other-task" },
          reviewerHooks(f.scope),
        ),
      boundary("orchestration_invariant_failed"),
    );
    assert.equal(f.fakeModel.invocationCount, 0);
  });

  it("wrong correlation → orchestration_invariant_failed; model=0", async () => {
    const f = await prepareReviewerFixture();
    await assert.rejects(
      () =>
        f.reviewer.runReviewer(
          {
            ...f.runInput,
            requestCorrelationId: "01234567-89ab-4cde-8901-999999999999",
          },
          reviewerHooks(f.scope),
        ),
      boundary("orchestration_invariant_failed"),
    );
    assert.equal(f.fakeModel.invocationCount, 0);
  });

  it("precedence: digest > revision > invariant when combined", async () => {
    const f = await prepareReviewerFixture();
    // Forge auth digest (digest) + wrong tree on impl (revision) + wrong task (invariant)
    const tampered = {
      ...f.reviewSnapshotRef,
      authorizationDigest: brandAuthorizationDigest(
        `sha256:${"ef".repeat(32)}`,
      ),
    };
    const wrongImpl = {
      ...f.implementation,
      validatedTreeRevision: "b".repeat(40),
      source: { ...f.implementation.source, treeRevision: "b".repeat(40) },
    };
    await assert.rejects(
      () =>
        f.reviewer.runReviewer(
          {
            ...f.runInput,
            reviewSnapshotRef: tampered,
            implementation: wrongImpl,
            taskKey: "other-task",
          },
          reviewerHooks(f.scope),
        ),
      boundary("artifact_digest_mismatch"),
    );
    assert.equal(f.fakeModel.invocationCount, 0);
  });

  it("provider policy: Codex sealed profile disables network+web_search; Cursor fail-closed", () => {
    const storageRoot = fs.mkdtempSync(
      `${os.tmpdir()}/lewo-ta010-codex-inv-`,
    );
    const fakePkg = fs.mkdtempSync(`${os.tmpdir()}/lewo-fake-codex-pkg-`);
    const fakeBinDir = `${fakePkg}/packages/standalone/releases/test/bin`;
    fs.mkdirSync(fakeBinDir, { recursive: true });
    const fakeCodex = `${fakeBinDir}/codex`;
    fs.writeFileSync(fakeCodex, "#!/bin/sh\nexit 0\n", { mode: 0o755 });

    const config = {
      ...makeReviewerConfig({ storageRoot }),
      codexExecutable: fakeCodex,
    };
    const codex = createReviewerProvider("codex").buildInvocation({
      snapshotAbsPath: `${storageRoot}/reviewer-view`,
      instruction: "review",
      config,
      parentEnv: process.env,
      outputLastMessagePath: `${storageRoot}/out.txt`,
    });
    assert.equal(codex.args.includes("--sandbox"), false);
    assert.equal(codex.args.includes("workspace-write"), false);
    assert.equal(codex.env.CODEX_HOME?.includes("reviewer-runtime"), true);
    assert.equal(codex.cwd, `${storageRoot}/reviewer-view`);
    const cIdx = codex.args.indexOf("-c");
    assert.ok(cIdx >= 0);
    assert.equal(codex.args[cIdx + 1], 'default_permissions="lewo-reviewer"');
    const sealedConfig = fs.readFileSync(
      `${codex.env.CODEX_HOME}/config.toml`,
      "utf8",
    );
    assert.match(sealedConfig, /default_permissions = "lewo-reviewer"/);
    assert.match(sealedConfig, /web_search = "disabled"/);
    assert.match(
      sealedConfig,
      /\[permissions\.lewo-reviewer\.network\]\s*\nenabled = false\b/,
    );
    assert.doesNotMatch(sealedConfig, /sandbox_mode/);
    assert.doesNotMatch(sealedConfig, /domains\s*=\s*\[\s*"\*"\s*\]/);

    assert.throws(
      () =>
        createReviewerProvider("cursor").buildInvocation({
          snapshotAbsPath: `${storageRoot}/reviewer-view`,
          instruction: "review",
          config: makeReviewerConfig({ storageRoot, backend: "cursor" }),
          parentEnv: process.env,
          outputLastMessagePath: `${storageRoot}/out.txt`,
        }),
      boundary("orchestration_invariant_failed"),
    );
  });

  it("successful publish returns ArtifactBinding; model cannot override envelope provenance", async () => {
    const f = await prepareReviewerFixture();
    const envelope = await f.reviewer.runReviewer(
      f.runInput,
      reviewerHooks(f.scope),
    );
    assert.equal(typeof envelope.review.ref, "string");
    assert.match(envelope.review.digest, /^sha256:[0-9a-f]{64}$/);
    assert.deepEqual(
      envelope.sourceImplementationReport,
      f.implementation.report,
    );
    assert.equal(envelope.sourceExecutionScopeKey, f.scope);
    assert.equal(envelope.logicalReviewAttempt, 0);
    assert.equal(envelope.renderAttempt, 0);
    // Published artifact is non-writable (0440).
    const { hashToSafeFileStem } = await import("../src/storage/opaque-id.js");
    const stem = hashToSafeFileStem(envelope.review.ref);
    const mode = fs.statSync(`${f.storageRoot}/runs/${f.scope}/artifacts/${stem}`).mode & 0o777;
    assert.equal(mode, 0o440);
  });

  it("same key + same input: model once; exact same binding reused", async () => {
    const f = await prepareReviewerFixture();
    const first = await f.reviewer.runReviewer(
      f.runInput,
      reviewerHooks(f.scope),
    );
    const second = await f.reviewer.runReviewer(
      f.runInput,
      reviewerHooks(f.scope),
    );
    assert.equal(f.fakeModel.invocationCount, 1);
    assert.deepEqual(second.review, first.review);
  });

  it("same key + different canonical input → orchestration_invariant_failed", async () => {
    const f = await prepareReviewerFixture();
    await f.reviewer.runReviewer(f.runInput, reviewerHooks(f.scope));
    const key = reviewerActivityKey({
      executionScopeKey: f.scope,
      logicalReviewAttempt: 0,
      implementationReportDigest: f.implementation.report.digest,
      evidenceSetDigest: f.implementation.reviewerEvidenceSet.digest,
      treeRevision: f.treeRevision,
      authorizationDigest: f.reviewSnapshotRef.authorizationDigest,
      renderAttempt: 0,
    });
    const digestA = digestRunReviewerInput(f.runInput);
    const altered = {
      ...f.runInput,
      // Change a semantic field that is NOT part of the reviewer key but is
      // part of canonical input — use requestCorrelationId? It's in key via
      // scope. Change nothing that changes key... renderAttempt is in key.
      // Use a cloned implementation with different schemaVersion string.
      implementation: {
        ...f.implementation,
        schemaVersion: `${f.implementation.schemaVersion}-altered`,
      },
    };
    // Altered schemaVersion changes canonical digest but also changes key?
    // reviewer key uses report digest / evidence / tree / auth / render — not schemaVersion.
    assert.equal(
      reviewerActivityKey({
        executionScopeKey: f.scope,
        logicalReviewAttempt: 0,
        implementationReportDigest: altered.implementation.report.digest,
        evidenceSetDigest: altered.implementation.reviewerEvidenceSet.digest,
        treeRevision: altered.implementation.validatedTreeRevision,
        authorizationDigest: altered.reviewSnapshotRef.authorizationDigest,
        renderAttempt: 0,
      }),
      key,
    );
    assert.notEqual(digestRunReviewerInput(altered), digestA);
    await assert.rejects(
      () => f.reviewer.runReviewer(altered, reviewerHooks(f.scope)),
      boundary("orchestration_invariant_failed"),
    );
    assert.equal(f.fakeModel.invocationCount, 1);
  });

  it("changed evidence changes reviewer identity; new renderAttempt produces new review", async () => {
    const f = await prepareReviewerFixture();
    const first = await f.reviewer.runReviewer(
      f.runInput,
      reviewerHooks(f.scope),
    );
    const key1 = reviewerActivityKey({
      executionScopeKey: f.scope,
      logicalReviewAttempt: 0,
      implementationReportDigest: f.implementation.report.digest,
      evidenceSetDigest: f.implementation.reviewerEvidenceSet.digest,
      treeRevision: f.treeRevision,
      authorizationDigest: f.reviewSnapshotRef.authorizationDigest,
      renderAttempt: 0,
    });
    const reordered = reorderEvidenceSet(f.implementation.reviewerEvidenceSet);
    const keyEvidence = reviewerActivityKey({
      executionScopeKey: f.scope,
      logicalReviewAttempt: 0,
      implementationReportDigest: f.implementation.report.digest,
      evidenceSetDigest: reordered.digest,
      treeRevision: f.treeRevision,
      authorizationDigest: f.reviewSnapshotRef.authorizationDigest,
      renderAttempt: 0,
    });
    assert.notEqual(key1, keyEvidence);

    const second = await f.reviewer.runReviewer(
      { ...f.runInput, renderAttempt: 1 },
      reviewerHooks(f.scope),
    );
    assert.equal(f.fakeModel.invocationCount, 2);
    assert.notDeepEqual(second.review, first.review);
  });

  it("cache corruption detected on reuse", async () => {
    const f = await prepareReviewerFixture();
    await f.reviewer.runReviewer(f.runInput, reviewerHooks(f.scope));
    // Corrupt idempotency record bytes.
    const key = reviewerActivityKey({
      executionScopeKey: f.scope,
      logicalReviewAttempt: 0,
      implementationReportDigest: f.implementation.report.digest,
      evidenceSetDigest: f.implementation.reviewerEvidenceSet.digest,
      treeRevision: f.treeRevision,
      authorizationDigest: f.reviewSnapshotRef.authorizationDigest,
      renderAttempt: 0,
    });
    const { hashToSafeFileStem } = await import("../src/storage/opaque-id.js");
    const stem = hashToSafeFileStem(key);
    const idemp = `${f.storageRoot}/runs/${f.scope}/idempotency/${stem}.json`;
    fs.chmodSync(idemp, 0o644);
    fs.writeFileSync(idemp, "{not-json");
    fs.chmodSync(idemp, 0o440);
    await assert.rejects(
      () => f.reviewer.runReviewer(f.runInput, reviewerHooks(f.scope)),
      boundary("orchestration_invariant_failed"),
    );
  });

  it("validateReviewResult: reportTaskId vs taskKey; blocked codes from trusted input", async () => {
    const { input, store } = makeReviewInput({
      task: TASK,
      reportTaskId: REPORT_TASK_ID,
      implBytes: blockedImplementationReport(REPORT_TASK_ID),
      reviewText: blockedReviewResult(REPORT_TASK_ID),
      expectedExternalBlockCodes: ["environment_unavailable"],
    });
    const result = await validateReviewResult(input, memoryReader(store));
    assert.equal(result.verdict, "blocked");
    assert.equal(result.taskKey, TASK);
    if (result.verdict === "blocked") {
      assert.deepEqual(result.externalBlockCodes, ["environment_unavailable"]);
    }

    // accepted-on-blocked invalid
    const bad = makeReviewInput({
      implBytes: blockedImplementationReport(),
      reviewText: acceptedReviewResult(),
    });
    await assert.rejects(
      () => validateReviewResult(bad.input, memoryReader(bad.store)),
      (err: unknown) =>
        err instanceof Error &&
        "code" in err &&
        (err as { code: string }).code === "review_result_invalid",
    );

    // changes_required-on-blocked allowed
    const ok = makeReviewInput({
      implBytes: blockedImplementationReport(),
      reviewText: changesRequiredReviewResult(),
    });
    const cr = await validateReviewResult(ok.input, memoryReader(ok.store));
    assert.equal(cr.verdict, "changes_required");
  });

  it("post-publication review mutation detected by validateReviewResult", async () => {
    const f = await prepareReviewerFixture();
    const envelope = await f.reviewer.runReviewer(
      f.runInput,
      reviewerHooks(f.scope),
    );
    const { hashToSafeFileStem } = await import("../src/storage/opaque-id.js");
    const stem = hashToSafeFileStem(envelope.review.ref);
    const file = `${f.storageRoot}/runs/${f.scope}/artifacts/${stem}`;
    fs.chmodSync(file, 0o644);
    fs.writeFileSync(file, Buffer.from(acceptedReviewResult(TA010_REPORT_TASK_ID) + " "));
    fs.chmodSync(file, 0o440);

    await assert.rejects(
      () =>
        validateReviewResult(
          {
            candidate: envelope,
            expectedImplementationReport: f.implementation.report,
            expectedEvidenceSetDigest:
              f.implementation.reviewerEvidenceSet.digest,
            expectedReviewSnapshotRef: f.reviewSnapshotRef,
            expectedExecutionScopeKey: f.scope,
            expectedTreeRevision: f.treeRevision,
            expectedPolicyVersion: "1.0.0",
            expectedTaskKey: TA010_TASK_KEY,
            expectedReportTaskId: TA010_REPORT_TASK_ID,
            expectedRequestCorrelationId: f.correlation,
            expectedLogicalReviewAttempt: 0,
            expectedRenderAttempt: 0,
          },
          {
            async read(ref) {
              return f.artifactStore.read({
                executionScopeKey: f.scope,
                ref,
              });
            },
          },
        ),
      (err: unknown) =>
        err instanceof Error &&
        "code" in err &&
        (err as { code: string }).code === "artifact_digest_mismatch",
    );
  });

  it("validate-review key creation performs zero artifact reads", () => {
    let reads = 0;
    const store = new FilesystemArtifactStore("/tmp");
    const original = store.read.bind(store);
    store.read = ((input) => {
      reads += 1;
      return original(input);
    }) as typeof store.read;

    const key = validateReviewActivityKey({
      executionScopeKey:
        "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ" as never,
      candidateReviewDigest: `sha256:${"11".repeat(32)}` as never,
      candidateSourceImplementationReportDigest: `sha256:${"22".repeat(32)}` as never,
      candidateReviewedEvidenceSetDigest: `sha256:${"33".repeat(32)}` as never,
      snapshotId: "rs1." + "a".repeat(64),
      authorizationDigest: `sha256:${"44".repeat(32)}` as never,
      renderAttempt: 0,
    });
    assert.match(key, /:validate-review:/);
    assert.equal(reads, 0);
  });

  it("report-validator Worker registers only validator Activities; no Workflow", () => {
    const activities = createReportValidatorActivities({
      storageRoot: "/tmp",
    });
    const options = buildReportValidatorWorkerOptions({
      connection: {} as never,
      namespace: "ns",
      activities,
    });
    assertReportValidatorWorkerIsActivityOnly(options);
    assert.equal(options.taskQueue, TASK_QUEUES.reportValidator);
    assert.deepEqual(Object.keys(options.activities!).sort(), [
      "validateImplementationReport",
      "validateReviewResult",
    ]);
  });

  it("reviewer Worker registers only runReviewer; no Workflow", () => {
    const service = new ReviewerService({
      config: makeReviewerConfig({ storageRoot: "/tmp" }),
      reviewerModel: new FakeReviewerModel(acceptedReviewResult()),
    });
    const activities = createReviewerActivities(service);
    const options = buildReviewerWorkerOptions({
      connection: {} as never,
      namespace: "ns",
      activities,
    });
    assertReviewerWorkerIsActivityOnly(options);
    assert.equal(options.taskQueue, TASK_QUEUES.reviewer);
    assert.deepEqual(Object.keys(options.activities!).sort(), ["runReviewer"]);
  });

  it("decoder rejects duplicate evidence bindings", async () => {
    const f = await prepareReviewerFixture();
    const item = f.implementation.reviewerEvidenceSet.payload.items[0]!;
    assert.throws(() => {
      decodeRunReviewerInput({
        ...f.runInput,
        evidenceSet: {
          payload: {
            schemaVersion: "reviewer-evidence-set/1",
            items: [item, item],
          },
          digest: f.implementation.reviewerEvidenceSet.digest,
        },
      });
    }, DecodeError);
  });
});
