import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import {
  buildClientConnectionConnectOptions,
  buildNativeConnectionConnectOptions,
  loadTemporalConnectionConfig,
} from "../src/runtime/temporal-connection.js";
import { loadRuntimeMode } from "../src/runtime/mode.js";
import {
  assertIndependentCapabilityRoots,
  resolveRequiredCapabilityRoots,
  validateProductionCapabilityRoot,
} from "../src/runtime/capability-roots.js";
import { ARTIFACT_ROLE_MATRIX } from "../src/runtime/artifact-authority.js";
import { FilesystemArtifactStore } from "../src/storage/filesystem-artifact-store.js";
import { OrchestrationBoundaryError } from "../src/storage/errors.js";
import { makeTempStorageRoot } from "../src/storage/atomic-file.js";
import { runRootSegments } from "../src/storage/layout.js";
import { hashToSafeFileStem } from "../src/storage/opaque-id.js";
import { ensureDirContained } from "../src/storage/safe-path.js";
import { loadWorkspaceRuntimeConfig } from "../src/workspace/config.js";
import { loadExecutorRuntimeConfig } from "../src/executor/config.js";
import { loadReportValidatorRuntimeConfig } from "../src/report-validator/config.js";
import { loadCommitRuntimeConfig } from "../src/commit/config.js";
import {
  createDetachedWorktree,
  measureAndArchiveWorktreeTree,
  measureTrustedTreeRevision,
  removeWorktree,
} from "../src/workspace/git-workspace.js";
import { observeTreeRevisionFromGitArchiveTar } from "../src/reviewer/snapshot-observe.js";
import {
  makeGitRepo,
  makeWorkspaceService,
  scopeFor,
  newCorrelationId,
  writeWorktreeFile,
  fakeImplementationReportBinding,
  TA007_REPO_KEY,
  TA007_TASK_KEY,
} from "./helpers/ta007-fixtures.js";
import {
  makeDevCapabilityLayout,
  workspaceCapabilitiesFromLayout,
  executorCapabilitiesFromLayout,
  reportValidatorCapabilitiesFromLayout,
  commitCapabilitiesFromLayout,
} from "./helpers/ta013-capabilities.js";

function assertBoundary(fn: () => unknown, messageIncludes?: string): void {
  assert.throws(fn, (err: unknown) => {
    if (!(err instanceof OrchestrationBoundaryError)) {
      return false;
    }
    if (messageIncludes && !err.message.includes(messageIncludes)) {
      return false;
    }
    // Fail closed: no absolute infrastructure paths or PEM material in errors.
    assert.equal(err.message.includes("/home/"), false);
    assert.equal(err.message.includes("BEGIN "), false);
    assert.equal(err.message.includes("PRIVATE KEY"), false);
    assert.equal(err.message.includes("-----"), false);
    return true;
  });
}

function writeTlsMaterial(dir: string): {
  ca: string;
  cert: string;
  key: string;
} {
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  const ca = path.join(dir, "ca.pem");
  const cert = path.join(dir, "client.crt");
  const key = path.join(dir, "client.key");
  fs.writeFileSync(ca, "ca-bytes\n", { mode: 0o644 });
  fs.writeFileSync(cert, "cert-bytes\n", { mode: 0o644 });
  fs.writeFileSync(key, "key-bytes\n", { mode: 0o600 });
  return { ca, cert, key };
}

function productionTlsEnv(material: {
  ca: string;
  cert: string;
  key: string;
}): NodeJS.ProcessEnv {
  return {
    LEWO_RUNTIME_MODE: "production",
    TEMPORAL_ADDRESS: "temporal.internal:7233",
    TEMPORAL_NAMESPACE: "prod",
    TEMPORAL_TLS_CA_PATH: material.ca,
    TEMPORAL_TLS_CERT_PATH: material.cert,
    TEMPORAL_TLS_KEY_PATH: material.key,
  };
}

function listGitObjectFiles(objectsDir: string): string[] {
  const out: string[] = [];
  if (!fs.existsSync(objectsDir)) {
    return out;
  }
  for (const entry of fs.readdirSync(objectsDir)) {
    if (entry === "info" || entry === "pack") {
      const nested = path.join(objectsDir, entry);
      if (!fs.existsSync(nested)) {
        continue;
      }
      for (const child of fs.readdirSync(nested, { recursive: true })) {
        const abs = path.join(nested, String(child));
        if (fs.statSync(abs).isFile()) {
          out.push(path.relative(objectsDir, abs));
        }
      }
      continue;
    }
    const bucket = path.join(objectsDir, entry);
    if (!fs.statSync(bucket).isDirectory()) {
      continue;
    }
    for (const obj of fs.readdirSync(bucket)) {
      out.push(path.join(entry, obj));
    }
  }
  return out.sort();
}

function artifactLeafSegments(
  scope: ReturnType<typeof scopeFor>,
  ref: string,
): string[] {
  return [...runRootSegments(scope), "artifacts", hashToSafeFileStem(ref)];
}

function walkSourceFiles(dirAbs: string): string[] {
  const out: string[] = [];
  for (const entry of fs.readdirSync(dirAbs, { withFileTypes: true })) {
    const abs = path.join(dirAbs, entry.name);
    if (entry.isDirectory()) {
      out.push(...walkSourceFiles(abs));
      continue;
    }
    if (entry.isFile() && entry.name.endsWith(".ts")) {
      out.push(abs);
    }
  }
  return out;
}

function inventoryGitMeta(repoRoot: string): {
  objects: string[];
  refs: string[];
  packedRefs: string | null;
  config: string;
  worktrees: string[];
} {
  const gitDir = path.join(repoRoot, ".git");
  const objectsDir = path.join(gitDir, "objects");
  const refsDir = path.join(gitDir, "refs");
  const worktreesDir = path.join(gitDir, "worktrees");
  const packedRefsPath = path.join(gitDir, "packed-refs");
  const configPath = path.join(gitDir, "config");

  function listFiles(root: string): string[] {
    if (!fs.existsSync(root)) {
      return [];
    }
    const out: string[] = [];
    for (const child of fs.readdirSync(root, { recursive: true })) {
      const abs = path.join(root, String(child));
      if (fs.statSync(abs).isFile()) {
        out.push(path.relative(gitDir, abs));
      }
    }
    return out.sort();
  }

  return {
    objects: listGitObjectFiles(objectsDir),
    refs: listFiles(refsDir),
    packedRefs: fs.existsSync(packedRefsPath)
      ? fs.readFileSync(packedRefsPath, "utf8")
      : null,
    config: fs.readFileSync(configPath, "utf8"),
    worktrees: listFiles(worktreesDir),
  };
}

describe("TA013.1 runtime mode", () => {
  it("defaults to development", () => {
    assert.equal(loadRuntimeMode({}), "development");
  });

  it("accepts explicit development and production", () => {
    assert.equal(loadRuntimeMode({ LEWO_RUNTIME_MODE: "development" }), "development");
    assert.equal(loadRuntimeMode({ LEWO_RUNTIME_MODE: "production" }), "production");
  });

  it("rejects unknown modes", () => {
    assertBoundary(() => loadRuntimeMode({ LEWO_RUNTIME_MODE: "staging" }));
  });
});

describe("TA013.1 Temporal connection / mTLS", () => {
  it("development loopback configuration still works without TLS", () => {
    const cfg = loadTemporalConnectionConfig({
      LEWO_RUNTIME_MODE: "development",
    });
    assert.equal(cfg.mode, "development");
    assert.equal(cfg.address, "127.0.0.1:7233");
    assert.equal(cfg.namespace, "lewo-agent-dev");
    assert.equal(cfg.tls, undefined);
    assert.deepEqual(buildNativeConnectionConnectOptions(cfg), {
      address: cfg.address,
    });
    assert.deepEqual(buildClientConnectionConnectOptions(cfg), {
      address: cfg.address,
    });
  });

  it("production without explicit Temporal address fails", () => {
    assertBoundary(
      () =>
        loadTemporalConnectionConfig({
          LEWO_RUNTIME_MODE: "production",
          TEMPORAL_NAMESPACE: "prod",
        }),
      "TEMPORAL_ADDRESS",
    );
  });

  it("production without namespace fails", () => {
    assertBoundary(
      () =>
        loadTemporalConnectionConfig({
          LEWO_RUNTIME_MODE: "production",
          TEMPORAL_ADDRESS: "temporal.internal:7233",
        }),
      "TEMPORAL_NAMESPACE",
    );
  });

  it("production without TLS fails", () => {
    assertBoundary(
      () =>
        loadTemporalConnectionConfig({
          LEWO_RUNTIME_MODE: "production",
          TEMPORAL_ADDRESS: "temporal.internal:7233",
          TEMPORAL_NAMESPACE: "prod",
        }),
      "TEMPORAL_TLS",
    );
  });

  it("TEMPORAL_ALLOW_NON_LOOPBACK alone cannot authorize production", () => {
    assertBoundary(
      () =>
        loadTemporalConnectionConfig({
          LEWO_RUNTIME_MODE: "production",
          TEMPORAL_ALLOW_NON_LOOPBACK: "1",
          TEMPORAL_ADDRESS: "temporal.internal:7233",
          TEMPORAL_NAMESPACE: "prod",
        }),
      "TEMPORAL_TLS",
    );
  });

  it("private key accepts exactly 0400 and 0600; rejects other modes", () => {
    const base = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta013-tls-mode-"));
    const material = writeTlsMaterial(base);

    fs.chmodSync(material.key, 0o400);
    assert.doesNotThrow(() =>
      loadTemporalConnectionConfig(productionTlsEnv(material)),
    );

    fs.chmodSync(material.key, 0o600);
    assert.doesNotThrow(() =>
      loadTemporalConnectionConfig(productionTlsEnv(material)),
    );

    for (const mode of [0o700, 0o500, 0o640, 0o644, 0o660, 0o666, 0o777]) {
      fs.chmodSync(material.key, mode);
      assertBoundary(
        () => loadTemporalConnectionConfig(productionTlsEnv(material)),
        "unsafe permissions",
      );
    }
    fs.chmodSync(material.key, 0o600);
  });

  it("rejects symlink leaf, symlinked parent, empty, non-regular, group/world-writable CA/cert", () => {
    const base = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta013-tls-hard-"));
    const material = writeTlsMaterial(base);

    const link = path.join(base, "ca-link.pem");
    fs.symlinkSync(material.ca, link);
    assertBoundary(
      () =>
        loadTemporalConnectionConfig(
          productionTlsEnv({ ...material, ca: link }),
        ),
      "symbolic link",
    );

    const parentLink = path.join(base, "via-link");
    fs.symlinkSync(base, parentLink);
    const keyViaParent = path.join(parentLink, "client.key");
    assertBoundary(
      () =>
        loadTemporalConnectionConfig(
          productionTlsEnv({ ...material, key: keyViaParent }),
        ),
      "symbolic links",
    );

    fs.writeFileSync(material.ca, "");
    assertBoundary(
      () => loadTemporalConnectionConfig(productionTlsEnv(material)),
      "must not be empty",
    );
    fs.writeFileSync(material.ca, "ca-bytes\n", { mode: 0o644 });

    const dirAsCert = path.join(base, "dir-cert");
    fs.mkdirSync(dirAsCert, { mode: 0o755 });
    assertBoundary(
      () =>
        loadTemporalConnectionConfig(
          productionTlsEnv({ ...material, cert: dirAsCert }),
        ),
      "regular file",
    );

    fs.chmodSync(material.ca, 0o664);
    assertBoundary(
      () => loadTemporalConnectionConfig(productionTlsEnv(material)),
      "unsafe permissions",
    );
    fs.chmodSync(material.ca, 0o644);

    fs.chmodSync(material.cert, 0o666);
    assertBoundary(
      () => loadTemporalConnectionConfig(productionTlsEnv(material)),
      "unsafe permissions",
    );
    fs.chmodSync(material.cert, 0o644);
  });

  it("missing CA/cert/key fails; errors never include PEM bytes", () => {
    const base = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta013-tls-"));
    const { ca, cert, key } = writeTlsMaterial(base);
    const pemish =
      "-----BEGIN PRIVATE KEY-----\nkey-bytes\n-----END PRIVATE KEY-----";
    fs.writeFileSync(key, pemish, { mode: 0o600 });

    assertBoundary(
      () =>
        loadTemporalConnectionConfig({
          LEWO_RUNTIME_MODE: "production",
          TEMPORAL_ADDRESS: "temporal.internal:7233",
          TEMPORAL_NAMESPACE: "prod",
          TEMPORAL_TLS_CERT_PATH: cert,
          TEMPORAL_TLS_KEY_PATH: key,
        }),
      "TEMPORAL_TLS",
    );

    try {
      loadTemporalConnectionConfig({
        LEWO_RUNTIME_MODE: "production",
        TEMPORAL_ADDRESS: "temporal.internal:7233",
        TEMPORAL_NAMESPACE: "prod",
        TEMPORAL_TLS_CA_PATH: path.join(base, "missing-ca.pem"),
        TEMPORAL_TLS_CERT_PATH: cert,
        TEMPORAL_TLS_KEY_PATH: key,
      });
      assert.fail("expected boundary");
    } catch (err) {
      assert.ok(err instanceof OrchestrationBoundaryError);
      assert.equal(err.message.includes(pemish), false);
      assert.equal(err.message.includes("BEGIN PRIVATE"), false);
      assert.equal(err.message.includes(ca), false);
    }
  });

  it("valid production configuration builds expected SDK connection options", () => {
    const base = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta013-tls-ok-"));
    const { ca, cert, key } = writeTlsMaterial(base);
    const cfg = loadTemporalConnectionConfig({
      LEWO_RUNTIME_MODE: "production",
      TEMPORAL_ADDRESS: "temporal.internal:7233",
      TEMPORAL_NAMESPACE: "lewo-prod",
      TEMPORAL_TLS_CA_PATH: ca,
      TEMPORAL_TLS_CERT_PATH: cert,
      TEMPORAL_TLS_KEY_PATH: key,
      TEMPORAL_TLS_SERVER_NAME: "temporal.internal",
    });
    assert.equal(cfg.mode, "production");
    assert.ok(cfg.tls);
    assert.ok(cfg.tls.serverRootCACertificate);
    assert.ok(cfg.tls.clientCertPair?.crt);
    assert.ok(cfg.tls.clientCertPair?.key);
    assert.equal(cfg.tls.serverNameOverride, "temporal.internal");
    const native = buildNativeConnectionConnectOptions(cfg);
    assert.equal(native.address, "temporal.internal:7233");
    assert.equal(native.tls, cfg.tls);
    const client = buildClientConnectionConnectOptions(cfg);
    assert.equal(client.address, "temporal.internal:7233");
    assert.equal(client.tls, cfg.tls);
    // Pinned Temporal SDK TLSConfig shape: address + optional tls only.
    assert.deepEqual(Object.keys(native).sort(), ["address", "tls"]);
    assert.deepEqual(Object.keys(client).sort(), ["address", "tls"]);
  });
});

describe("TA013.1 capability roots", () => {
  it("development derives capability roots under LEWO_STORAGE_ROOT", () => {
    const { repoRoot } = makeGitRepo();
    const base = makeTempStorageRoot("lewo-ta013-dev-");
    const cfg = loadWorkspaceRuntimeConfig({
      LEWO_RUNTIME_MODE: "development",
      LEWO_STORAGE_ROOT: base,
      LEWO_REPOSITORY_KEY: "demo-repo",
      LEWO_REPOSITORY_ROOT: repoRoot,
    });
    assert.ok(cfg.capabilities.workspacesRoot.includes(`${path.sep}cap${path.sep}`));
    assert.ok(cfg.capabilities.artifacts.writeRoot);
  });

  it("production rejects LEWO_STORAGE_ROOT as sole authority", () => {
    const { repoRoot } = makeGitRepo();
    const base = makeTempStorageRoot("lewo-ta013-prod-legacy-");
    assertBoundary(
      () =>
        loadWorkspaceRuntimeConfig({
          LEWO_RUNTIME_MODE: "production",
          LEWO_STORAGE_ROOT: base,
          LEWO_REPOSITORY_KEY: "demo-repo",
          LEWO_REPOSITORY_ROOT: repoRoot,
        }),
      "LEWO_STORAGE_ROOT",
    );
  });

  it("production capability root must exist, be absolute, reject symlink and alias/ancestor", () => {
    const missing = path.join(os.tmpdir(), `lewo-missing-${process.pid}`);
    assertBoundary(
      () => validateProductionCapabilityRoot(missing, "LEWO_CAP_WORKSPACES"),
      "must exist",
    );

    const root = makeTempStorageRoot("lewo-ta013-prod-cap-");
    const child = path.join(root, "child");
    fs.mkdirSync(child, { mode: 0o750 });
    assertBoundary(() =>
      assertIndependentCapabilityRoots([
        { id: "workspaces", root },
        { id: "workspace-registry", root: child },
      ]),
    );
    assertBoundary(() =>
      assertIndependentCapabilityRoots([
        { id: "workspaces", root },
        { id: "workspace-registry", root },
      ]),
    );

    const link = path.join(os.tmpdir(), `lewo-cap-link-${process.pid}`);
    try {
      fs.symlinkSync(root, link);
      assertBoundary(
        () => validateProductionCapabilityRoot(link, "LEWO_CAP_WORKSPACES"),
        "symbolic link",
      );
    } finally {
      try {
        fs.unlinkSync(link);
      } catch {
        // ignore
      }
    }
  });

  it("report-validator has diagnostic write root; no reviewer-attempts; no artifact write", () => {
    const layout = makeDevCapabilityLayout();
    const caps = reportValidatorCapabilitiesFromLayout(layout);
    assert.equal(caps.artifacts.writeRoot, undefined);
    assert.ok(caps.artifacts.readRoots.length >= 4);
    assert.ok(caps.reviewerProtocolDiagnosticsRoot.length > 0);
    assert.equal(
      "reviewerAttemptsRoot" in caps,
      false,
      "report-validator must not receive reviewer-attempts",
    );
    assert.equal(
      caps.reviewerProtocolDiagnosticsRoot,
      layout.roots["reviewer-protocol-diagnostics"],
    );
    const store = new FilesystemArtifactStore(caps.artifacts);
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    assertBoundary(() =>
      store.publish({
        executionScopeKey: scope,
        logicalIdentity: "should-fail",
        bytes: new Uint8Array([1]),
      }),
    );
  });

  it("artifact multi-root: publish to producer root; foreign role cannot publish; ambiguous read fails", () => {
    const layout = makeDevCapabilityLayout();
    const { repoRoot } = makeGitRepo();
    const wsCaps = workspaceCapabilitiesFromLayout(layout, {
      repositoryKey: "demo-repo",
      repositoryRoot: repoRoot,
    });
    const exCaps = executorCapabilitiesFromLayout(layout, {
      repositoryKey: "demo-repo",
      repositoryRoot: repoRoot,
    });
    const wsStore = new FilesystemArtifactStore(wsCaps.artifacts);
    const exStore = new FilesystemArtifactStore(exCaps.artifacts);
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const binding = wsStore.publish({
      executionScopeKey: scope,
      logicalIdentity: "measure",
      bytes: new TextEncoder().encode("ws-bytes"),
    });
    // Executor cannot read workspace artifacts (not in matrix).
    assertBoundary(() =>
      exStore.read({ executionScopeKey: scope, ref: binding.ref }),
    );

    // Ambiguous: same relative artifact present in two authorized roots.
    const dual = new FilesystemArtifactStore({
      writeRoot: layout.roots["artifacts.validation"],
      readRoots: [
        layout.roots["artifacts.workspace"],
        layout.roots["artifacts.validation"],
      ],
    });
    const valOnly = new FilesystemArtifactStore(layout.roots["artifacts.validation"]);
    valOnly.publish({
      executionScopeKey: scope,
      logicalIdentity: "measure",
      bytes: new TextEncoder().encode("other-bytes"),
    });
    assertBoundary(
      () => dual.read({ executionScopeKey: scope, ref: binding.ref }),
      "ambiguously",
    );
  });

  it("role capability config isolation: commit has no mutable workspaces; orchestration matrix documented", () => {
    assert.equal("writeProducer" in ARTIFACT_ROLE_MATRIX.commit, false);
    assert.equal("writeProducer" in ARTIFACT_ROLE_MATRIX["report-validator"], false);
    assert.ok(ARTIFACT_ROLE_MATRIX.workspace.writeProducer === "workspace");
    assert.ok(ARTIFACT_ROLE_MATRIX.executor.readProducers.includes("reviewer"));

    const layout = makeDevCapabilityLayout();
    const { repoRoot } = makeGitRepo();
    const commitCaps = commitCapabilitiesFromLayout(layout, {
      repositoryKey: "demo-repo",
      repositoryRoot: repoRoot,
    });
    assert.equal(commitCaps.artifacts.writeRoot, undefined);
    assert.ok(commitCaps.idempotencyRoot);
    assert.ok(commitCaps.workspaceCleanupRoot);
    assert.equal("workspacesRoot" in commitCaps, false);
  });

  it("development env loads commit/executor/report-validator role configs", () => {
    const { repoRoot } = makeGitRepo();
    const base = makeTempStorageRoot("lewo-ta013-roles-");
    const env = {
      LEWO_RUNTIME_MODE: "development",
      LEWO_STORAGE_ROOT: base,
      LEWO_REPOSITORY_KEY: "demo-repo",
      LEWO_REPOSITORY_ROOT: repoRoot,
      LEWO_EXECUTOR_BACKEND: "codex",
      LEWO_COMMIT_TARGET_REF: "refs/heads/main",
      LEWO_COMMIT_AUTHOR_NAME: "TA013",
      LEWO_COMMIT_AUTHOR_EMAIL: "ta013@example.test",
    };
    const executor = loadExecutorRuntimeConfig(env);
    assert.ok(executor.capabilities.executorAttemptsRoot);
    assert.ok(executor.capabilities.artifacts.writeRoot);
    assert.ok(
      executor.capabilities.artifacts.writeRoot!.includes(
        `${path.sep}executor`,
      ),
    );

    const report = loadReportValidatorRuntimeConfig(env);
    assert.equal(report.capabilities.artifacts.writeRoot, undefined);
    assert.ok(report.capabilities.reviewerProtocolDiagnosticsRoot);
    assert.equal(
      "reviewerAttemptsRoot" in report.capabilities,
      false,
    );

    const commit = loadCommitRuntimeConfig(env);
    assert.equal(commit.capabilities.artifacts.writeRoot, undefined);
    assert.equal(commit.targetRef, "refs/heads/main");
  });

  it("shared connection factory is the security boundary (option builders)", () => {
    const cfg = loadTemporalConnectionConfig({ LEWO_RUNTIME_MODE: "development" });
    const native = buildNativeConnectionConnectOptions(cfg);
    const client = buildClientConnectionConnectOptions(cfg);
    assert.equal(Object.keys(native).sort().join(","), "address");
    assert.equal(Object.keys(client).sort().join(","), "address");
  });
});

describe("TA013.1 production resolveRequiredCapabilityRoots", () => {
  it("requires explicit LEWO_CAP_* and validates independence", () => {
    const a = makeTempStorageRoot("lewo-cap-a-");
    const b = makeTempStorageRoot("lewo-cap-b-");
    const roots = resolveRequiredCapabilityRoots(
      ["workspaces", "workspace-registry"] as const,
      {
        LEWO_RUNTIME_MODE: "production",
        LEWO_CAP_WORKSPACES: a,
        LEWO_CAP_WORKSPACE_REGISTRY: b,
      },
      "production",
    );
    assert.equal(roots.workspaces, fs.realpathSync(a));
    assert.equal(roots["workspace-registry"], fs.realpathSync(b));
  });
});

describe("TA013.1 ArtifactStore multi-root missing-vs-corrupt", () => {
  /**
   * TA007 missing-vs-corrupt semantics are preserved across multi-root lookup:
   * true absence may continue to another authorized root; unsafe / dangling /
   * non-regular / corrupt state in any root fails closed immediately and must
   * never fall through to another root.
   */
  function publishToRoot(
    root: string,
    scope: ReturnType<typeof scopeFor>,
    logicalIdentity: string,
    bytes: string,
  ) {
    const store = new FilesystemArtifactStore(root);
    return store.publish({
      executionScopeKey: scope,
      logicalIdentity,
      bytes: new TextEncoder().encode(bytes),
    });
  }

  it("root A missing + root B valid → succeeds", () => {
    const rootA = makeTempStorageRoot("lewo-art-a-");
    const rootB = makeTempStorageRoot("lewo-art-b-");
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const binding = publishToRoot(rootB, scope, "only-b", "payload-b");
    const store = new FilesystemArtifactStore({
      readRoots: [rootA, rootB],
    });
    const bytes = store.read({ executionScopeKey: scope, ref: binding.ref });
    assert.equal(new TextDecoder().decode(bytes), "payload-b");
  });

  it("unsafe escaping symlink in A + valid same ref in B → fails closed", () => {
    const rootA = makeTempStorageRoot("lewo-art-esc-a-");
    const rootB = makeTempStorageRoot("lewo-art-esc-b-");
    const outside = makeTempStorageRoot("lewo-art-outside-");
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const binding = publishToRoot(rootB, scope, "escape", "safe-b");
    const segments = artifactLeafSegments(scope, binding.ref);
    const escapeTarget = path.join(outside, "secret.bin");
    fs.writeFileSync(escapeTarget, "pwned", { mode: 0o600 });
    ensureDirContained(rootA, segments.slice(0, -1));
    fs.symlinkSync(escapeTarget, path.join(rootA, ...segments));

    const store = new FilesystemArtifactStore({
      readRoots: [rootA, rootB],
    });
    assertBoundary(() =>
      store.read({ executionScopeKey: scope, ref: binding.ref }),
    );
  });

  it("dangling symlink in A + valid same ref in B → fails closed", () => {
    const rootA = makeTempStorageRoot("lewo-art-dang-a-");
    const rootB = makeTempStorageRoot("lewo-art-dang-b-");
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const binding = publishToRoot(rootB, scope, "dangle", "safe-b");
    const segments = artifactLeafSegments(scope, binding.ref);
    ensureDirContained(rootA, segments.slice(0, -1));
    fs.symlinkSync(
      path.join(rootA, "missing-target.bin"),
      path.join(rootA, ...segments),
    );

    const store = new FilesystemArtifactStore({
      readRoots: [rootA, rootB],
    });
    assertBoundary(() =>
      store.read({ executionScopeKey: scope, ref: binding.ref }),
    );
  });

  it("directory/non-regular object at leaf in A + valid same ref in B → fails closed", () => {
    const rootA = makeTempStorageRoot("lewo-art-dir-a-");
    const rootB = makeTempStorageRoot("lewo-art-dir-b-");
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const binding = publishToRoot(rootB, scope, "dirleaf", "safe-b");
    const segments = artifactLeafSegments(scope, binding.ref);
    ensureDirContained(rootA, segments);

    const store = new FilesystemArtifactStore({
      readRoots: [rootA, rootB],
    });
    assertBoundary(() =>
      store.read({ executionScopeKey: scope, ref: binding.ref }),
    );
  });

  it("unreadable path in A must not silently fall through to B", () => {
    const rootA = makeTempStorageRoot("lewo-art-unr-a-");
    const rootB = makeTempStorageRoot("lewo-art-unr-b-");
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const binding = publishToRoot(rootB, scope, "unreadable", "safe-b");
    publishToRoot(rootA, scope, "unreadable", "blocked-a");
    const segments = artifactLeafSegments(scope, binding.ref);
    const leafAbs = path.join(rootA, ...segments);
    fs.chmodSync(leafAbs, 0o000);

    const store = new FilesystemArtifactStore({
      readRoots: [rootA, rootB],
    });
    try {
      assertBoundary(() =>
        store.read({ executionScopeKey: scope, ref: binding.ref }),
      );
    } finally {
      try {
        fs.chmodSync(leafAbs, 0o440);
      } catch {
        // ignore
      }
    }
  });

  it("two valid physical hits → ambiguous failure", () => {
    const rootA = makeTempStorageRoot("lewo-art-amb-a-");
    const rootB = makeTempStorageRoot("lewo-art-amb-b-");
    const scope = scopeFor({
      workflowId: "lewo:v1:demo-repo:demo-task",
      requestCorrelationId: newCorrelationId(),
    });
    const binding = publishToRoot(rootA, scope, "amb", "a-bytes");
    publishToRoot(rootB, scope, "amb", "b-bytes");
    const store = new FilesystemArtifactStore({
      readRoots: [rootA, rootB],
    });
    assertBoundary(
      () => store.read({ executionScopeKey: scope, ref: binding.ref }),
      "ambiguously",
    );
  });

  it("canonical duplicate roots remain de-duplicated", () => {
    const root = makeTempStorageRoot("lewo-art-dedupe-");
    const alias = path.join(os.tmpdir(), `lewo-art-alias-${process.pid}`);
    try {
      fs.symlinkSync(root, alias);
      const scope = scopeFor({
        workflowId: "lewo:v1:demo-repo:demo-task",
        requestCorrelationId: newCorrelationId(),
      });
      const binding = publishToRoot(root, scope, "dedupe", "once");
      const store = new FilesystemArtifactStore({
        readRoots: [root, alias],
      });
      assert.equal(store.authorizedReadRoots.length, 1);
      const bytes = store.read({ executionScopeKey: scope, ref: binding.ref });
      assert.equal(new TextDecoder().decode(bytes), "once");
    } finally {
      try {
        fs.unlinkSync(alias);
      } catch {
        // ignore
      }
    }
  });
});

describe("TA013.1 private Git object DB measurement", () => {
  it("measurement does not mutate the common object DB", () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const worktree = path.join(
      os.tmpdir(),
      `lewo-wt-measure-${process.pid}-${Date.now()}`,
    );
    createDetachedWorktree({
      repositoryRoot: repoRoot,
      worktreePath: worktree,
      baseRevision: headCommit,
    });
    writeWorktreeFile(worktree, "new-file.txt", "measurement-payload\n");

    const objectsDir = path.join(repoRoot, ".git", "objects");
    const before = listGitObjectFiles(objectsDir);
    const tree1 = measureTrustedTreeRevision(worktree);
    assert.deepEqual(listGitObjectFiles(objectsDir), before);
    const tree2 = measureTrustedTreeRevision(worktree);
    assert.equal(tree2, tree1);
    assert.deepEqual(listGitObjectFiles(objectsDir), before);
    removeWorktree({ repositoryRoot: repoRoot, worktreePath: worktree });
  });

  it("snapshot works without persisted measured tree in common object DB", () => {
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
    writeWorktreeFile(worktree, "snap-private.txt", "private-odb\n");

    const objectsDir = path.join(repoRoot, ".git", "objects");
    const before = listGitObjectFiles(objectsDir);
    const measured = service.measureWorkspaceRevision({
      workspaceRef,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
      logicalImplementationAttempt: 0,
    });
    assert.deepEqual(listGitObjectFiles(objectsDir), before);
    // Measured tree must not be required in the common object DB.
    const cat = spawnSync("git", ["cat-file", "-t", measured.treeRevision], {
      cwd: repoRoot,
      encoding: "utf8",
    });
    assert.notEqual(cat.status, 0);

    const snap = service.prepareReviewSnapshot({
      workspaceRef,
      treeRevision: measured.treeRevision,
      implementationReport: fakeImplementationReportBinding("priv"),
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
      logicalReviewAttempt: 0,
    });
    const archiveBytes = service.snapshotObjectStore.verify(
      snap.authorization.objectRef,
    );
    assert.equal(
      observeTreeRevisionFromGitArchiveTar(archiveBytes),
      measured.treeRevision,
    );
    assert.equal(
      snap.authorization.objectRef.treeRevision,
      measured.treeRevision,
    );
  });

  it("mutation between measure and snapshot fails closed", () => {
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
    writeWorktreeFile(worktree, "r1.txt", "revision-one\n");
    const measured = service.measureWorkspaceRevision({
      workspaceRef,
      executionScopeKey: scope,
      taskKey: TA007_TASK_KEY,
      requestCorrelationId: correlation,
      logicalImplementationAttempt: 0,
    });
    writeWorktreeFile(worktree, "r1.txt", "revision-two-mutated\n");

    assertBoundary(
      () =>
        service.prepareReviewSnapshot({
          workspaceRef,
          treeRevision: measured.treeRevision,
          implementationReport: fakeImplementationReportBinding("mut"),
          executionScopeKey: scope,
          taskKey: TA007_TASK_KEY,
          requestCorrelationId: correlation,
          logicalReviewAttempt: 0,
        }),
      "TreeRevision changed",
    );

    assertBoundary(() =>
      measureAndArchiveWorktreeTree({
        worktreePath: worktree,
        expectedTreeRevision: measured.treeRevision,
      }),
    );
  });

  it("trusted measurement succeeds when common object DB is non-writable", () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const worktree = path.join(
      os.tmpdir(),
      `lewo-wt-ro-${process.pid}-${Date.now()}`,
    );
    createDetachedWorktree({
      repositoryRoot: repoRoot,
      worktreePath: worktree,
      baseRevision: headCommit,
    });
    writeWorktreeFile(worktree, "ro-measure.txt", "read-only-objects\n");
    const objectsDir = path.join(repoRoot, ".git", "objects");
    const before = listGitObjectFiles(objectsDir);
    const previousMode = fs.statSync(objectsDir).mode;
    fs.chmodSync(objectsDir, 0o555);
    try {
      const tree = measureTrustedTreeRevision(worktree);
      assert.match(tree, /^[0-9a-f]{40}$/);
      assert.deepEqual(listGitObjectFiles(objectsDir), before);
    } finally {
      fs.chmodSync(objectsDir, previousMode & 0o777);
      removeWorktree({ repositoryRoot: repoRoot, worktreePath: worktree });
    }
  });
});

describe("TA013.1 git worktree metadata mutation inventory", () => {
  it("worktree add --detach / remove --force mutate worktrees metadata, not refs/objects", () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const before = inventoryGitMeta(repoRoot);
    const worktreePath = path.join(
      os.tmpdir(),
      `lewo-wt-meta-${process.pid}-${Date.now()}`,
    );

    createDetachedWorktree({
      repositoryRoot: repoRoot,
      worktreePath,
      baseRevision: headCommit,
    });
    const afterAdd = inventoryGitMeta(repoRoot);

    assert.deepEqual(afterAdd.objects, before.objects);
    assert.deepEqual(afterAdd.refs, before.refs);
    assert.equal(afterAdd.packedRefs, before.packedRefs);
    // worktree registration may update .git/config extensions / worktree list;
    // document exact deltas rather than granting generic .git write.
    const configChanged = afterAdd.config !== before.config;
    const worktreesChanged =
      JSON.stringify(afterAdd.worktrees) !== JSON.stringify(before.worktrees);
    assert.ok(
      worktreesChanged || configChanged,
      "expected worktree metadata mutation under .git/worktrees and/or .git/config",
    );
    assert.deepEqual(
      afterAdd.refs.filter((r) => r.includes(`${path.sep}heads${path.sep}`)),
      before.refs.filter((r) => r.includes(`${path.sep}heads${path.sep}`)),
    );

    removeWorktree({ repositoryRoot: repoRoot, worktreePath });
    const afterRemove = inventoryGitMeta(repoRoot);
    assert.deepEqual(afterRemove.objects, before.objects);
    assert.deepEqual(
      afterRemove.refs.filter((r) => r.includes(`${path.sep}heads${path.sep}`)),
      before.refs.filter((r) => r.includes(`${path.sep}heads${path.sep}`)),
    );
    assert.equal(afterRemove.packedRefs, before.packedRefs);

    // Findings for TA013.2 systemd write-path construction:
    // - may mutate `.git/worktrees/**`
    // - may touch `.git/config` for worktree registration extensions
    // - must not mutate `.git/objects/**`, `refs/heads/*`, or packed-refs
    assert.equal(worktreesChanged || configChanged, true);
  });
});

describe("TA013.1 shared Temporal connection bypass regression", () => {
  it("workers/client must not call NativeConnection/Connection.connect with inline option objects", () => {
    // Compiled tests live under dist-test/test/; package src is ../../src.
    const srcRoot = path.resolve(__dirname, "../../src");
    const scanRoots = [
      path.join(srcRoot, "workers"),
      path.join(srcRoot, "client"),
    ];
    const inlineConnect =
      /\b(?:NativeConnection|Connection)\.connect\s*\(\s*\{/;
    const violations: string[] = [];
    for (const root of scanRoots) {
      for (const file of walkSourceFiles(root)) {
        const text = fs.readFileSync(file, "utf8");
        if (inlineConnect.test(text)) {
          violations.push(path.relative(srcRoot, file));
        }
      }
    }
    assert.deepEqual(
      violations,
      [],
      `raw Temporal connect option objects bypass shared factory: ${violations.join(", ")}`,
    );

    const approved = [
      path.join(srcRoot, "workers", "run-activity-role.ts"),
      path.join(srcRoot, "workers", "run-orchestration.ts"),
      path.join(srcRoot, "client", "connection.ts"),
    ];
    for (const file of approved) {
      const text = fs.readFileSync(file, "utf8");
      assert.match(
        text,
        /build(?:Native|Client)ConnectionConnectOptions/,
        `${path.basename(file)} must use shared connection builders`,
      );
      assert.match(
        text,
        /loadTemporalConnectionConfig/,
        `${path.basename(file)} must load shared Temporal connection config`,
      );
    }
  });
});
