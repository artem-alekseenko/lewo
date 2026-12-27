/**
 * TA020 local runtime supervisor unit coverage (process fakes; no terminal tabs).
 */

import assert from "node:assert/strict";
import { EventEmitter } from "node:events";
import { PassThrough } from "node:stream";
import { describe, it } from "node:test";
import {
  formatWorkerReadyLine,
  parseWorkerReadyLine,
  resolveDevelopmentRuntimeRoles,
  assertCampaignRuntimeManifestConsistent,
} from "../src/runtime/development-runtime-roles.js";
import {
  TASK_QUEUES,
  taskQueueForActivityRole,
  type ActivityWorkerRole,
} from "../src/runtime/task-queues.js";
import {
  startDevelopmentRuntime,
  stopDevelopmentRuntime,
  type SpawnChildRequest,
  type SpawnedChild,
} from "../src/client/development-runtime.js";
import {
  parseDevelopmentPreflightAdoptCliArgv,
  DEVELOPMENT_PREFLIGHT_ADOPT_CLI_ALLOWED_FLAGS,
} from "../src/client/development-run-cli.js";
import { applyDevelopmentLocalDefaults } from "../src/runtime/development-local-defaults.js";
import { createProcessIdentityFence } from "../src/runtime/local-process-identity.js";
import type { DevelopmentRuntimeIdentity } from "../src/runtime/development-runtime-identity.js";
import { brandDevelopmentRuntimeIdentityDigest } from "../src/contracts/development-runtime-identity.js";

const FAKE_RUNTIME_IDENTITY: DevelopmentRuntimeIdentity = {
  schemaVersion: "development-runtime-identity/1",
  runtimeIdentity: brandDevelopmentRuntimeIdentityDigest(
    "development-runtime-identity/1:sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
  ),
  bindings: {
    repositoryKey: "lewo",
    repositoryRoot: "/tmp/fake-repo",
    packageRoot: "/tmp/fake-package",
    nodeVersion: "26.5.0",
  },
};

/** Identity fence for fake child PIDs (real /proc would be absent). */
function fakeProcessIdentityFence() {
  const ticks = new Map<number, string>();
  ticks.set(process.pid, "supervisor-self");
  return createProcessIdentityFence({
    platformSupportsIdentity: () => true,
    readStartTimeTicks: (pid) => {
      if (!ticks.has(pid)) {
        ticks.set(pid, `fake-${pid}`);
      }
      return ticks.get(pid)!;
    },
  });
}

function fakeComputeRuntimeIdentity(): DevelopmentRuntimeIdentity {
  return FAKE_RUNTIME_IDENTITY;
}

class FakeChild extends EventEmitter {
  readonly role: SpawnedChild["role"];
  readonly pid: number;
  readonly stdout = new PassThrough();
  readonly stderr = new PassThrough();
  exitCode: number | null = null;
  signalCode: NodeJS.Signals | null = null;
  private killed: NodeJS.Signals | null = null;

  constructor(role: SpawnedChild["role"], pid: number) {
    super();
    this.role = role;
    this.pid = pid;
  }

  kill(signal: NodeJS.Signals = "SIGTERM"): boolean {
    this.killed = signal;
    if (this.exitCode === null && this.signalCode === null) {
      this.signalCode = signal;
      this.emit("exit", null, signal);
    }
    return true;
  }

  emitReady(taskQueue: string): void {
    this.stderr.write(`${formatWorkerReadyLine({ role: this.role, taskQueue })}\n`);
  }

  exitWith(code: number): void {
    this.exitCode = code;
    this.emit("exit", code, null);
  }

  wasKilled(): NodeJS.Signals | null {
    return this.killed;
  }
}

function taskQueueForRuntimeRole(role: SpawnedChild["role"]): string {
  if (role === "orchestration") {
    return TASK_QUEUES.orchestration;
  }
  return taskQueueForActivityRole(role as ActivityWorkerRole);
}

function createFakeSpawn(options?: {
  readonly failRoleBeforeReady?: string;
  readonly failReviewerAsCapability?: boolean;
  readonly dieAfterReadyRole?: string;
  readonly dieAfterReadyDelayMs?: number;
}) {
  const children: FakeChild[] = [];
  let nextPid = 4000;
  const spawnChild = (request: SpawnChildRequest): SpawnedChild => {
    const child = new FakeChild(request.role, nextPid++);
    children.push(child);
    queueMicrotask(() => {
      if (
        options?.failRoleBeforeReady !== undefined &&
        request.role === options.failRoleBeforeReady
      ) {
        child.exitWith(1);
        return;
      }
      if (
        options?.failReviewerAsCapability === true &&
        request.role === "reviewer"
      ) {
        child.stderr.write("reviewer capability probe failed\n");
        child.exitWith(1);
        return;
      }
      child.emitReady(taskQueueForRuntimeRole(request.role));
      if (
        options?.dieAfterReadyRole !== undefined &&
        request.role === options.dieAfterReadyRole
      ) {
        setTimeout(() => {
          child.exitWith(1);
        }, options.dieAfterReadyDelayMs ?? 150);
      }
    });
    return child;
  };
  return { children, spawnChild };
}

describe("TA020 development runtime supervisor", () => {
  it("A — role manifest contains every required core campaign role exactly once", () => {
    assert.doesNotThrow(() => assertCampaignRuntimeManifestConsistent());
    const roles = resolveDevelopmentRuntimeRoles({ withPublisher: false });
    const names = roles.map((r) => r.role);
    assert.deepEqual(names, [
      "orchestration",
      "workspace",
      "executor",
      "validation",
      "report-validator",
      "reviewer",
      "commit",
    ]);
    assert.equal(new Set(names).size, names.length);
  });

  it("B — publisher is optional and absent by default", () => {
    const roles = resolveDevelopmentRuntimeRoles({ withPublisher: false });
    assert.ok(!roles.some((r) => r.role === "publisher"));
  });

  it("C — --with-publisher includes publisher only after config validation hook", async () => {
    const { children, spawnChild } = createFakeSpawn();
    let validatedWithPublisher: boolean | undefined;
    const logs: string[] = [];
    await startDevelopmentRuntime({
      withPublisher: true,
      smoke: true,
      env: {
        LEWO_RUNTIME_MODE: "development",
      },
      deps: {
        packageRoot: "/tmp/fake-package",
        spawnChild,
        runNpmBuild: () => undefined,
        temporalUp: () => undefined,
        temporalVerify: () => undefined,
        temporalIsRunning: () => true,
        ensureNamespace: () => undefined,
        writeState: () => undefined,
        clearState: () => undefined,
        validateConfigs: (_env, withPublisher) => {
          validatedWithPublisher = withPublisher;
        },
        computeRuntimeIdentity: fakeComputeRuntimeIdentity,
        readStateResult: () => ({ kind: "absent" as const }),
        log: (line) => logs.push(line),
        setTerminalTitle: () => undefined,
        installSignalHandlers: false,
        workerReadyTimeoutMs: 2_000,
        processIdentityFence: fakeProcessIdentityFence(),
      },
    });
    assert.equal(validatedWithPublisher, true);
    assert.ok(children.some((c) => c.role === "publisher"));
    assert.ok(logs.some((l) => l.includes("READY")));
  });

  it("D — child exits before READY fails startup and stops siblings", async () => {
    const { children, spawnChild } = createFakeSpawn({
      failRoleBeforeReady: "validation",
    });
    const previousExitCode = process.exitCode;
    await assert.rejects(
      () =>
        startDevelopmentRuntime({
          smoke: true,
          env: { LEWO_RUNTIME_MODE: "development" },
          deps: {
            packageRoot: "/tmp/fake-package",
            spawnChild,
            runNpmBuild: () => undefined,
            temporalUp: () => undefined,
            temporalVerify: () => undefined,
            temporalIsRunning: () => true,
            ensureNamespace: () => undefined,
            writeState: () => undefined,
            clearState: () => undefined,
            validateConfigs: () => undefined,
        computeRuntimeIdentity: fakeComputeRuntimeIdentity,
        readStateResult: () => ({ kind: "absent" as const }),
            log: () => undefined,
            setTerminalTitle: () => undefined,
            installSignalHandlers: false,
            workerReadyTimeoutMs: 2_000,
            gracefulShutdownMs: 200,
            processIdentityFence: fakeProcessIdentityFence(),
          },
        }),
      /exited before READY|validation/,
    );
    assert.ok(children.length >= 2);
    assert.ok(
      children
        .filter((c) => c.role !== "validation")
        .every((c) => c.wasKilled() !== null),
    );
    process.exitCode = previousExitCode;
  });

  it("E — reviewer capability startup failure fails whole runtime", async () => {
    const { spawnChild } = createFakeSpawn({
      failReviewerAsCapability: true,
    });
    const previousExitCode = process.exitCode;
    await assert.rejects(
      () =>
        startDevelopmentRuntime({
          smoke: true,
          env: { LEWO_RUNTIME_MODE: "development" },
          deps: {
            packageRoot: "/tmp/fake-package",
            spawnChild,
            runNpmBuild: () => undefined,
            temporalUp: () => undefined,
            temporalVerify: () => undefined,
            temporalIsRunning: () => true,
            ensureNamespace: () => undefined,
            writeState: () => undefined,
            clearState: () => undefined,
            validateConfigs: () => undefined,
        computeRuntimeIdentity: fakeComputeRuntimeIdentity,
        readStateResult: () => ({ kind: "absent" as const }),
            log: () => undefined,
            setTerminalTitle: () => undefined,
            installSignalHandlers: false,
            workerReadyTimeoutMs: 2_000,
            gracefulShutdownMs: 200,
            processIdentityFence: fakeProcessIdentityFence(),
          },
        }),
      /reviewer|exited before READY/,
    );
    process.exitCode = previousExitCode;
  });

  it("F — all children READY reports READY", async () => {
    const { children, spawnChild } = createFakeSpawn();
    const logs: string[] = [];
    await startDevelopmentRuntime({
      smoke: true,
      env: { LEWO_RUNTIME_MODE: "development" },
      deps: {
        packageRoot: "/tmp/fake-package",
        spawnChild,
        runNpmBuild: () => undefined,
        temporalUp: () => undefined,
        temporalVerify: () => undefined,
        temporalIsRunning: () => true,
        ensureNamespace: () => undefined,
        writeState: () => undefined,
        clearState: () => undefined,
        validateConfigs: () => undefined,
        computeRuntimeIdentity: fakeComputeRuntimeIdentity,
        readStateResult: () => ({ kind: "absent" as const }),
        log: (line) => logs.push(line),
        setTerminalTitle: () => undefined,
        installSignalHandlers: false,
        workerReadyTimeoutMs: 2_000,
        processIdentityFence: fakeProcessIdentityFence(),
      },
    });
    assert.equal(children.length, 7);
    assert.ok(children.every((c) => c.wasKilled() !== null));
    assert.ok(logs.some((l) => /READY/.test(l)));
  });

  it("G — mandatory child death after READY fail-stops siblings", async () => {
    const { children, spawnChild } = createFakeSpawn({
      dieAfterReadyRole: "commit",
      dieAfterReadyDelayMs: 200,
    });
    const logs: string[] = [];
    const previousExitCode = process.exitCode;
    await startDevelopmentRuntime({
      smoke: false,
      env: { LEWO_RUNTIME_MODE: "development" },
      deps: {
        packageRoot: "/tmp/fake-package",
        spawnChild,
        runNpmBuild: () => undefined,
        temporalUp: () => undefined,
        temporalVerify: () => undefined,
        temporalIsRunning: () => true,
        ensureNamespace: () => undefined,
        writeState: () => undefined,
        clearState: () => undefined,
        validateConfigs: () => undefined,
        computeRuntimeIdentity: fakeComputeRuntimeIdentity,
        readStateResult: () => ({ kind: "absent" as const }),
        log: (line) => logs.push(line),
        setTerminalTitle: () => undefined,
        installSignalHandlers: false,
        workerReadyTimeoutMs: 2_000,
        gracefulShutdownMs: 200,
        processIdentityFence: fakeProcessIdentityFence(),
      },
    });
    assert.ok(
      logs.some((l) => /commit exited unexpectedly|shutting down/.test(l)),
    );
    assert.ok(
      children
        .filter((c) => c.role !== "commit")
        .every((c) => c.wasKilled() !== null),
    );
    process.exitCode = previousExitCode;
  });

  it("H — SIGINT path graceful child shutdown (smoke uses same stopAllChildren)", async () => {
    // Smoke mode exercises the same graceful stopAllChildren used by SIGINT.
    const { children, spawnChild } = createFakeSpawn();
    await startDevelopmentRuntime({
      smoke: true,
      env: { LEWO_RUNTIME_MODE: "development" },
      deps: {
        packageRoot: "/tmp/fake-package",
        spawnChild,
        runNpmBuild: () => undefined,
        temporalUp: () => undefined,
        temporalVerify: () => undefined,
        temporalIsRunning: () => true,
        ensureNamespace: () => undefined,
        writeState: () => undefined,
        clearState: () => undefined,
        validateConfigs: () => undefined,
        computeRuntimeIdentity: fakeComputeRuntimeIdentity,
        readStateResult: () => ({ kind: "absent" as const }),
        log: () => undefined,
        setTerminalTitle: () => undefined,
        installSignalHandlers: false,
        workerReadyTimeoutMs: 2_000,
        gracefulShutdownMs: 200,
        processIdentityFence: fakeProcessIdentityFence(),
      },
    });
    assert.ok(children.every((c) => c.wasKilled() === "SIGTERM" || c.wasKilled() === "SIGKILL"));
  });

  it("I — repeated down is safe", () => {
    assert.doesNotThrow(() =>
      stopDevelopmentRuntime({
        env: applyDevelopmentLocalDefaults({
          LEWO_STORAGE_ROOT: "/tmp/lewo-runtime-test-missing",
        }),
        packageRoot: "/tmp/fake-package",
        deps: {
          packageRoot: "/tmp/fake-package",
          temporalDown: () => undefined,
          log: () => undefined,
        },
      }),
    );
    assert.doesNotThrow(() =>
      stopDevelopmentRuntime({
        env: applyDevelopmentLocalDefaults({
          LEWO_STORAGE_ROOT: "/tmp/lewo-runtime-test-missing",
        }),
        packageRoot: "/tmp/fake-package",
        deps: {
          packageRoot: "/tmp/fake-package",
          temporalDown: () => undefined,
          log: () => undefined,
        },
      }),
    );
  });

  it("J — role argv never uses shell and uses node entrypoints", () => {
    for (const role of resolveDevelopmentRuntimeRoles({ withPublisher: true })) {
      assert.ok(role.argv[0]?.startsWith("dist/workers/"));
      assert.ok(!role.argv.some((a) => a.includes("&&") || a.includes("|")));
    }
  });

  it("K — child argv/env defaults do not embed secret tokens", () => {
    const env = applyDevelopmentLocalDefaults({
      LEWO_RUNTIME_MODE: "development",
    });
    for (const key of Object.keys(env)) {
      assert.ok(!/TOKEN|SECRET|PRIVATE_KEY|PASSWORD/i.test(key));
      const value = env[key] ?? "";
      assert.ok(!/ghp_|sk-|BEGIN OPENSSH|BEGIN PRIVATE KEY/.test(value));
    }
    for (const role of resolveDevelopmentRuntimeRoles({ withPublisher: false })) {
      assert.ok(!role.argv.join(" ").includes("TOKEN"));
    }
  });

  it("L — runtime start path does not invoke model (smoke fakes only)", async () => {
    let modelCalled = false;
    const { spawnChild } = createFakeSpawn();
    await startDevelopmentRuntime({
      smoke: true,
      env: { LEWO_RUNTIME_MODE: "development" },
      deps: {
        packageRoot: "/tmp/fake-package",
        spawnChild: (req) => {
          if (req.argv.some((a) => /codex|agent/.test(a))) {
            modelCalled = true;
          }
          return spawnChild(req);
        },
        runNpmBuild: () => undefined,
        temporalUp: () => undefined,
        temporalVerify: () => undefined,
        temporalIsRunning: () => true,
        ensureNamespace: () => undefined,
        writeState: () => undefined,
        clearState: () => undefined,
        validateConfigs: () => undefined,
        computeRuntimeIdentity: fakeComputeRuntimeIdentity,
        readStateResult: () => ({ kind: "absent" as const }),
        log: () => undefined,
        setTerminalTitle: () => undefined,
        installSignalHandlers: false,
        workerReadyTimeoutMs: 2_000,
        processIdentityFence: fakeProcessIdentityFence(),
      },
    });
    assert.equal(modelCalled, false);
  });

  it("parses structured worker ready lines", () => {
    const line = formatWorkerReadyLine({
      role: "workspace",
      taskQueue: "agent-workspace",
    });
    assert.deepEqual(parseWorkerReadyLine(line), {
      role: "workspace",
      taskQueue: "agent-workspace",
    });
    assert.equal(parseWorkerReadyLine("listening..."), null);
  });

  it("preflight CLI accepts a fresh plan or an adoption baseline and bans overrides", () => {
    assert.deepEqual(
      [...DEVELOPMENT_PREFLIGHT_ADOPT_CLI_ALLOWED_FLAGS],
      [
        "repository-key",
        "plan-source-revision",
        "source-plan-locator",
        "baseline-source-locator",
        "max-provider-invocations",
        "max-total-tokens",
        "budget-stop-threshold-percent",
        "max-tasks-per-run",
        "max-phases-per-run",
      ],
    );
    const parsed = parseDevelopmentPreflightAdoptCliArgv([
      "--repository-key",
      "lewo",
      "--plan-source-revision",
      "abc",
      "--source-plan-locator",
      "agent-orchestration/test/fixtures/plans/product-plan.md",
      "--baseline-source-locator",
      "agent-orchestration/test/fixtures/plans/product-plan-baseline.json",
    ]);
    assert.equal(parsed.repositoryKey, "lewo");
    assert.equal(parsed.baselineSourceLocator, "agent-orchestration/test/fixtures/plans/product-plan-baseline.json");
    const fresh = parseDevelopmentPreflightAdoptCliArgv([
      "--repository-key", "lewo",
      "--plan-source-revision", "abc",
      "--source-plan-locator", "specs/015-rust-image-build-cache/tasks.md",
      "--max-phases-per-run", "2",
    ]);
    assert.equal(fresh.baselineSourceLocator, undefined);
    assert.equal(fresh.maxPhasesPerRun, 2);
    assert.throws(
      () =>
        parseDevelopmentPreflightAdoptCliArgv([
          "--repository-key",
          "lewo",
          "--plan-source-revision",
          "abc",
          "--source-plan-locator",
          "p",
          "--baseline-source-locator",
          "b",
          "--task-key",
          "t097",
        ]),
      /forbidden flag --task-key/,
    );
    assert.throws(
      () =>
        parseDevelopmentPreflightAdoptCliArgv([
          "--repository-key",
          "lewo",
          "--plan-source-revision",
          "abc",
          "--source-plan-locator",
          "p",
          "--baseline-source-locator",
          "b",
          "--completed",
          "t001",
        ]),
      /forbidden flag --completed/,
    );
  });
});
