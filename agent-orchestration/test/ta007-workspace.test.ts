import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { OrchestrationBoundaryError } from "../src/storage/errors.js";
import { runRootSegments } from "../src/storage/layout.js";
import {
  deriveWorkspaceRefId,
  hashToSafeFileStem,
} from "../src/storage/opaque-id.js";
import { resolveContainedPath } from "../src/storage/safe-path.js";
import {
  assertExactTreeObject,
  readRealIndexHash,
} from "../src/workspace/git-workspace.js";
import {
  deleteWorktreeFile,
  makeGitRepo,
  makeWorkspaceService,
  newCorrelationId,
  scopeFor,
  TA007_REPO_KEY,
  TA007_TASK_KEY,
  writeWorktreeFile,
} from "./helpers/ta007-fixtures.js";

describe("TA007 Workspace activities (service core)", () => {
  it("11-12. prepareWorkspace produces opaque WorkspaceRef at exact base revision", () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const { service } = makeWorkspaceService(repoRoot);
    const correlation = newCorrelationId();
    const scope = scopeFor({
      workflowId: `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`,
      requestCorrelationId: correlation,
    });
    const ref = service.prepareWorkspace({
      repositoryKey: TA007_REPO_KEY,
      baseRevision: headCommit,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
    });
    assert.match(ref.id, /^ws1\.[0-9a-f]{64}$/);
    assert.equal(ref.id.includes("/"), false);
    assert.equal(ref.id.includes(headCommit), false);
    const resolved = service.workspaceRegistry.resolve({
      workspaceRef: ref,
      executionScopeKey: scope,
    });
    assert.equal(
      fs.readFileSync(path.join(resolved.absPath, "README.md"), "utf8"),
      "base\n",
    );
    const gitHead = spawnSync("git", ["rev-parse", "HEAD"], {
      cwd: resolved.absPath,
      encoding: "utf8",
    }).stdout.trim();
    assert.equal(gitHead, headCommit);
  });

  it("13. tracked content modification independently changes tree", () => {
    const ctx = preparedWorkspace();
    const baseline = measure(ctx, 0);
    const indexBefore = readRealIndexHash(ctx.worktree);
    writeWorktreeFile(ctx.worktree, "README.md", "edited\n");
    const measured = measure(ctx, 1);
    assert.notEqual(measured.treeRevision, baseline.treeRevision);
    assert.equal(readRealIndexHash(ctx.worktree), indexBefore);
  });

  it("14. tracked deletion independently changes tree", () => {
    const ctx = preparedWorkspace();
    const baseline = measure(ctx, 0);
    const indexBefore = readRealIndexHash(ctx.worktree);
    deleteWorktreeFile(ctx.worktree, "README.md");
    const measured = measure(ctx, 1);
    assert.notEqual(measured.treeRevision, baseline.treeRevision);
    assert.equal(readRealIndexHash(ctx.worktree), indexBefore);
  });

  it("15. new unignored file independently changes tree", () => {
    const ctx = preparedWorkspace();
    const baseline = measure(ctx, 0);
    const indexBefore = readRealIndexHash(ctx.worktree);
    writeWorktreeFile(ctx.worktree, "added.txt", "new\n");
    const measured = measure(ctx, 1);
    assert.notEqual(measured.treeRevision, baseline.treeRevision);
    assert.equal(readRealIndexHash(ctx.worktree), indexBefore);
  });

  it("16. ignored untracked file does NOT enter measured tree; index unchanged", () => {
    const ctx = preparedWorkspace();
    writeWorktreeFile(ctx.worktree, ".gitignore", "ignored.txt\n");
    // Commit gitignore into the worktree measurement baseline via tracked add path:
    // measurement uses git add -A against temp index, so .gitignore itself changes tree.
    const withIgnore = measure(ctx, 0);
    const indexBefore = readRealIndexHash(ctx.worktree);
    writeWorktreeFile(ctx.worktree, "ignored.txt", "secret\n");
    const afterIgnored = measure(ctx, 1);
    assert.equal(afterIgnored.treeRevision, withIgnore.treeRevision);
    assert.equal(readRealIndexHash(ctx.worktree), indexBefore);
  });

  it("17. Measurement artifact verifies against binding", () => {
    const ctx = preparedWorkspace();
    const measured = measure(ctx, 0);
    const bytes = ctx.service.artifactStore.verify({
      executionScopeKey: ctx.scope,
      binding: measured.measurement,
    });
    const payload = JSON.parse(new TextDecoder().decode(bytes)) as {
      treeRevision: string;
      measurement?: unknown;
    };
    assert.equal(payload.treeRevision, measured.treeRevision);
    assert.equal("measurement" in payload, false);
  });

  it("18-19. Foreign scope rejected for workspace resolve/measure", () => {
    const ctx = preparedWorkspace();
    const foreignScope = scopeFor({
      workflowId: `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`,
      requestCorrelationId: newCorrelationId(),
    });
    assert.throws(
      () =>
        ctx.service.measureWorkspaceRevision({
          workspaceRef: ctx.workspaceRef,
          executionScopeKey: foreignScope,
          taskKey: TA007_TASK_KEY,
          requestCorrelationId: ctx.correlation,
          logicalImplementationAttempt: 0,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("20. Foreign logical implementation attempt cannot reuse cached measurement", () => {
    const ctx = preparedWorkspace();
    const m0 = measure(ctx, 0);
    const m1 = measure(ctx, 1);
    assert.notEqual(m0.measurement.ref, m1.measurement.ref);
    assert.equal(m0.logicalImplementationAttempt, 0);
    assert.equal(m1.logicalImplementationAttempt, 1);
  });

  it("R5. prepareWorkspace crash after worktree before registry recovers", () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const { service } = makeWorkspaceService(repoRoot);
    const correlation = newCorrelationId();
    const scope = scopeFor({
      workflowId: `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`,
      requestCorrelationId: correlation,
    });
    const first = service.prepareWorkspace({
      repositoryKey: TA007_REPO_KEY,
      baseRevision: headCommit,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
    });
    // Simulate crash window: worktree exists, registry + idempotency missing.
    const fileStem = hashToSafeFileStem(first.id);
    const regPath = resolveContainedPath(
      service.capabilities.workspaceRegistryRoot,
      [...runRootSegments(scope), "workspace-registry", `${fileStem}.json`],
      { mustExist: true },
    );
    fs.unlinkSync(regPath);
    const idemDir = resolveContainedPath(
      service.capabilities.idempotencyRoot,
      [...runRootSegments(scope), "idempotency"],
      { mustExist: true },
    );
    for (const name of fs.readdirSync(idemDir)) {
      fs.unlinkSync(path.join(idemDir, name));
    }
    const recovered = service.prepareWorkspace({
      repositoryKey: TA007_REPO_KEY,
      baseRevision: headCommit,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
    });
    assert.equal(recovered.id, first.id);
    const resolved = service.workspaceRegistry.resolve({
      workspaceRef: recovered,
      executionScopeKey: scope,
    });
    assert.equal(
      spawnSync("git", ["rev-parse", "HEAD"], {
        cwd: resolved.absPath,
        encoding: "utf8",
      }).stdout.trim(),
      headCommit,
    );
  });

  it("R6. corrupt workspace registry is not interpreted as missing", () => {
    const ctx = preparedWorkspace();
    const fileStem = hashToSafeFileStem(ctx.workspaceRef.id);
    const regPath = resolveContainedPath(
      ctx.service.capabilities.workspaceRegistryRoot,
      [...runRootSegments(ctx.scope), "workspace-registry", `${fileStem}.json`],
      { mustExist: true },
    );
    fs.chmodSync(regPath, 0o600);
    fs.writeFileSync(regPath, "{not-json");
    // Clear idempotency so prepare retries into registry path.
    const idemDir = resolveContainedPath(
      ctx.service.capabilities.idempotencyRoot,
      [...runRootSegments(ctx.scope), "idempotency"],
      { mustExist: true },
    );
    for (const name of fs.readdirSync(idemDir)) {
      fs.unlinkSync(path.join(idemDir, name));
    }
    assert.throws(
      () =>
        ctx.service.prepareWorkspace({
          repositoryKey: TA007_REPO_KEY,
          baseRevision: ctx.headCommit,
          executionScopeKey: ctx.scope,
          taskKey: TA007_TASK_KEY,
          requestCorrelationId: ctx.correlation,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed" &&
        /corrupt workspace registry/.test(err.message),
    );
  });

  it("R7-R8. foreign cleanup WorkspaceRef rejects; does not poison correct cleanup", () => {
    const ctx = preparedWorkspace();
    assert.throws(
      () =>
        ctx.service.cleanupWorkspace({
          workspaceRef: {
            __brand: "WorkspaceRef",
            id: "ws1." + "f".repeat(64),
          },
          executionScopeKey: ctx.scope,
          requestCorrelationId: ctx.correlation,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
    const cleaned = ctx.service.cleanupWorkspace({
      workspaceRef: ctx.workspaceRef,
      executionScopeKey: ctx.scope,
      requestCorrelationId: ctx.correlation,
    });
    assert.deepEqual(cleaned, { cleaned: true });
  });

  it("R9. cleanup retry after worktree removed but registry present", () => {
    const ctx = preparedWorkspace();
    const resolved = ctx.service.workspaceRegistry.resolve({
      workspaceRef: ctx.workspaceRef,
      executionScopeKey: ctx.scope,
    });
    const repoRoot = path.dirname(
      spawnSync("git", ["rev-parse", "--path-format=absolute", "--git-common-dir"], {
        cwd: resolved.absPath,
        encoding: "utf8",
      }).stdout.trim(),
    );
    spawnSync("git", ["worktree", "remove", "--force", resolved.absPath], {
      cwd: repoRoot,
      encoding: "utf8",
    });
    spawnSync("git", ["worktree", "prune"], { cwd: repoRoot, encoding: "utf8" });
    const cleaned = ctx.service.cleanupWorkspace({
      workspaceRef: ctx.workspaceRef,
      executionScopeKey: ctx.scope,
      requestCorrelationId: ctx.correlation,
    });
    assert.deepEqual(cleaned, { cleaned: true });
  });

  it("R10. cleanup retry after registry cleared but idempotency not committed", () => {
    const ctx = preparedWorkspace();
    ctx.service.workspaceRegistry.clearAndTombstone({
      workspaceRef: ctx.workspaceRef,
      executionScopeKey: ctx.scope,
      repositoryKey: TA007_REPO_KEY,
    });
    // Remove worktree too so state matches cleaned workspace.
    const worktreePath = resolveContainedPath(ctx.service.storageRoot, [
      ...runRootSegments(ctx.scope),
      "workspaces",
      "wt0",
    ]);
    if (fs.existsSync(worktreePath)) {
      fs.rmSync(worktreePath, { recursive: true, force: true });
    }
    const cleaned = ctx.service.cleanupWorkspace({
      workspaceRef: ctx.workspaceRef,
      executionScopeKey: ctx.scope,
      requestCorrelationId: ctx.correlation,
    });
    assert.deepEqual(cleaned, { cleaned: true });
  });

  it("R25. cross-scope workspace symlink rejected on cleanup", () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const { service, storageRoot } = makeWorkspaceService(repoRoot);
    const corrA = newCorrelationId();
    const corrB = newCorrelationId();
    const scopeA = scopeFor({
      workflowId: `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`,
      requestCorrelationId: corrA,
    });
    const scopeB = scopeFor({
      workflowId: `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`,
      requestCorrelationId: corrB,
    });
    assert.notEqual(scopeA, scopeB);

    const wsA = service.prepareWorkspace({
      repositoryKey: TA007_REPO_KEY,
      baseRevision: headCommit,
      executionScopeKey: scopeA,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: corrA,
    });
    const wsB = service.prepareWorkspace({
      repositoryKey: TA007_REPO_KEY,
      baseRevision: headCommit,
      executionScopeKey: scopeB,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: corrB,
    });
    const pathA = service.workspaceRegistry.resolve({
      workspaceRef: wsA,
      executionScopeKey: scopeA,
    }).absPath;
    const pathB = service.workspaceRegistry.resolve({
      workspaceRef: wsB,
      executionScopeKey: scopeB,
    }).absPath;

    // Same configured repository; replace A wt0 with symlink to B wt0.
    fs.rmSync(pathA, { recursive: true, force: true });
    fs.symlinkSync(pathB, pathA);

    assert.throws(
      () =>
        service.cleanupWorkspace({
          workspaceRef: wsA,
          executionScopeKey: scopeA,
          requestCorrelationId: corrA,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );

    // B remains registered and usable.
    const stillB = service.workspaceRegistry.resolve({
      workspaceRef: wsB,
      executionScopeKey: scopeB,
    });
    assert.equal(fs.existsSync(stillB.absPath), true);
    assert.equal(fs.lstatSync(stillB.absPath).isSymbolicLink(), false);
    const measuredB = service.measureWorkspaceRevision({
      workspaceRef: wsB,
      executionScopeKey: scopeB,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: corrB,
      logicalImplementationAttempt: 0,
    });
    assert.match(measuredB.treeRevision, /^[0-9a-f]{40}$/);
    void storageRoot;
  });

  it("R26. orphan cross-scope symlink rejected on prepareWorkspace", () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const { service } = makeWorkspaceService(repoRoot);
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
    const pathB = service.workspaceRegistry.resolve({
      workspaceRef: wsB,
      executionScopeKey: scopeB,
    }).absPath;

    const corrA = newCorrelationId();
    const scopeA = scopeFor({
      workflowId: `lewo:v1:${TA007_REPO_KEY}:${TA007_TASK_KEY}`,
      requestCorrelationId: corrA,
    });
    const workspacesA = path.join(
      service.storageRoot,
      ...runRootSegments(scopeA),
      "workspaces",
    );
    fs.mkdirSync(workspacesA, { recursive: true, mode: 0o750 });
    fs.chmodSync(workspacesA, 0o750);
    const wt0A = path.join(workspacesA, "wt0");
    fs.symlinkSync(pathB, wt0A);

    assert.throws(
      () =>
        service.prepareWorkspace({
          repositoryKey: TA007_REPO_KEY,
          baseRevision: headCommit,
          executionScopeKey: scopeA,
          taskKey: TA007_TASK_KEY,
          requestCorrelationId: corrA,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );

    // Must not persist A registry or A idempotency success.
    const wsARef = {
      __brand: "WorkspaceRef" as const,
      id: deriveWorkspaceRefId({
        executionScopeKey: scopeA,
        workspaceSlot: "workspace:0",
      }),
    };
    assert.match(wsARef.id, /^ws1\./);
    const reg = service.workspaceRegistry.lookupRecord({
      workspaceRef: wsARef,
      executionScopeKey: scopeA,
    });
    assert.equal(reg.kind, "missing");
    const idemDir = path.join(
      service.capabilities.idempotencyRoot,
      ...runRootSegments(scopeA),
      "idempotency",
    );
    assert.equal(fs.existsSync(idemDir), false);
  });

  it("R26b. cleanup succeeds for valid own dirty non-symlink worktree", () => {
    const ctx = preparedWorkspace();
    assert.equal(fs.lstatSync(ctx.worktree).isSymbolicLink(), false);
    writeWorktreeFile(ctx.worktree, "dirty.txt", "local-edit\n");
    const cleaned = ctx.service.cleanupWorkspace({
      workspaceRef: ctx.workspaceRef,
      executionScopeKey: ctx.scope,
      requestCorrelationId: ctx.correlation,
    });
    assert.deepEqual(cleaned, { cleaned: true });
    assert.equal(fs.existsSync(ctx.worktree), false);
  });

  it("R32. cleanup rejects registry pointing at foreign worktree path", () => {
    const ctx = preparedWorkspace();
    const foreign = makeGitRepo();
    const foreignWt = resolveContainedPath(ctx.service.storageRoot, [
      ...runRootSegments(ctx.scope),
      "workspaces",
      "attacker",
    ]);
    fs.mkdirSync(path.dirname(foreignWt), { recursive: true, mode: 0o750 });
    spawnSync(
      "git",
      ["worktree", "add", "--detach", foreignWt, foreign.headCommit],
      { cwd: foreign.repoRoot, encoding: "utf8" },
    );
    assert.equal(fs.existsSync(foreignWt), true);

    const fileStem = hashToSafeFileStem(ctx.workspaceRef.id);
    const regPath = resolveContainedPath(
      ctx.service.capabilities.workspaceRegistryRoot,
      [...runRootSegments(ctx.scope), "workspace-registry", `${fileStem}.json`],
      { mustExist: true },
    );
    const record = JSON.parse(fs.readFileSync(regPath, "utf8")) as {
      relativeWorktreeSegments: string[];
      [k: string]: unknown;
    };
    record.relativeWorktreeSegments = ["workspaces", "attacker"];
    fs.chmodSync(regPath, 0o600);
    fs.writeFileSync(regPath, `${JSON.stringify(record)}\n`);
    fs.chmodSync(regPath, 0o440);

    assert.throws(
      () =>
        ctx.service.cleanupWorkspace({
          workspaceRef: ctx.workspaceRef,
          executionScopeKey: ctx.scope,
          requestCorrelationId: ctx.correlation,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
    assert.equal(fs.existsSync(foreignWt), true);
  });

  it("R33. registry/tombstone unknown fields fail closed", () => {
    const ctx = preparedWorkspace();
    const fileStem = hashToSafeFileStem(ctx.workspaceRef.id);
    const regPath = resolveContainedPath(
      ctx.service.capabilities.workspaceRegistryRoot,
      [...runRootSegments(ctx.scope), "workspace-registry", `${fileStem}.json`],
      { mustExist: true },
    );
    const record = JSON.parse(fs.readFileSync(regPath, "utf8")) as Record<
      string,
      unknown
    >;
    record.extra = true;
    fs.chmodSync(regPath, 0o600);
    fs.writeFileSync(regPath, `${JSON.stringify(record)}\n`);
    fs.chmodSync(regPath, 0o440);
    assert.throws(
      () =>
        ctx.service.workspaceRegistry.lookupRecord({
          workspaceRef: ctx.workspaceRef,
          executionScopeKey: ctx.scope,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("R12-R13. commit SHA rejected as TreeRevision; real tree SHA accepted", () => {
    const ctx = preparedWorkspace();
    const commit = ctx.headCommit;
    const tree = spawnSync("git", ["rev-parse", `${commit}^{tree}`], {
      cwd: ctx.worktree,
      encoding: "utf8",
    }).stdout.trim();
    assert.throws(
      () =>
        assertExactTreeObject({
          repositoryRoot: ctx.worktree,
          treeRevision: commit,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
    assert.doesNotThrow(() =>
      assertExactTreeObject({
        repositoryRoot: ctx.worktree,
        treeRevision: tree,
      }),
    );
    assert.throws(
      () =>
        ctx.service.prepareReviewSnapshot({
          workspaceRef: ctx.workspaceRef,
          treeRevision: commit,
          implementationReport: {
            ref: "ar1." + "a".repeat(64),
            digest: `sha256:${"11".repeat(32)}`,
          } as never,
          executionScopeKey: ctx.scope,
          taskKey: TA007_TASK_KEY,
          requestCorrelationId: ctx.correlation,
          logicalReviewAttempt: 0,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
  });
});

function preparedWorkspace(): {
  service: ReturnType<typeof makeWorkspaceService>["service"];
  scope: ReturnType<typeof scopeFor>;
  correlation: string;
  workspaceRef: { __brand: "WorkspaceRef"; id: string };
  worktree: string;
  headCommit: string;
} {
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
  return { service, scope, correlation, workspaceRef, worktree, headCommit };
}

function measure(
  ctx: ReturnType<typeof preparedWorkspace>,
  attempt: number,
) {
  return ctx.service.measureWorkspaceRevision({
    workspaceRef: ctx.workspaceRef,
    executionScopeKey: ctx.scope,
    taskKey: TA007_TASK_KEY,
    requestCorrelationId: ctx.correlation,
    logicalImplementationAttempt: attempt,
  });
}
