import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { digestCleanupWorkspaceInput } from "../src/canonical/activity-input.js";
import { brandActivityInputDigest } from "../src/decode/digests.js";
import { DecodeError } from "../src/decode/errors.js";
import { decodeCachedWorkspaceRevisionMeasurement } from "../src/decode/workspace-activity.js";
import { FilesystemLocalIdempotencyStore } from "../src/storage/local-idempotency-store.js";
import { makeTempStorageRoot } from "../src/storage/atomic-file.js";
import { OrchestrationBoundaryError } from "../src/storage/errors.js";
import { runRootSegments } from "../src/storage/layout.js";
import { hashToSafeFileStem } from "../src/storage/opaque-id.js";
import {
  fakeImplementationReportBinding,
  makeGitRepo,
  makeWorkspaceService,
  newCorrelationId,
  scopeFor,
  TA007_REPO_KEY,
  TA007_TASK_KEY,
} from "./helpers/ta007-fixtures.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";

const DIGEST_A = brandActivityInputDigest(`sha256:${"11".repeat(32)}`);
const DIGEST_B = brandActivityInputDigest(`sha256:${"22".repeat(32)}`);

describe("TA007 Local idempotency store", () => {
  it("7. same key + same digest → exact persisted output reuse", () => {
    const root = makeTempStorageRoot();
    const store = new FilesystemLocalIdempotencyStore(root);
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const key = `${scope}:workspace:0`;
    const output = { id: "ws-reuse" };
    store.commit({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "prepareWorkspace",
      canonicalInputDigest: DIGEST_A,
      output,
    });
    const hit = store.beginOrReuse<typeof output>({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "prepareWorkspace",
      canonicalInputDigest: DIGEST_A,
    });
    assert.equal(hit.kind, "reuse");
    if (hit.kind === "reuse") {
      assert.deepEqual(hit.output, output);
    }
  });

  it("8. same key + different digest → orchestration_invariant_failed", () => {
    const root = makeTempStorageRoot();
    const store = new FilesystemLocalIdempotencyStore(root);
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const key = `${scope}:workspace:0`;
    store.commit({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "prepareWorkspace",
      canonicalInputDigest: DIGEST_A,
      output: { ok: true },
    });
    assert.throws(
      () =>
        store.beginOrReuse({
          executionScopeKey: scope,
          idempotencyKey: key,
          activityName: "prepareWorkspace",
          canonicalInputDigest: DIGEST_B,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("9. store re-instantiation still reuses record", () => {
    const root = makeTempStorageRoot();
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const key = `${scope}:cleanup`;
    const first = new FilesystemLocalIdempotencyStore(root);
    first.commit({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "cleanupWorkspace",
      canonicalInputDigest: DIGEST_A,
      output: { cleaned: true },
    });
    const second = new FilesystemLocalIdempotencyStore(root);
    const hit = second.beginOrReuse<{ cleaned: true }>({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "cleanupWorkspace",
      canonicalInputDigest: DIGEST_A,
    });
    assert.equal(hit.kind, "reuse");
  });

  it("10. two ExecutionScopeKeys do not collide", () => {
    const root = makeTempStorageRoot();
    const store = new FilesystemLocalIdempotencyStore(root);
    const scopeA = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const scopeB = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    assert.notEqual(scopeA, scopeB);
    store.commit({
      executionScopeKey: scopeA,
      idempotencyKey: `${scopeA}:workspace:0`,
      activityName: "prepareWorkspace",
      canonicalInputDigest: DIGEST_A,
      output: { scope: "A" },
    });
    store.commit({
      executionScopeKey: scopeB,
      idempotencyKey: `${scopeB}:workspace:0`,
      activityName: "prepareWorkspace",
      canonicalInputDigest: DIGEST_A,
      output: { scope: "B" },
    });
    const hitA = store.beginOrReuse<{ scope: string }>({
      executionScopeKey: scopeA,
      idempotencyKey: `${scopeA}:workspace:0`,
      activityName: "prepareWorkspace",
      canonicalInputDigest: DIGEST_A,
    });
    const hitB = store.beginOrReuse<{ scope: string }>({
      executionScopeKey: scopeB,
      idempotencyKey: `${scopeB}:workspace:0`,
      activityName: "prepareWorkspace",
      canonicalInputDigest: DIGEST_A,
    });
    assert.equal(hitA.kind, "reuse");
    assert.equal(hitB.kind, "reuse");
    if (hitA.kind === "reuse" && hitB.kind === "reuse") {
      assert.equal(hitA.output.scope, "A");
      assert.equal(hitB.output.scope, "B");
    }
  });

  it("R23. cached Activity outputs are not authority (all four Activities)", () => {
    const { repoRoot, headCommit } = makeGitRepo();

    // 1. valid-shaped wrong cached WorkspaceRef
    {
      const { service } = makeWorkspaceService(repoRoot);
      const correlation = newCorrelationId();
      const scope = scopeFor({
        workflowId: `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`,
        requestCorrelationId: correlation,
      });
      service.prepareWorkspace({
        repositoryKey: TA007_REPO_KEY,
        baseRevision: headCommit,
        executionScopeKey: scope,
        taskKey: TA007_TASK_KEY,
        requestCorrelationId: correlation,
      });
      const key = `${scope}:workspace:0`;
      const idemPath = idempotencyPath(service.capabilities.idempotencyRoot, scope, key);
      const envelope = readEnvelope(idemPath);
      envelope.output = { id: "ws1." + "f".repeat(64) };
      rewriteIdempotency(idemPath, envelope);
      assert.throws(
        () =>
          service.prepareWorkspace({
            repositoryKey: TA007_REPO_KEY,
            baseRevision: headCommit,
            executionScopeKey: scope,
            taskKey: TA007_TASK_KEY,
            requestCorrelationId: correlation,
          }),
        (err: unknown) =>
          err instanceof OrchestrationBoundaryError &&
          err.code === "orchestration_invariant_failed",
      );
    }

    // 2. valid-shaped measurement with altered binding/metadata
    {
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
      service.measureWorkspaceRevision({
        workspaceRef: ws,
        executionScopeKey: scope,
        taskKey: TA007_TASK_KEY,
        requestCorrelationId: correlation,
        logicalImplementationAttempt: 0,
      });
      const key = `${scope}:measure-revision:0`;
      const idemPath = idempotencyPath(service.capabilities.idempotencyRoot, scope, key);
      const envelope = readEnvelope(idemPath);
      const output = envelope.output as {
        measurement: { ref: string; digest: string };
        workspaceRef: { id: string };
        treeRevision: string;
        executionScopeKey: string;
        taskKey: string;
        requestCorrelationId: string;
        logicalImplementationAttempt: number;
      };
      output.measurement = {
        ref: "ar1." + "a".repeat(64),
        digest: `sha256:${"bb".repeat(32)}`,
      };
      envelope.output = output;
      rewriteIdempotency(idemPath, envelope);
      assert.throws(
        () =>
          service.measureWorkspaceRevision({
            workspaceRef: ws,
            executionScopeKey: scope,
            taskKey: TA007_TASK_KEY,
            requestCorrelationId: correlation,
            logicalImplementationAttempt: 0,
          }),
        (err: unknown) =>
          err instanceof OrchestrationBoundaryError &&
          (err.code === "orchestration_invariant_failed" ||
            err.code === "artifact_digest_mismatch"),
      );
    }

    // 3. valid-shaped ReviewSnapshotRef with altered AuthorizationDigest
    {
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
      const impl = fakeImplementationReportBinding("r23a");
      service.prepareReviewSnapshot({
        workspaceRef: ws,
        treeRevision: measured.treeRevision,
        implementationReport: impl,
        executionScopeKey: scope,
        taskKey: TA007_TASK_KEY,
        requestCorrelationId: correlation,
        logicalReviewAttempt: 0,
      });
      const key = findSnapshotIdempotencyKey(service.capabilities.idempotencyRoot, scope);
      const idemPath = idempotencyPath(service.capabilities.idempotencyRoot, scope, key);
      const envelope = readEnvelope(idemPath);
      const output = envelope.output as {
        authorization: unknown;
        authorizationDigest: string;
      };
      output.authorizationDigest = `sha256:${"ff".repeat(32)}`;
      envelope.output = output;
      rewriteIdempotency(idemPath, envelope);
      assert.throws(
        () =>
          service.prepareReviewSnapshot({
            workspaceRef: ws,
            treeRevision: measured.treeRevision,
            implementationReport: impl,
            executionScopeKey: scope,
            taskKey: TA007_TASK_KEY,
            requestCorrelationId: correlation,
            logicalReviewAttempt: 0,
          }),
        (err: unknown) =>
          err instanceof OrchestrationBoundaryError &&
          err.code === "artifact_digest_mismatch",
      );
    }

    // 4. valid-shaped ReviewSnapshotRef with altered authorization + stale digest
    {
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
      const impl = fakeImplementationReportBinding("r23b");
      service.prepareReviewSnapshot({
        workspaceRef: ws,
        treeRevision: measured.treeRevision,
        implementationReport: impl,
        executionScopeKey: scope,
        taskKey: TA007_TASK_KEY,
        requestCorrelationId: correlation,
        logicalReviewAttempt: 0,
      });
      const key = findSnapshotIdempotencyKey(service.capabilities.idempotencyRoot, scope);
      const idemPath = idempotencyPath(service.capabilities.idempotencyRoot, scope, key);
      const envelope = readEnvelope(idemPath);
      const output = envelope.output as {
        authorization: {
          createdForTaskKey: string;
          [k: string]: unknown;
        };
        authorizationDigest: string;
      };
      output.authorization = {
        ...output.authorization,
        createdForTaskKey: "forged-task",
      };
      // Keep old digest (syntactically valid, no longer matching payload).
      envelope.output = output;
      rewriteIdempotency(idemPath, envelope);
      assert.throws(
        () =>
          service.prepareReviewSnapshot({
            workspaceRef: ws,
            treeRevision: measured.treeRevision,
            implementationReport: impl,
            executionScopeKey: scope,
            taskKey: TA007_TASK_KEY,
            requestCorrelationId: correlation,
            logicalReviewAttempt: 0,
          }),
        (err: unknown) =>
          err instanceof OrchestrationBoundaryError &&
          (err.code === "artifact_digest_mismatch" ||
            err.code === "orchestration_invariant_failed"),
      );
    }

    // 5. cleanup {cleaned:true} with contradictory durable state
    {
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
      const cleanupKey = `${scope}:cleanup`;
      const realDigest = digestCleanupWorkspaceInput({
        workspaceRef: ws,
        executionScopeKey: scope,
        requestCorrelationId: correlation,
      });
      service.idempotencyStore.commit({
        executionScopeKey: scope,
        idempotencyKey: cleanupKey,
        activityName: "cleanupWorkspace",
        canonicalInputDigest: realDigest,
        output: { cleaned: true },
      });

      assert.throws(
        () =>
          service.cleanupWorkspace({
            workspaceRef: ws,
            executionScopeKey: scope,
            requestCorrelationId: correlation,
          }),
        (err: unknown) =>
          err instanceof OrchestrationBoundaryError &&
          err.code === "orchestration_invariant_failed",
      );
      const live = service.workspaceRegistry.lookup({
        workspaceRef: ws,
        executionScopeKey: scope,
      });
      assert.equal(live.kind, "found");
    }
  });

  it("R23b. cached measurement with unsafe attempt / invalid UUID / invalid taskKey fail closed", () => {
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const base = {
      measurement: {
        ref: "ar1." + "a".repeat(64),
        digest: `sha256:${"bb".repeat(32)}`,
      },
      workspaceRef: { id: "ws1." + "c".repeat(64) },
      treeRevision: "d".repeat(40),
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: newCorrelationId(),
      logicalImplementationAttempt: 0,
    };
    assert.throws(
      () =>
        decodeCachedWorkspaceRevisionMeasurement({
          ...base,
          logicalImplementationAttempt: Number.MAX_SAFE_INTEGER + 1,
        }),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () =>
        decodeCachedWorkspaceRevisionMeasurement({
          ...base,
          requestCorrelationId: "not-uuid",
        }),
      (err: unknown) => err instanceof DecodeError,
    );
    assert.throws(
      () =>
        decodeCachedWorkspaceRevisionMeasurement({
          ...base,
          taskKey: "BAD KEY",
        }),
      (err: unknown) => err instanceof DecodeError,
    );
  });

  it("R24. concurrent idempotency commit same identity converges; different outputs do not overwrite", async () => {
    const root = makeTempStorageRoot();
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const key = `${scope}:workspace:0`;
    const same = { id: "ws1." + "a".repeat(64) };
    const [a, b] = await Promise.all([
      commitInChild(root, scope, key, DIGEST_A, same),
      commitInChild(root, scope, key, DIGEST_A, same),
    ]);
    assert.equal(a.ok && b.ok, true);
    const store = new FilesystemLocalIdempotencyStore(root);
    const hit = store.beginOrReuse<typeof same>({
      executionScopeKey: scope,
      idempotencyKey: key,
      activityName: "prepareWorkspace",
      canonicalInputDigest: DIGEST_A,
    });
    assert.equal(hit.kind, "reuse");
    if (hit.kind === "reuse") {
      assert.deepEqual(hit.output, same);
    }

    const root2 = makeTempStorageRoot();
    const scope2 = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const key2 = `${scope2}:workspace:0`;
    const outA = { id: "ws1." + "b".repeat(64) };
    const outB = { id: "ws1." + "c".repeat(64) };
    const raced = await Promise.all([
      commitInChild(root2, scope2, key2, DIGEST_A, outA),
      commitInChild(root2, scope2, key2, DIGEST_A, outB),
    ]);
    const okCount = raced.filter((r) => r.ok).length;
    assert.equal(okCount >= 1, true);
    const store2 = new FilesystemLocalIdempotencyStore(root2);
    const hit2 = store2.beginOrReuse<{ id: string }>({
      executionScopeKey: scope2,
      idempotencyKey: key2,
      activityName: "prepareWorkspace",
      canonicalInputDigest: DIGEST_A,
    });
    assert.equal(hit2.kind, "reuse");
    if (hit2.kind === "reuse") {
      assert.equal(
        hit2.output.id === outA.id || hit2.output.id === outB.id,
        true,
      );
    }
  });
});

function idempotencyPath(
  idempotencyRoot: string,
  scope: string,
  key: string,
): string {
  return path.join(
    idempotencyRoot,
    ...runRootSegments(scope as never),
    "idempotency",
    `${hashToSafeFileStem(key)}.json`,
  );
}

function readEnvelope(idemPath: string): {
  output: unknown;
  canonicalInputDigest?: unknown;
  [k: string]: unknown;
} {
  return JSON.parse(fs.readFileSync(idemPath, "utf8")) as {
    output: unknown;
    canonicalInputDigest?: unknown;
    [k: string]: unknown;
  };
}

function rewriteIdempotency(
  idemPath: string,
  envelope: { output: unknown; [k: string]: unknown },
): void {
  fs.chmodSync(idemPath, 0o600);
  fs.writeFileSync(idemPath, `${JSON.stringify(envelope)}\n`);
  fs.chmodSync(idemPath, 0o440);
}

function findSnapshotIdempotencyKey(idempotencyRoot: string, scope: string): string {
  const dir = path.join(idempotencyRoot, ...runRootSegments(scope as never), "idempotency");
  for (const name of fs.readdirSync(dir)) {
    const env = JSON.parse(
      fs.readFileSync(path.join(dir, name), "utf8"),
    ) as { activityName?: string; idempotencyKey?: string };
    if (env.activityName === "prepareReviewSnapshot" && env.idempotencyKey) {
      return env.idempotencyKey;
    }
  }
  throw new Error("prepareReviewSnapshot idempotency record not found");
}

function commitInChild(
  rootAbs: string,
  scope: string,
  key: string,
  digest: string,
  output: unknown,
): Promise<{ ok: boolean; code?: string }> {
  const modulePath = path.join(
    agentOrchestrationRoot(),
    "dist-test",
    "src",
    "storage",
    "local-idempotency-store.js",
  );
  const script = `
    const { FilesystemLocalIdempotencyStore } = require(${JSON.stringify(modulePath)});
    try {
      const store = new FilesystemLocalIdempotencyStore(${JSON.stringify(rootAbs)});
      store.commit({
        executionScopeKey: ${JSON.stringify(scope)},
        idempotencyKey: ${JSON.stringify(key)},
        activityName: "prepareWorkspace",
        canonicalInputDigest: ${JSON.stringify(digest)},
        output: ${JSON.stringify(output)},
      });
      process.stdout.write(JSON.stringify({ ok: true }));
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
        resolve(JSON.parse(stdout) as { ok: boolean; code?: string });
      } catch {
        reject(new Error(`child commit failed: ${stdout} ${stderr}`));
      }
    });
  });
}
