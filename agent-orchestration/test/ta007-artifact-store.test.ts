import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { FilesystemArtifactStore } from "../src/storage/filesystem-artifact-store.js";
import {
  atomicPublishBytes,
  makeTempStorageRoot,
} from "../src/storage/atomic-file.js";
import { OrchestrationBoundaryError } from "../src/storage/errors.js";
import { runRootSegments } from "../src/storage/layout.js";
import { ensureDirContained, resolveContainedPath } from "../src/storage/safe-path.js";
import { sha256ArtifactDigest } from "../src/validate/hash.js";
import { loadWorkspaceRuntimeConfig } from "../src/workspace/config.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";
import {
  fakeImplementationReportBinding,
  makeGitRepo,
  makeWorkspaceService,
  newCorrelationId,
  scopeFor,
  TA007_REPO_KEY,
  TA007_TASK_KEY,
} from "./helpers/ta007-fixtures.js";

describe("TA007 ArtifactStore / paths", () => {
  it("1. ArtifactRef is opaque, not a filesystem path", () => {
    const root = makeTempStorageRoot();
    const store = new FilesystemArtifactStore(root);
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const binding = store.publish({
      executionScopeKey: scope,
      logicalIdentity: "unit-1",
      bytes: new TextEncoder().encode("hello"),
    });
    assert.match(binding.ref, /^ar1\.[0-9a-f]{64}$/);
    assert.equal(binding.ref.includes("/"), false);
    assert.equal(binding.ref.includes(scope), false);
    assert.equal(binding.ref.includes(TA007_TASK_KEY), false);
  });

  it("2. Atomic publish returns digest of exact persisted bytes", () => {
    const root = makeTempStorageRoot();
    const store = new FilesystemArtifactStore(root);
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const bytes = new TextEncoder().encode("exact-bytes-2");
    const binding = store.publish({
      executionScopeKey: scope,
      logicalIdentity: "unit-2",
      bytes,
    });
    assert.equal(binding.digest, sha256ArtifactDigest(bytes));
    const read = store.read({ executionScopeKey: scope, ref: binding.ref });
    assert.deepEqual(Buffer.from(read), Buffer.from(bytes));
  });

  it("3. Mutated artifact bytes are detected", () => {
    const root = makeTempStorageRoot();
    const store = new FilesystemArtifactStore(root);
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const binding = store.publish({
      executionScopeKey: scope,
      logicalIdentity: "unit-3",
      bytes: new TextEncoder().encode("original"),
    });
    const artifactsDir = resolveContainedPath(root, [
      ...runRootSegments(scope),
      "artifacts",
    ], { mustExist: true });
    const files = fs.readdirSync(artifactsDir).filter((f) => !f.startsWith("."));
    assert.equal(files.length, 1);
    fs.chmodSync(path.join(artifactsDir, files[0]!), 0o600);
    fs.writeFileSync(path.join(artifactsDir, files[0]!), "mutated");
    assert.throws(
      () =>
        store.verify({
          executionScopeKey: scope,
          binding,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "artifact_digest_mismatch",
    );
  });

  it("4. Malicious logical IDs / path traversal cannot escape root", () => {
    const root = makeTempStorageRoot();
    const store = new FilesystemArtifactStore(root);
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const binding = store.publish({
      executionScopeKey: scope,
      logicalIdentity: "../../../etc/passwd",
      bytes: new TextEncoder().encode("x"),
    });
    assert.match(binding.ref, /^ar1\.[0-9a-f]{64}$/);
    const escaped = path.join(root, "..", "escaped-marker");
    assert.equal(fs.existsSync(escaped), false);
    const runDir = resolveContainedPath(root, runRootSegments(scope), {
      mustExist: true,
    });
    assert.ok(runDir.startsWith(fs.realpathSync(root)));
  });

  it("5. Symlink / path escape is rejected", () => {
    const root = makeTempStorageRoot();
    const outside = makeTempStorageRoot("lewo-outside-");
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const runDir = path.join(root, "runs", scope);
    fs.mkdirSync(runDir, { recursive: true });
    fs.symlinkSync(outside, path.join(runDir, "artifacts"));
    const store = new FilesystemArtifactStore(root);
    assert.throws(
      () =>
        store.publish({
          executionScopeKey: scope,
          logicalIdentity: "symlink-escape",
          bytes: new TextEncoder().encode("nope"),
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("6. Raw task/repository/correlation strings are not run directory names", () => {
    const root = makeTempStorageRoot();
    const store = new FilesystemArtifactStore(root);
    const correlation = newCorrelationId();
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:special-task",
      requestCorrelationId: correlation,
    });
    store.publish({
      executionScopeKey: scope,
      logicalIdentity: "unit-6",
      bytes: new TextEncoder().encode("y"),
    });
    const runs = fs.readdirSync(path.join(root, "runs"));
    assert.deepEqual(runs, [scope as string]);
    assert.equal(runs.includes(correlation), false);
    assert.equal(runs.includes("special-task"), false);
    assert.equal(runs.includes("demo-repo"), false);
  });

  it("R1. concurrent atomic publish same bytes → reuse", async () => {
    const root = makeTempStorageRoot();
    ensureDirContained(root, ["concurrent"]);
    const bytes = new TextEncoder().encode("same-concurrent-bytes");
    const results = await Promise.all([
      publishInChild(root, ["concurrent", "same.bin"], bytes),
      publishInChild(root, ["concurrent", "same.bin"], bytes),
    ]);
    assert.equal(results.filter((r) => r.ok).length, 2);
    const final = resolveContainedPath(root, ["concurrent", "same.bin"], {
      mustExist: true,
    });
    assert.deepEqual(fs.readFileSync(final), Buffer.from(bytes));
  });

  it("R2. concurrent atomic publish different bytes → no silent overwrite", async () => {
    const root = makeTempStorageRoot();
    ensureDirContained(root, ["concurrent"]);
    const bytesA = new TextEncoder().encode("winner-bytes-AAAAAAAA");
    const bytesB = new TextEncoder().encode("loser-bytes-BBBBBBBB");
    const results = await Promise.all([
      publishInChild(root, ["concurrent", "race.bin"], bytesA),
      publishInChild(root, ["concurrent", "race.bin"], bytesB),
    ]);
    const successes = results.filter((r) => r.ok);
    const failures = results.filter((r) => !r.ok);
    assert.equal(successes.length, 1);
    assert.equal(failures.length, 1);
    assert.equal(failures[0]!.code, "orchestration_invariant_failed");
    const final = resolveContainedPath(root, ["concurrent", "race.bin"], {
      mustExist: true,
    });
    const persisted = fs.readFileSync(final);
    const matchesA = Buffer.from(persisted).equals(Buffer.from(bytesA));
    const matchesB = Buffer.from(persisted).equals(Buffer.from(bytesB));
    assert.equal(matchesA || matchesB, true);
    assert.equal(matchesA && matchesB, false);
  });

  it("R3. leaf symlink cannot be read/published outside root", () => {
    const root = makeTempStorageRoot();
    const outside = makeTempStorageRoot("lewo-leaf-outside-");
    const secret = path.join(outside, "secret.bin");
    fs.writeFileSync(secret, "secret-bytes");
    ensureDirContained(root, ["leaf"]);
    const linkAbs = path.join(root, "leaf", "escape.bin");
    fs.symlinkSync(secret, linkAbs);
    assert.throws(
      () =>
        atomicPublishBytes({
          rootAbs: root,
          relativeSegments: ["leaf", "escape.bin"],
          bytes: new TextEncoder().encode("should-not-replace"),
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
    assert.equal(fs.readFileSync(secret, "utf8"), "secret-bytes");
  });

  it("R4. full-write publishes complete multi-chunk buffer", () => {
    const root = makeTempStorageRoot();
    ensureDirContained(root, ["fullwrite"]);
    const bytes = new Uint8Array(256 * 1024);
    for (let i = 0; i < bytes.length; i += 1) {
      bytes[i] = i % 251;
    }
    const published = atomicPublishBytes({
      rootAbs: root,
      relativeSegments: ["fullwrite", "large.bin"],
      bytes,
    });
    const read = fs.readFileSync(published.path);
    assert.equal(read.length, bytes.length);
    assert.deepEqual(read, Buffer.from(bytes));
  });

  it("R27. atomic final mode / same-byte safe reuse / unsafe existing mode", () => {
    const root = makeTempStorageRoot();
    ensureDirContained(root, ["mode"]);
    const bytes = new TextEncoder().encode("mode-bytes");
    const published = atomicPublishBytes({
      rootAbs: root,
      relativeSegments: ["mode", "final.bin"],
      bytes,
      mode: 0o440,
    });
    assert.equal(fs.statSync(published.path).mode & 0o777, 0o440);

    const reused = atomicPublishBytes({
      rootAbs: root,
      relativeSegments: ["mode", "final.bin"],
      bytes,
      mode: 0o440,
    });
    assert.equal(reused.reused, true);
    assert.equal(fs.statSync(reused.path).mode & 0o777, 0o440);

    fs.chmodSync(published.path, 0o600);
    assert.throws(
      () =>
        atomicPublishBytes({
          rootAbs: root,
          relativeSegments: ["mode", "final.bin"],
          bytes,
          mode: 0o440,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("R27b. SnapshotObject final has no write bits", () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const { service } = makeWorkspaceService(repoRoot);
    const correlation = newCorrelationId();
    const scope = scopeFor({
      workflowId: `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`,
      requestCorrelationId: correlation,
    });
    const ws = service.prepareWorkspace({
      repositoryKey: TA007_REPO_KEY,
      baseRevision: headCommit,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
    });
    const measured = service.measureWorkspaceRevision({
      workspaceRef: ws,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
      logicalImplementationAttempt: 0,
    });
    const snap = service.prepareReviewSnapshot({
      workspaceRef: ws,
      treeRevision: measured.treeRevision,
      implementationReport: fakeImplementationReportBinding("mode"),
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
      logicalReviewAttempt: 0,
    });
    const objectPath = resolveContainedPath(
      service.capabilities.snapshotObjectsRoot,
      ["snapshots", "objects", snap.authorization.objectRef.objectId],
      { mustExist: true },
    );
    const mode = fs.statSync(objectPath).mode & 0o777;
    assert.equal(mode & 0o222, 0);
    assert.equal(mode, 0o440);
  });

  it("R28. storage-root / internal-dir permissions", () => {
    const { repoRoot } = makeGitRepo();

    const badRoot = makeTempStorageRoot("lewo-bad-root-");
    fs.chmodSync(badRoot, 0o777);
    assert.throws(
      () =>
        loadWorkspaceRuntimeConfig({
          LEWO_STORAGE_ROOT: badRoot,
          LEWO_REPOSITORY_KEY: "demo-repo",
          LEWO_REPOSITORY_ROOT: repoRoot,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed" &&
        !String((err as Error).message).includes(badRoot),
    );

    const okRoot = makeTempStorageRoot("lewo-ok-root-");
    fs.chmodSync(okRoot, 0o750);
    const cfg = loadWorkspaceRuntimeConfig({
      LEWO_STORAGE_ROOT: okRoot,
      LEWO_REPOSITORY_KEY: "demo-repo",
      LEWO_REPOSITORY_ROOT: repoRoot,
    });
    assert.equal(
      cfg.capabilities.workspacesRoot.startsWith(fs.realpathSync(okRoot)),
      true,
    );

    const root = makeTempStorageRoot();
    const runs = path.join(root, "runs");
    fs.mkdirSync(runs, { mode: 0o777 });
    fs.chmodSync(runs, 0o777);
    assert.throws(
      () =>
        new FilesystemArtifactStore(root).publish({
          executionScopeKey: scopeFor({
            workflowId: "lewo:v1:demo-repo:demo-task",
            requestCorrelationId: newCorrelationId(),
          }),
          logicalIdentity: "perm-reject",
          bytes: new TextEncoder().encode("x"),
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );

    const root2 = makeTempStorageRoot();
    const snapshots = path.join(root2, "snapshots");
    fs.mkdirSync(snapshots, { mode: 0o777 });
    fs.chmodSync(snapshots, 0o777);
    assert.throws(
      () => ensureDirContained(root2, ["snapshots", "objects"]),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
  });
});

function publishInChild(
  rootAbs: string,
  relativeSegments: string[],
  bytes: Uint8Array,
): Promise<{ ok: boolean; code?: string; reused?: boolean }> {
  const modulePath = path.join(
    agentOrchestrationRoot(),
    "dist-test",
    "src",
    "storage",
    "atomic-file.js",
  );
  const script = `
    const { atomicPublishBytes } = require(${JSON.stringify(modulePath)});
    try {
      const result = atomicPublishBytes({
        rootAbs: ${JSON.stringify(rootAbs)},
        relativeSegments: ${JSON.stringify(relativeSegments)},
        bytes: Buffer.from(${JSON.stringify(Buffer.from(bytes).toString("base64"))}, "base64"),
      });
      process.stdout.write(JSON.stringify({ ok: true, reused: result.reused }));
    } catch (error) {
      process.stdout.write(JSON.stringify({
        ok: false,
        code: error && error.code ? String(error.code) : "unknown",
      }));
      process.exitCode = 0;
    }
  `;
  return new Promise((resolve, reject) => {
    const child = spawn(process.execPath, ["-e", script], {
      stdio: ["ignore", "pipe", "pipe"],
    });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk) => {
      stdout += String(chunk);
    });
    child.stderr.on("data", (chunk) => {
      stderr += String(chunk);
    });
    child.on("error", reject);
    child.on("close", () => {
      try {
        resolve(JSON.parse(stdout) as { ok: boolean; code?: string; reused?: boolean });
      } catch {
        reject(new Error(`child publish failed: ${stdout} ${stderr}`));
      }
    });
  });
}
