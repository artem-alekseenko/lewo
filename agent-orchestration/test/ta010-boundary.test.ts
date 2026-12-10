import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { ApplicationFailure } from "@temporalio/common";
import { MockActivityEnvironment } from "@temporalio/testing";
import { sha256AuthorizationDigest } from "../src/canonical/review-snapshot-authorization.js";
import { DecodeError } from "../src/decode/errors.js";
import { decodeRunReviewerInput } from "../src/decode/reviewer-activity.js";
import {
  assertValidTaskKey,
  decodeAgentReportTaskId,
} from "../src/pure/keys.js";
import { reviewerActivityKey } from "../src/pure/activity-keys.js";
import { runAgentProcess } from "../src/executor/process.js";
import {
  assertCodexExactReadableRootPolicy,
  assertCursorBackendDisabledForTa010,
  assertReviewerProviderCapabilities,
  ControllableReviewerModel,
  createReviewerActivities,
  ensureReviewerCodexHome,
  FakeReviewerModel,
  materializeReviewSnapshotTree,
  observeTreeRevisionFromGitArchiveTar,
  ProcessReviewerModel,
  readPassiveSubjectBytes,
  ReviewerAttemptInterruptedError,
  ReviewerService,
} from "../src/reviewer/index.js";
import { loadReportValidatorRuntimeConfig } from "../src/report-validator/config.js";
import { materializeDevelopmentCapabilityLayout } from "../src/runtime/capability-roots.js";
import type { StorageCapabilityId } from "../src/runtime/capability-ids.js";
import { isOrchestrationBoundaryError } from "../src/storage/errors.js";
import { hashToSafeFileStem } from "../src/storage/opaque-id.js";
import {
  archiveTreeRevisionBytes,
  measureTrustedTreeRevision,
} from "../src/workspace/git-workspace.js";
import { acceptedReviewResult } from "./helpers/ta006-fixtures.js";
import {
  makeReviewerConfig,
  prepareReviewerFixture,
  reorderEvidenceSet,
  reviewerClaimExists,
  reviewerIdempotencyPath,
  reviewerOutputsDir,
  reviewerViewsRunPath,
  reviewerHooks,
  snapshotAuthorizationPath,
  snapshotObjectPath,
  workspaceArtifactPath,
  TA010_REPORT_TASK_ID,
  TA010_TASK_KEY,
} from "./helpers/ta010-fixtures.js";
import {
  TA007_NAMESPACE,
  writeWorktreeFile,
} from "./helpers/ta007-fixtures.js";
import { makeDevCapabilityLayout } from "./helpers/ta013-capabilities.js";

function boundary(code?: string) {
  return (err: unknown) =>
    isOrchestrationBoundaryError(err) &&
    (code === undefined || err.code === code);
}

function reviewerKey(f: Awaited<ReturnType<typeof prepareReviewerFixture>>) {
  return reviewerActivityKey({
    executionScopeKey: f.scope,
    logicalReviewAttempt: 0,
    implementationReportDigest: f.implementation.report.digest,
    evidenceSetDigest: f.implementation.reviewerEvidenceSet.digest,
    treeRevision: f.treeRevision,
    authorizationDigest: f.reviewSnapshotRef.authorizationDigest,
    renderAttempt: 0,
  });
}

function runGit(cwd: string, args: string[]): string {
  const result = spawnSync("git", args, { cwd, encoding: "utf8" });
  assert.equal(result.status, 0, result.stderr ?? result.error?.message);
  return (result.stdout ?? "").trim();
}

function makeModeFidelityRepo(): {
  repoRoot: string;
  treeRevision: string;
  archiveBytes: Uint8Array;
} {
  const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta010-modes-"));
  runGit(repoRoot, ["init"]);
  runGit(repoRoot, ["config", "user.email", "ta010@example.test"]);
  runGit(repoRoot, ["config", "user.name", "TA010"]);
  runGit(repoRoot, ["checkout", "-b", "main"]);
  fs.mkdirSync(path.join(repoRoot, "nested", "dir"), { recursive: true });
  fs.writeFileSync(path.join(repoRoot, "normal.txt"), "normal\n");
  fs.writeFileSync(path.join(repoRoot, "nested", "dir", "deep.txt"), "deep\n");
  fs.writeFileSync(path.join(repoRoot, "tool.sh"), "#!/bin/sh\necho hi\n");
  fs.chmodSync(path.join(repoRoot, "tool.sh"), 0o755);
  fs.symlinkSync("./normal.txt", path.join(repoRoot, "safe-link"));
  fs.symlinkSync("./tool.sh", path.join(repoRoot, "link-to-tool"));
  fs.symlinkSync("../normal.txt", path.join(repoRoot, "nested", "rel-link"));
  runGit(repoRoot, ["add", "-A"]);
  runGit(repoRoot, ["commit", "-m", "modes"]);
  const treeRevision = runGit(repoRoot, ["rev-parse", "HEAD^{tree}"]);
  const archiveBytes = archiveTreeRevisionBytes({
    repositoryRoot: repoRoot,
    treeRevision: treeRevision as never,
  });
  return { repoRoot, treeRevision, archiveBytes };
}

function writeFakeExecutable(
  dir: string,
  name: string,
  stdout: string,
): string {
  const abs = path.join(dir, name);
  fs.writeFileSync(
    abs,
    `#!/bin/sh\necho ${JSON.stringify(stdout)}\n`,
    { mode: 0o755 },
  );
  return abs;
}

/** Minimal ustar: symlink `door` -> `.` then regular file `door/pwned`. */
function craftUstarWithSymlinkThenFileThroughIt(): Uint8Array {
  const blocks: Buffer[] = [];
  blocks.push(ustarHeader({ name: "door", typeFlag: "2", linkName: ".", size: 0, mode: 0o777 }));
  const payload = Buffer.from("pwned\n");
  blocks.push(
    ustarHeader({
      name: "door/pwned",
      typeFlag: "0",
      linkName: "",
      size: payload.length,
      mode: 0o644,
    }),
  );
  blocks.push(payload);
  const pad = payload.length % 512 === 0 ? 0 : 512 - (payload.length % 512);
  if (pad > 0) {
    blocks.push(Buffer.alloc(pad));
  }
  blocks.push(Buffer.alloc(1024)); // two zero blocks
  return new Uint8Array(Buffer.concat(blocks));
}

function ustarHeader(input: {
  name: string;
  typeFlag: string;
  linkName: string;
  size: number;
  mode: number;
}): Buffer {
  const buf = Buffer.alloc(512);
  buf.write(input.name, 0, "utf8");
  buf.write(input.mode.toString(8).padStart(7, "0") + "\0", 100, "utf8");
  buf.write("0000000\0", 108, "utf8"); // uid
  buf.write("0000000\0", 116, "utf8"); // gid
  buf.write(input.size.toString(8).padStart(11, "0") + "\0", 124, "utf8");
  buf.write("00000000000\0", 136, "utf8"); // mtime
  buf.write("        ", 148, "utf8"); // checksum placeholder
  buf.write(input.typeFlag, 156, "utf8");
  buf.write(input.linkName, 157, "utf8");
  buf.write("ustar\0", 257, "utf8");
  buf.write("00", 263, "utf8");
  let sum = 0;
  for (let i = 0; i < 512; i += 1) {
    sum += buf[i]!;
  }
  buf.write(sum.toString(8).padStart(6, "0") + "\0 ", 148, "utf8");
  return buf;
}

describe("TA010 boundary hardening", () => {
  describe("physical-attempt claim after spawn", () => {
    async function withControllable(
      failure: ControllableReviewerModel["failure"],
    ) {
      const f = await prepareReviewerFixture();
      const model = new ControllableReviewerModel(
        acceptedReviewResult(TA010_REPORT_TASK_ID),
      );
      model.failure = failure;
      const reviewer = new ReviewerService({
        modelInvocationProvenanceMode: "test_harness_exempt",
        config: makeReviewerConfig({ layout: f.layout }),
        reviewerModel: model,
      });
      return { f, model, reviewer, key: reviewerKey(f) };
    }

    it("definite pre-spawn failure → claim cleared; retry may spawn", async () => {
      const { f, model, reviewer, key } = await withControllable("pre_spawn_fail");
      await assert.rejects(
        () => reviewer.runReviewer(f.runInput, reviewerHooks(f.scope)),
        boundary("orchestration_invariant_failed"),
      );
      assert.equal(model.physicalSpawnCount, 0);
      assert.equal(reviewerClaimExists(f, key), false);

      model.failure = "success";
      await reviewer.runReviewer(f.runInput, reviewerHooks(f.scope));
      assert.equal(model.physicalSpawnCount, 1);
    });

    it("spawn_error (no child) → claim cleared; retry may spawn", async () => {
      const { f, model, reviewer, key } = await withControllable("spawn_error");
      await assert.rejects(
        () => reviewer.runReviewer(f.runInput, reviewerHooks(f.scope)),
        boundary("orchestration_invariant_failed"),
      );
      assert.equal(model.physicalSpawnCount, 0);
      assert.equal(reviewerClaimExists(f, key), false);

      model.failure = "success";
      await reviewer.runReviewer(f.runInput, reviewerHooks(f.scope));
      assert.equal(model.physicalSpawnCount, 1);
    });

    for (const failure of [
      "timeout",
      "cancelled",
      "nonzero",
      "malformed",
    ] as const) {
      it(`spawned + ${failure} → claim retained; retry does not spawn again`, async () => {
        const { f, model, reviewer, key } = await withControllable(failure);
        await assert.rejects(
          () => reviewer.runReviewer(f.runInput, reviewerHooks(f.scope)),
          (err: unknown) => {
            if (failure === "cancelled") return err instanceof Error && err.name === "CancelledFailure";
            if (failure === "timeout") return err instanceof ReviewerAttemptInterruptedError;
            return boundary("orchestration_invariant_failed")(err);
          },
        );
        assert.equal(model.physicalSpawnCount, 1);
        assert.equal(reviewerClaimExists(f, key), true);

        model.failure = "success";
        await assert.rejects(
          () => reviewer.runReviewer(f.runInput, reviewerHooks(f.scope)),
          (err: unknown) =>
            err instanceof ReviewerAttemptInterruptedError &&
            /already claimed|duplicate reviewer spawn/.test(err.message),
        );
        assert.equal(model.physicalSpawnCount, 1);
      });
    }

    it("Activity heartbeats directly and classifies a claimed reviewer attempt as recoverable", async () => {
      const f = await prepareReviewerFixture();
      const service = {
        async runReviewer(): Promise<never> {
          throw new ReviewerAttemptInterruptedError(
            "reviewer physical attempt already claimed",
          );
        },
      } as unknown as ReviewerService;
      const activities = createReviewerActivities(service);
      const env = new MockActivityEnvironment({
        namespace: TA007_NAMESPACE,
        workflowExecution: {
          workflowId: f.workflowId,
          runId: "reviewer-interruption-test-run",
        },
      });
      const heartbeats: unknown[] = [];
      env.on("heartbeat", (details) => heartbeats.push(details));

      await assert.rejects(
        () => env.run(activities.runReviewer, f.runInput),
        (error: unknown) =>
          error instanceof ApplicationFailure &&
          error.type === "reviewer_attempt_interrupted" &&
          error.nonRetryable,
      );
      assert.deepEqual(heartbeats[0], {
        phase: "reviewer_activity_running",
      });
    });
  });

  describe("verified evidence delivery", () => {
    it("fake reviewer sees exact ordered verified evidence bytes; no ArtifactStore path", async () => {
      const f = await prepareReviewerFixture();
      await f.reviewer.runReviewer(f.runInput, reviewerHooks(f.scope));
      assert.equal(f.fakeModel.invocationCount, 1);
      const view = f.fakeModel.lastReviewerViewAbsPath!;
      assert.ok(view.includes(`${path.sep}reviewer-views${path.sep}`));
      assert.ok(!view.includes(`${path.sep}artifacts${path.sep}`));
      assert.ok(!view.includes(`${path.sep}workspaces${path.sep}`));

      const manifestPath = path.join(view, "evidence", "manifest.json");
      const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8")) as {
        items: Array<{ order: number; relativePath: string; digest: string; ref: string }>;
      };
      const trusted = f.implementation.reviewerEvidenceSet.payload.items;
      assert.equal(manifest.items.length, trusted.length);
      for (let i = 0; i < trusted.length; i += 1) {
        assert.equal(manifest.items[i]!.order, i);
        assert.equal(manifest.items[i]!.digest, trusted[i]!.digest);
        assert.equal(manifest.items[i]!.ref, trusted[i]!.ref);
        assert.match(manifest.items[i]!.relativePath, /^[0-9]{3}-[0-9a-f]{64}\.txt$/);
        const staged = new Uint8Array(
          fs.readFileSync(
            path.join(view, "evidence", manifest.items[i]!.relativePath),
          ),
        );
        const verified = new Uint8Array(
          f.artifactStore.read({
            executionScopeKey: f.scope,
            ref: trusted[i]!.ref,
          }),
        );
        assert.deepEqual(staged, verified);
      }
      assert.match(f.fakeModel.lastInstruction ?? "", /evidence\/manifest\.json/);
      assert.match(f.fakeModel.lastInstruction ?? "", /subject-index\.json/);
      assert.match(f.fakeModel.lastInstruction ?? "", /small line ranges/);
      assert.match(f.fakeModel.lastInstruction ?? "", /subject-data\//);
      assert.equal(fs.existsSync(path.join(view, "subject")), false);
      assert.equal(fs.existsSync(path.join(view, "subject-index.json")), true);
      assert.equal(fs.existsSync(path.join(view, "subject-data")), true);
    });

    it("evidence absent from trusted set is not visible; reorder stops before model", async () => {
      const f = await prepareReviewerFixture();
      await f.reviewer.runReviewer(f.runInput, reviewerHooks(f.scope));
      const view = f.fakeModel.lastReviewerViewAbsPath!;
      const evidenceNames = fs.readdirSync(path.join(view, "evidence"));
      // Only manifest + trusted staged files — no extra store dumps.
      assert.equal(
        evidenceNames.filter((n) => n !== "manifest.json").length,
        f.implementation.reviewerEvidenceSet.payload.items.length,
      );

      const f2 = await prepareReviewerFixture();
      const different = reorderEvidenceSet(f2.implementation.reviewerEvidenceSet);
      await assert.rejects(
        () =>
          f2.reviewer.runReviewer(
            { ...f2.runInput, evidenceSet: different },
            reviewerHooks(f2.scope),
          ),
        boundary("orchestration_invariant_failed"),
      );
      assert.equal(f2.fakeModel.invocationCount, 0);
      assert.equal(
        fs.existsSync(reviewerViewsRunPath(f2)),
        false,
      );
    });

    it("mutated evidence stops before reviewer-view materialization", async () => {
      const f = await prepareReviewerFixture();
      const evidenceItem = f.implementation.reviewerEvidenceSet.payload.items[0]!;
      const file = workspaceArtifactPath(f, evidenceItem.ref);
      fs.chmodSync(file, 0o644);
      fs.writeFileSync(file, Buffer.from("mutated-evidence-bytes"));
      fs.chmodSync(file, 0o440);
      await assert.rejects(
        () => f.reviewer.runReviewer(f.runInput, reviewerHooks(f.scope)),
        boundary("artifact_digest_mismatch"),
      );
      assert.equal(f.fakeModel.invocationCount, 0);
      assert.equal(
        fs.existsSync(reviewerViewsRunPath(f)),
        false,
      );
    });
  });

  describe("symlink escape + fresh materialization", () => {
    it("safe symlinks accepted; relative/absolute/deep escapes rejected before model", async () => {
      const dest = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta010-mat-"));
      const { archiveBytes, treeRevision } = makeModeFidelityRepo();
      const subject = path.join(dest, "subject");
      materializeReviewSnapshotTree({ archiveBytes, destinationAbs: subject });
      assert.equal(fs.lstatSync(path.join(subject, "safe-link")).isSymbolicLink(), true);
      assert.equal(
        observeTreeRevisionFromGitArchiveTar(archiveBytes),
        treeRevision,
      );

      // Escape relative symlink archive.
      const escapeRepo = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta010-esc-"));
      runGit(escapeRepo, ["init"]);
      runGit(escapeRepo, ["config", "user.email", "ta010@example.test"]);
      runGit(escapeRepo, ["config", "user.name", "TA010"]);
      fs.writeFileSync(path.join(escapeRepo, "inside.txt"), "in\n");
      fs.mkdirSync(path.join(escapeRepo, "dir"));
      fs.symlinkSync("../../outside", path.join(escapeRepo, "dir", "escape"));
      runGit(escapeRepo, ["add", "-A"]);
      runGit(escapeRepo, ["commit", "-m", "escape"]);
      const escapeTree = runGit(escapeRepo, ["rev-parse", "HEAD^{tree}"]);
      const escapeBytes = archiveTreeRevisionBytes({
        repositoryRoot: escapeRepo,
        treeRevision: escapeTree as never,
      });
      assert.throws(
        () =>
          materializeReviewSnapshotTree({
            archiveBytes: escapeBytes,
            destinationAbs: path.join(dest, "escape-subject"),
          }),
        boundary("orchestration_invariant_failed"),
      );

      // Absolute symlink rejected.
      const absRepo = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta010-abs-"));
      runGit(absRepo, ["init"]);
      runGit(absRepo, ["config", "user.email", "ta010@example.test"]);
      runGit(absRepo, ["config", "user.name", "TA010"]);
      fs.writeFileSync(path.join(absRepo, "f.txt"), "f\n");
      fs.symlinkSync("/etc/passwd", path.join(absRepo, "abs-link"));
      runGit(absRepo, ["add", "-A"]);
      runGit(absRepo, ["commit", "-m", "abs"]);
      const absTree = runGit(absRepo, ["rev-parse", "HEAD^{tree}"]);
      assert.throws(
        () =>
          materializeReviewSnapshotTree({
            archiveBytes: archiveTreeRevisionBytes({
              repositoryRoot: absRepo,
              treeRevision: absTree as never,
            }),
            destinationAbs: path.join(dest, "abs-subject"),
          }),
        boundary("orchestration_invariant_failed"),
      );

      // Deep escape chain rejected.
      const chainRepo = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta010-chain-"));
      runGit(chainRepo, ["init"]);
      runGit(chainRepo, ["config", "user.email", "ta010@example.test"]);
      runGit(chainRepo, ["config", "user.name", "TA010"]);
      fs.writeFileSync(path.join(chainRepo, "f.txt"), "f\n");
      fs.symlinkSync("link2", path.join(chainRepo, "link1"));
      fs.symlinkSync("../../outside", path.join(chainRepo, "link2"));
      runGit(chainRepo, ["add", "-A"]);
      runGit(chainRepo, ["commit", "-m", "chain"]);
      const chainTree = runGit(chainRepo, ["rev-parse", "HEAD^{tree}"]);
      assert.throws(
        () =>
          materializeReviewSnapshotTree({
            archiveBytes: archiveTreeRevisionBytes({
              repositoryRoot: chainRepo,
              treeRevision: chainTree as never,
            }),
            destinationAbs: path.join(dest, "chain-subject"),
          }),
        boundary("orchestration_invariant_failed"),
      );

      // Later archive file written through a prior symlink entry — rejected.
      const throughLinkTar = craftUstarWithSymlinkThenFileThroughIt();
      assert.throws(
        () =>
          materializeReviewSnapshotTree({
            archiveBytes: throughLinkTar,
            destinationAbs: path.join(dest, "through-link-subject"),
          }),
        boundary("orchestration_invariant_failed"),
      );
    });

    it("stale materialization / pre-created path never exposed to reviewer", async () => {
      const f = await prepareReviewerFixture();
      const viewsParent = reviewerViewsRunPath(f);
      fs.mkdirSync(viewsParent, { recursive: true, mode: 0o700 });
      const malicious = path.join(viewsParent, "render-0-malicious");
      fs.mkdirSync(malicious, { mode: 0o700 });
      fs.mkdirSync(path.join(malicious, "subject"), { mode: 0o700 });
      fs.writeFileSync(
        path.join(malicious, "subject", "note.txt"),
        "TAMPERED\n",
      );

      await f.reviewer.runReviewer(f.runInput, reviewerHooks(f.scope));
      const view = f.fakeModel.lastReviewerViewAbsPath!;
      assert.notEqual(view, malicious);
      const subjectNote = Buffer.from(
        readPassiveSubjectBytes(view, "note.txt"),
      ).toString("utf8");
      assert.equal(subjectNote, "ta010 review subject\n");
      assert.notEqual(subjectNote, "TAMPERED\n");
      assert.equal(fs.existsSync(path.join(view, "subject", "note.txt")), false);
      assert.equal(fs.existsSync(path.join(view, "AGENTS.md")), false);

      // Second render attempt gets a distinct fresh view.
      await f.reviewer.runReviewer(
        { ...f.runInput, renderAttempt: 1 },
        reviewerHooks(f.scope),
      );
      assert.notEqual(f.fakeModel.lastReviewerViewAbsPath, view);
    });

    it("pre-existing exclusive materialization destination fails closed", () => {
      const dest = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta010-excl-"));
      const subject = path.join(dest, "subject");
      fs.mkdirSync(subject);
      const { archiveBytes } = makeModeFidelityRepo();
      assert.throws(
        () =>
          materializeReviewSnapshotTree({
            archiveBytes,
            destinationAbs: subject,
          }),
        boundary("orchestration_invariant_failed"),
      );
    });
  });

  describe("Git-faithful TreeRevision observation", () => {
    it("observes 100644 / 100755 / 120000 / nested trees exactly", () => {
      const { treeRevision, archiveBytes } = makeModeFidelityRepo();
      assert.equal(
        observeTreeRevisionFromGitArchiveTar(archiveBytes),
        treeRevision,
      );
    });

    it("real observation mismatch → review_revision_mismatch; model=0", async () => {
      const f = await prepareReviewerFixture();
      writeWorktreeFile(f.worktreeAbs, "other.txt", "other tree\n");
      const otherTree = measureTrustedTreeRevision(f.worktreeAbs);
      assert.notEqual(otherTree, f.treeRevision);

      const snapshotBytes = f.reviewer.snapshotObjectStore.verify(
        f.reviewSnapshotRef.authorization.objectRef,
      );
      const observed = observeTreeRevisionFromGitArchiveTar(snapshotBytes);
      assert.equal(observed, f.treeRevision);
      assert.notEqual(observed, otherTree);

      // Rewrite stored authorization to claim otherTree while keeping object
      // bytes / contentDigest for the original snapshot — only observation
      // disagrees with the claimed tree.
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
      const authPath = snapshotAuthorizationPath(f, wrongAuthPayload.snapshotId);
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
  });

  describe("exact RunReviewerInput decoder", () => {
    it("valid exact input passes; unknown/cwd/env/non-v4 fail; task grammars preserved", async () => {
      const f = await prepareReviewerFixture();
      assert.doesNotThrow(() => decodeRunReviewerInput(f.runInput));

      assert.throws(
        () => decodeRunReviewerInput({ ...f.runInput, cwd: "/tmp" }),
        DecodeError,
      );
      assert.throws(
        () => decodeRunReviewerInput({ ...f.runInput, env: {} }),
        DecodeError,
      );
      assert.throws(
        () =>
          decodeRunReviewerInput({
            ...f.runInput,
            requestCorrelationId: "not-a-uuid",
          }),
        DecodeError,
      );
      assert.throws(
        () =>
          decodeRunReviewerInput({
            ...f.runInput,
            // v1 UUID (version nibble wrong)
            requestCorrelationId: "01234567-89ab-1cde-8901-23456789abcd",
          }),
        DecodeError,
      );
      assert.throws(
        () =>
          decodeRunReviewerInput({
            ...f.runInput,
            provider: "codex",
          }),
        DecodeError,
      );

      assert.equal(decodeAgentReportTaskId("T010"), "T010");
      assert.throws(() => assertValidTaskKey("T010"), DecodeError);
      assert.doesNotThrow(() => assertValidTaskKey("demo-task"));
      assert.throws(() => decodeAgentReportTaskId("demo-task"), DecodeError);
    });
  });

  describe("cache reuse revalidation", () => {
    function idempotencyPath(
      f: Awaited<ReturnType<typeof prepareReviewerFixture>>,
    ): string {
      return reviewerIdempotencyPath(f, reviewerKey(f));
    }

    function rewriteCachedOutput(
      f: Awaited<ReturnType<typeof prepareReviewerFixture>>,
      mutate: (output: Record<string, unknown>) => void,
    ): void {
      const idemp = idempotencyPath(f);
      const parsed = JSON.parse(fs.readFileSync(idemp, "utf8")) as {
        output: Record<string, unknown>;
      };
      mutate(parsed.output);
      fs.chmodSync(idemp, 0o644);
      fs.writeFileSync(idemp, `${JSON.stringify(parsed)}\n`);
      fs.chmodSync(idemp, 0o440);
    }

    it("untouched cache reuses binding; model count stays 1", async () => {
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

    it("mutate evidence bytes → reuse fails closed; no second model", async () => {
      const f = await prepareReviewerFixture();
      await f.reviewer.runReviewer(f.runInput, reviewerHooks(f.scope));
      const evidenceItem = f.implementation.reviewerEvidenceSet.payload.items[0]!;
      const file = workspaceArtifactPath(f, evidenceItem.ref);
      fs.chmodSync(file, 0o644);
      fs.writeFileSync(file, Buffer.from("mutated-after-cache"));
      fs.chmodSync(file, 0o440);
      await assert.rejects(
        () => f.reviewer.runReviewer(f.runInput, reviewerHooks(f.scope)),
        boundary("artifact_digest_mismatch"),
      );
      assert.equal(f.fakeModel.invocationCount, 1);
    });

    it("mutate snapshot object bytes → reuse fails closed", async () => {
      const f = await prepareReviewerFixture();
      await f.reviewer.runReviewer(f.runInput, reviewerHooks(f.scope));
      const objectId = f.reviewSnapshotRef.authorization.objectRef.objectId;
      const objectPath = snapshotObjectPath(f, objectId);
      fs.chmodSync(objectPath, 0o644);
      fs.writeFileSync(objectPath, Buffer.from("tampered-after-cache"));
      fs.chmodSync(objectPath, 0o440);
      await assert.rejects(
        () => f.reviewer.runReviewer(f.runInput, reviewerHooks(f.scope)),
        boundary("artifact_digest_mismatch"),
      );
      assert.equal(f.fakeModel.invocationCount, 1);
    });

    it("corrupt cached expected/observed/content digests and snapshot ref → fail closed", async () => {
      for (const mutate of [
        (o: Record<string, unknown>) => {
          o.expectedTreeRevision = "a".repeat(40);
        },
        (o: Record<string, unknown>) => {
          o.observedSnapshotTreeRevision = "b".repeat(40);
        },
        (o: Record<string, unknown>) => {
          o.snapshotContentDigest = `sha256:${"cc".repeat(32)}`;
        },
        (o: Record<string, unknown>) => {
          const ref = o.reviewSnapshotRef as {
            authorization: { snapshotId: string };
          };
          ref.authorization.snapshotId =
            "rs1." + "d".repeat(64);
        },
      ]) {
        const f = await prepareReviewerFixture();
        await f.reviewer.runReviewer(f.runInput, reviewerHooks(f.scope));
        rewriteCachedOutput(f, mutate);
        await assert.rejects(
          () => f.reviewer.runReviewer(f.runInput, reviewerHooks(f.scope)),
          boundary("orchestration_invariant_failed"),
        );
        assert.equal(f.fakeModel.invocationCount, 1);
      }
    });
  });

  describe("provider startup capability + report-validator storage", () => {
    it("Cursor Ask-mode is required; missing ask fails closed", () => {
      const dir = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta010-cap-"));
      const layout = makeDevCapabilityLayout();
      const cursor = writeFakeExecutable(
        dir,
        "agent-no-ask",
        "Usage: agent --print Has access to all tools, including write and shell.",
      );
      assert.throws(
        () => assertCursorBackendDisabledForTa010(cursor),
        boundary("orchestration_invariant_failed"),
      );
      assert.throws(
        () =>
          assertReviewerProviderCapabilities(
            makeReviewerConfig({
              layout,
              backend: "cursor",
            }),
          ),
        boundary("orchestration_invariant_failed"),
      );
    });

    it("Codex exact readable-root policy: view readable, ArtifactStore/workspace sentinels denied; network+web_search disabled", () => {
      // Real Codex denies :tmpdir — capability root must sit outside OS /tmp.
      const baseRoot = fs.mkdtempSync(
        path.join(os.homedir(), ".cache", "lewo-ta010-codex-cap-"),
      );
      try {
        const roots = materializeDevelopmentCapabilityLayout(baseRoot, [
          "artifacts.workspace",
          "artifacts.executor",
          "artifacts.validation",
          "artifacts.reviewer",
          "idempotency.workspace",
          "idempotency.executor",
          "idempotency.validation",
          "idempotency.reviewer",
          "idempotency.commit",
          "idempotency.publisher",
          "workspaces",
          "workspace-registry",
          "workspace-cleanup",
          "snapshot-authorizations",
          "snapshot-objects",
          "executor-attempts",
          "reviewer-attempts",
          "reviewer-protocol-diagnostics",
          "reviewer-views",
          "reviewer-provider-state",
        ] as StorageCapabilityId[]);
        const layout = { baseRoot, roots };
        const fake = writeFakeCodexWithSandboxPolicy(layout.baseRoot);
        const sealed = ensureReviewerCodexHome({
          providerStateRoot: layout.roots["reviewer-provider-state"],
          codexExecutable: fake,
        });
        const sealedConfig = fs.readFileSync(sealed.configAbs, "utf8");
        assert.match(sealedConfig, /default_permissions = "lewo-reviewer"/);
        assert.match(sealedConfig, /web_search = "disabled"/);
        assert.match(
          sealedConfig,
          /\[permissions\.lewo-reviewer\.network\]\s*\nenabled = false\b/,
        );
        assert.doesNotMatch(
          sealedConfig,
          /\[permissions\.lewo-reviewer\.network\][\s\S]*?\benabled\s*=\s*true\b/,
        );
        assert.doesNotMatch(sealedConfig, /domains\s*=\s*\[\s*"\*"\s*\]/);
        assert.doesNotThrow(() =>
          assertCodexExactReadableRootPolicy({
            codexExecutable: fake,
            codexHomeAbs: sealed.codexHomeAbs,
            providerStateRoot: layout.roots["reviewer-provider-state"],
          }),
        );
      } finally {
        try {
          fs.rmSync(baseRoot, { recursive: true, force: true });
        } catch {
          // best-effort
        }
      }
    });

    it("missing report-validator capability roots fail closed without creating them", () => {
      const missing = path.join(
        os.tmpdir(),
        `lewo-ta010-missing-storage-${Date.now()}`,
      );
      assert.equal(fs.existsSync(missing), false);
      assert.throws(
        () =>
          loadReportValidatorRuntimeConfig({
            LEWO_RUNTIME_MODE: "production",
            LEWO_STORAGE_ROOT: missing,
          }),
        boundary("orchestration_invariant_failed"),
      );
      assert.throws(
        () =>
          loadReportValidatorRuntimeConfig({
            LEWO_RUNTIME_MODE: "development",
          }),
        boundary("orchestration_invariant_failed"),
      );
      assert.equal(fs.existsSync(missing), false);
    });
  });

  describe("real ChildProcess spawn-event semantics", () => {
    it("nonexistent executable → pre-spawn; claim cleared; real non-zero retains claim", async () => {
      const f = await prepareReviewerFixture();
      const missing = path.join(
        f.storageRoot,
        "definitely-missing-reviewer-bin",
      );
      const key = reviewerKey(f);
      const cfg = makeReviewerConfig({ layout: f.layout });

      const modelMissing = new ProcessReviewerModel(
        {
          backend: "codex",
          buildInvocation: (input) => ({
            backend: "codex",
            executable: missing,
            args: [],
            cwd: input.snapshotAbsPath,
            env: { PATH: "/bin:/usr/bin" },
            outputLastMessagePath: input.outputLastMessagePath,
          }),
        },
        cfg,
        process.env,
      );
      const reviewerMissing = new ReviewerService({
        modelInvocationProvenanceMode: "test_harness_exempt",
        config: cfg,
        reviewerModel: modelMissing,
      });
      await assert.rejects(
        () =>
          reviewerMissing.runReviewer(f.runInput, reviewerHooks(f.scope)),
        boundary("orchestration_invariant_failed"),
      );
      assert.equal(reviewerClaimExists(f, key), false);

      // Real OS child that exits non-zero → claim retained.
      const modelFalse = new ProcessReviewerModel(
        {
          backend: "codex",
          buildInvocation: (input) => ({
            backend: "codex",
            executable: "/bin/false",
            args: [],
            cwd: input.snapshotAbsPath,
            env: { PATH: "/bin:/usr/bin" },
            outputLastMessagePath: input.outputLastMessagePath,
          }),
        },
        cfg,
        process.env,
      );
      const reviewerFalse = new ReviewerService({
        modelInvocationProvenanceMode: "test_harness_exempt",
        config: cfg,
        reviewerModel: modelFalse,
      });
      await assert.rejects(
        () => reviewerFalse.runReviewer(f.runInput, reviewerHooks(f.scope)),
        boundary("orchestration_invariant_failed"),
      );
      assert.equal(reviewerClaimExists(f, key), true);

      // Same physical attempt cannot spawn again.
      let spawnCount = 0;
      const modelRetry = new ProcessReviewerModel(
        {
          backend: "codex",
          buildInvocation: (input) => ({
            backend: "codex",
            executable: "/bin/true",
            args: [],
            cwd: input.snapshotAbsPath,
            env: { PATH: "/bin:/usr/bin" },
            outputLastMessagePath: input.outputLastMessagePath,
          }),
        },
        cfg,
        process.env,
        async (options) => {
          spawnCount += 1;
          return runAgentProcess(options);
        },
      );
      const reviewerRetry = new ReviewerService({
        modelInvocationProvenanceMode: "test_harness_exempt",
        config: cfg,
        reviewerModel: modelRetry,
      });
      await assert.rejects(
        () => reviewerRetry.runReviewer(f.runInput, reviewerHooks(f.scope)),
        (err: unknown) => err instanceof ReviewerAttemptInterruptedError,
      );
      assert.equal(spawnCount, 0);
    });

    it("runAgentProcess: ENOENT is pre-spawn; real child onSpawned once", async () => {
      let spawned = 0;
      const missing = await runAgentProcess({
        invocation: {
          backend: "codex",
          executable: path.join(os.tmpdir(), "no-such-lewo-bin"),
          args: [],
          cwd: os.tmpdir(),
          env: { PATH: "/bin" },
        },
        timeoutMs: 5_000,
        maxStdoutBytes: 1024,
        maxStderrBytes: 1024,
        onSpawned: () => {
          spawned += 1;
        },
      });
      assert.equal(missing.terminationReason, "spawn_error");
      assert.equal(missing.spawned, false);
      assert.equal(spawned, 0);

      const ok = await runAgentProcess({
        invocation: {
          backend: "codex",
          executable: "/bin/false",
          args: [],
          cwd: os.tmpdir(),
          env: { PATH: "/bin" },
        },
        timeoutMs: 5_000,
        maxStdoutBytes: 1024,
        maxStderrBytes: 1024,
        onSpawned: () => {
          spawned += 1;
        },
      });
      assert.equal(ok.terminationReason, "exit");
      assert.equal(ok.spawned, true);
      assert.equal(ok.exitCode, 1);
      assert.equal(spawned, 1);
    });
  });

  describe("collision-free reviewer output identity", () => {
    it("distinct logicalReviewAttempt → distinct output paths and review bindings", async () => {
      const f = await prepareReviewerFixture();
      const first = await f.reviewer.runReviewer(
        f.runInput,
        reviewerHooks(f.scope),
      );
      const key0 = reviewerKey(f);
      const outDir0 = reviewerOutputsDir(f, key0);
      assert.equal(fs.existsSync(outDir0), true);

      const auth1 = {
        ...f.reviewSnapshotRef.authorization,
        createdForLogicalReviewAttempt: 1,
      };
      const ref1 = {
        authorization: auth1,
        authorizationDigest: sha256AuthorizationDigest(auth1),
      };
      // Same snapshotId slot must carry attempt-1 authorization for openAndVerify.
      const authPath = snapshotAuthorizationPath(f, auth1.snapshotId);
      fs.chmodSync(authPath, 0o644);
      fs.writeFileSync(authPath, `${JSON.stringify(ref1)}\n`);
      fs.chmodSync(authPath, 0o440);

      const reviewText1 = acceptedReviewResult(TA010_REPORT_TASK_ID).replace(
        /"summary"\s*:\s*"[^"]*"/,
        '"summary":"logical-attempt-1"',
      );
      const fake2 = new FakeReviewerModel(reviewText1);
      const reviewer2 = new ReviewerService({
        modelInvocationProvenanceMode: "test_harness_exempt",
        config: makeReviewerConfig({ layout: f.layout }),
        reviewerModel: fake2,
      });
      const second = await reviewer2.runReviewer(
        {
          ...f.runInput,
          logicalReviewAttempt: 1,
          reviewSnapshotRef: ref1,
        },
        reviewerHooks(f.scope),
      );
      const key1 = reviewerActivityKey({
        executionScopeKey: f.scope,
        logicalReviewAttempt: 1,
        implementationReportDigest: f.implementation.report.digest,
        evidenceSetDigest: f.implementation.reviewerEvidenceSet.digest,
        treeRevision: f.treeRevision,
        authorizationDigest: ref1.authorizationDigest,
        renderAttempt: 0,
      });
      assert.notEqual(key0, key1);
      const outDir1 = reviewerOutputsDir(f, key1);
      assert.notEqual(outDir0, outDir1);
      assert.equal(fs.existsSync(outDir1), true);
      // Interleaved capture files are distinct — neither path is the other.
      assert.equal(
        path.join(outDir0, "review-last-message.txt") ===
          path.join(outDir1, "review-last-message.txt"),
        false,
      );
      assert.notDeepEqual(second.review, first.review);
      assert.notEqual(second.review.digest, first.review.digest);
    });
  });

  describe("symlink seal does not chmod through links", () => {
    it("tool.sh stays executable; link-to-tool remains symlink; root link rejected", () => {
      const { archiveBytes } = makeModeFidelityRepo();
      const dest = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta010-seal-"));
      const subject = path.join(dest, "subject");
      materializeReviewSnapshotTree({ archiveBytes, destinationAbs: subject });
      const tool = path.join(subject, "tool.sh");
      const link = path.join(subject, "link-to-tool");
      assert.equal((fs.statSync(tool).mode & 0o111) !== 0, true);
      assert.equal(fs.lstatSync(link).isSymbolicLink(), true);
      assert.equal(fs.readlinkSync(link), "./tool.sh");
      // chmod must not have followed the symlink onto the target in a way that
      // strips the executable bit from tool.sh.
      assert.equal((fs.lstatSync(tool).mode & 0o111) !== 0, true);

      // Cyclic/root symlink rejected.
      const rootLinkRepo = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta010-rootlink-"));
      runGit(rootLinkRepo, ["init"]);
      runGit(rootLinkRepo, ["config", "user.email", "ta010@example.test"]);
      runGit(rootLinkRepo, ["config", "user.name", "TA010"]);
      fs.writeFileSync(path.join(rootLinkRepo, "f.txt"), "f\n");
      fs.symlinkSync(".", path.join(rootLinkRepo, "loop"));
      runGit(rootLinkRepo, ["add", "-A"]);
      runGit(rootLinkRepo, ["commit", "-m", "loop"]);
      const tree = runGit(rootLinkRepo, ["rev-parse", "HEAD^{tree}"]);
      assert.throws(
        () =>
          materializeReviewSnapshotTree({
            archiveBytes: archiveTreeRevisionBytes({
              repositoryRoot: rootLinkRepo,
              treeRevision: tree as never,
            }),
            destinationAbs: path.join(dest, "loop-subject"),
          }),
        boundary("orchestration_invariant_failed"),
      );
    });
  });
});

/** Fake Codex CLI that implements sandbox readable-root policy via bwrap. */
function writeFakeCodexWithSandboxPolicy(storageRoot: string): string {
  const pkg = path.join(
    storageRoot,
    "packages",
    "standalone",
    "releases",
    "test",
    "bin",
  );
  fs.mkdirSync(pkg, { recursive: true });
  const abs = path.join(pkg, "codex");
  const script = `#!/bin/bash
set -euo pipefail
if [[ "\${1:-}" == "exec" && "\${2:-}" == "--help" ]]; then
  echo "Usage: codex exec"
  echo "  --sandbox"
  echo "sandbox permission profiles"
  exit 0
fi
if [[ "\${1:-}" == "sandbox" && ("\${2:-}" == "--help" || "\${2:-}" == "-h") ]]; then
  echo "Usage: codex sandbox --permission-profile NAME -P NAME -C DIR -- COMMAND"
  exit 0
fi
if [[ "\${1:-}" == "sandbox" ]]; then
  shift
  PROFILE=""
  CD=""
  while [[ \$# -gt 0 ]]; do
    case "\$1" in
      -P|--permission-profile) PROFILE="\$2"; shift 2 ;;
      -C|--cd) CD="\$2"; shift 2 ;;
      --) shift; break ;;
      *) shift ;;
    esac
  done
  if [[ "\$PROFILE" != "lewo-reviewer" ]]; then
    echo "unexpected profile" >&2
    exit 2
  fi
  if [[ -z "\$CD" ]]; then
    echo "missing -C" >&2
    exit 2
  fi
  if ! command -v bwrap >/dev/null 2>&1; then
    echo "bwrap required for fake sandbox" >&2
    exit 2
  fi
  # Match sealed lewo-reviewer network.enabled=false (no host net inherit).
  exec bwrap --die-with-parent --unshare-net \\
    --ro-bind "\$CD" "\$CD" \\
    --ro-bind /usr /usr \\
    --ro-bind /bin /bin \\
    --ro-bind /lib /lib \\
    --ro-bind-try /lib64 /lib64 \\
    --ro-bind-try /lib/x86_64-linux-gnu /lib/x86_64-linux-gnu \\
    --proc /proc \\
    --dev /dev \\
    --chdir "\$CD" \\
    -- "\$@"
fi
echo "unsupported" >&2
exit 2
`;
  fs.writeFileSync(abs, script, { mode: 0o755 });
  return abs;
}
