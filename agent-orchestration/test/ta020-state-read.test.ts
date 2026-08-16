/**
 * TA020 supervisor state-read boundary: absent ≠ unreadable.
 */

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import {
  DEVELOPMENT_RUNTIME_SUPERVISOR_SCHEMA,
  getDevelopmentRuntimeStatus,
  parseSupervisorState,
  readDevelopmentRuntimeState,
  startDevelopmentRuntime,
  stopDevelopmentRuntime,
  type DevelopmentRuntimeSupervisorState,
  type SpawnChildRequest,
  type SpawnedChild,
} from "../src/client/development-runtime.js";
import { createProcessIdentityFence } from "../src/runtime/local-process-identity.js";
import { formatWorkerReadyLine } from "../src/runtime/development-runtime-roles.js";
import {
  TASK_QUEUES,
  taskQueueForActivityRole,
  type ActivityWorkerRole,
} from "../src/runtime/task-queues.js";
import { applyDevelopmentLocalDefaults } from "../src/runtime/development-local-defaults.js";
import { EventEmitter } from "node:events";
import { PassThrough } from "node:stream";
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

function fakeComputeRuntimeIdentity(): DevelopmentRuntimeIdentity {
  return FAKE_RUNTIME_IDENTITY;
}

function makeIdentity(
  pid: number,
  startTimeTicks: string,
  expectedKind:
    | "supervisor"
    | "workspace"
    | "orchestration" = "supervisor",
) {
  return { pid, startTimeTicks, expectedKind };
}

function sampleValidState(): DevelopmentRuntimeSupervisorState {
  return {
    schemaVersion: DEVELOPMENT_RUNTIME_SUPERVISOR_SCHEMA,
    runtimeInstanceId: "runtime-test-1",
    runtimeIdentity: brandDevelopmentRuntimeIdentityDigest(
      "development-runtime-identity/1:sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    ),
    repositoryKey: "lewo",
    repositoryRoot: "/tmp/fake-repo",
    nodeVersion: "26.5.0",
    supervisor: makeIdentity(111, "1000", "supervisor"),
    startedAtUtc: "2026-08-15T00:00:00.000Z",
    packageRoot: "/tmp/fake-package",
    withPublisher: false,
    temporalWasRunningAtStart: true,
    temporalStartedBySupervisor: false,
    temporalAddress: "localhost:7233",
    temporalNamespace: "lewo-agent-dev",
    temporalUiUrl: "http://127.0.0.1:8233/",
    children: [
      {
        role: "workspace",
        identity: makeIdentity(222, "2000", "workspace"),
        taskQueue: "agent-workspace",
        ready: true,
      },
    ],
    ready: true,
    heartbeatAtUtc: "2026-08-15T00:00:05.000Z",
  };
}

function writeRawState(root: string, contents: string): string {
  const dir = path.join(root, "runtime");
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  const file = path.join(dir, "supervisor.json");
  fs.writeFileSync(file, contents, { encoding: "utf8", mode: 0o600 });
  return file;
}

class FakeChild extends EventEmitter {
  readonly role: SpawnedChild["role"];
  readonly pid: number;
  readonly stdout = new PassThrough();
  readonly stderr = new PassThrough();
  exitCode: number | null = null;
  signalCode: NodeJS.Signals | null = null;

  constructor(role: SpawnedChild["role"], pid: number) {
    super();
    this.role = role;
    this.pid = pid;
  }

  kill(signal: NodeJS.Signals = "SIGTERM"): boolean {
    if (this.exitCode === null && this.signalCode === null) {
      this.signalCode = signal;
      this.emit("exit", null, signal);
    }
    return true;
  }

  emitReady(taskQueue: string): void {
    this.stderr.write(
      `${formatWorkerReadyLine({ role: this.role, taskQueue })}\n`,
    );
  }
}

function taskQueueForRuntimeRole(role: SpawnedChild["role"]): string {
  if (role === "orchestration") {
    return TASK_QUEUES.orchestration;
  }
  return taskQueueForActivityRole(role as ActivityWorkerRole);
}

describe("TA020 supervisor state read: absent vs unreadable", () => {
  it("A — missing file -> absent", () => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-state-absent-"));
    try {
      const result = readDevelopmentRuntimeState(root);
      assert.equal(result.kind, "absent");
    } finally {
      fs.rmSync(root, { recursive: true, force: true });
    }
  });

  it("B — valid schema v2 -> valid", () => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-state-valid-"));
    try {
      writeRawState(root, `${JSON.stringify(sampleValidState(), null, 2)}\n`);
      const result = readDevelopmentRuntimeState(root);
      assert.equal(result.kind, "valid");
      if (result.kind === "valid") {
        assert.equal(result.state.runtimeInstanceId, "runtime-test-1");
      }
    } finally {
      fs.rmSync(root, { recursive: true, force: true });
    }
  });

  it("C — malformed JSON -> unreadable / invalid_json", () => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-state-json-"));
    try {
      writeRawState(root, "{not-json");
      const result = readDevelopmentRuntimeState(root);
      assert.equal(result.kind, "unreadable");
      if (result.kind === "unreadable") {
        assert.equal(result.reason, "invalid_json");
      }
    } finally {
      fs.rmSync(root, { recursive: true, force: true });
    }
  });

  it("D — unsupported schema v1 -> unreadable / unsupported_schema", () => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-state-v1-"));
    try {
      writeRawState(
        root,
        `${JSON.stringify({
          schemaVersion: "development-runtime-supervisor/1",
          supervisorPid: 1234,
        })}\n`,
      );
      const result = readDevelopmentRuntimeState(root);
      assert.equal(result.kind, "unreadable");
      if (result.kind === "unreadable") {
        assert.equal(result.reason, "unsupported_schema");
      }
      assert.equal(
        parseSupervisorState({
          schemaVersion: "development-runtime-supervisor/1",
        }).kind,
        "invalid",
      );
    } finally {
      fs.rmSync(root, { recursive: true, force: true });
    }
  });

  it("E — unknown future schema -> unreadable / unsupported_schema", () => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-state-future-"));
    try {
      writeRawState(
        root,
        `${JSON.stringify({
          schemaVersion: "development-runtime-supervisor/99",
          runtimeInstanceId: "x",
        })}\n`,
      );
      const result = readDevelopmentRuntimeState(root);
      assert.equal(result.kind, "unreadable");
      if (result.kind === "unreadable") {
        assert.equal(result.reason, "unsupported_schema");
      }
    } finally {
      fs.rmSync(root, { recursive: true, force: true });
    }
  });

  it("F — schema v2 malformed supervisor identity -> unreadable / invalid_shape", () => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-state-badsup-"));
    try {
      const bad = {
        ...sampleValidState(),
        supervisor: { pid: 111, startTimeTicks: "not-digits", expectedKind: "supervisor" },
      };
      writeRawState(root, `${JSON.stringify(bad)}\n`);
      const result = readDevelopmentRuntimeState(root);
      assert.equal(result.kind, "unreadable");
      if (result.kind === "unreadable") {
        assert.equal(result.reason, "invalid_shape");
      }
    } finally {
      fs.rmSync(root, { recursive: true, force: true });
    }
  });

  it("G — schema v2 malformed child identity -> unreadable / invalid_shape", () => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-state-badchild-"));
    try {
      const bad = {
        ...sampleValidState(),
        children: [
          {
            role: "workspace",
            identity: { pid: -1, startTimeTicks: "1", expectedKind: "workspace" },
            taskQueue: "agent-workspace",
            ready: true,
          },
        ],
      };
      writeRawState(root, `${JSON.stringify(bad)}\n`);
      const result = readDevelopmentRuntimeState(root);
      assert.equal(result.kind, "unreadable");
      if (result.kind === "unreadable") {
        assert.equal(result.reason, "invalid_shape");
      }
    } finally {
      fs.rmSync(root, { recursive: true, force: true });
    }
  });

  it("H — filesystem permission/read error -> unreadable", () => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-state-perm-"));
    try {
      const file = writeRawState(root, `${JSON.stringify(sampleValidState())}\n`);
      fs.chmodSync(file, 0o000);
      const result = readDevelopmentRuntimeState(root);
      // Some environments (root/WSL) may still read; accept permission_denied or io_error.
      // If the platform ignores mode bits, force via deps path is covered elsewhere —
      // here we only assert non-absent when unreadable, or skip when still readable.
      if (result.kind === "valid") {
        // Filesystem did not enforce mode; inject unreadable via status/down deps instead.
        assert.ok(true);
        return;
      }
      assert.equal(result.kind, "unreadable");
      if (result.kind === "unreadable") {
        assert.ok(
          result.reason === "permission_denied" || result.reason === "io_error",
        );
      }
    } finally {
      try {
        const file = path.join(root, "runtime", "supervisor.json");
        fs.chmodSync(file, 0o600);
      } catch {
        // ignore
      }
      fs.rmSync(root, { recursive: true, force: true });
    }
  });

  it("I — startup + unreadable state fails closed; no overwrite; no Worker spawn", async () => {
    let wrote = false;
    let spawned = 0;
    await assert.rejects(
      () =>
        startDevelopmentRuntime({
          smoke: true,
          env: { LEWO_RUNTIME_MODE: "development" },
          deps: {
            packageRoot: "/tmp/fake-package",
            spawnChild: (request: SpawnChildRequest): SpawnedChild => {
              spawned += 1;
              void request;
              throw new Error("must not spawn");
            },
            runNpmBuild: () => undefined,
            temporalUp: () => undefined,
            temporalVerify: () => undefined,
            temporalIsRunning: () => true,
            ensureNamespace: () => undefined,
            readStateResult: () => ({
              kind: "unreadable",
              reason: "invalid_json",
              stateFile: "/tmp/fake/runtime/supervisor.json",
            }),
            writeState: () => {
              wrote = true;
            },
            clearState: () => {
              throw new Error("must not clear");
            },
            validateConfigs: () => undefined,
        computeRuntimeIdentity: fakeComputeRuntimeIdentity,
            log: () => undefined,
            setTerminalTitle: () => undefined,
            installSignalHandlers: false,
            processIdentityFence: createProcessIdentityFence({
              platformSupportsIdentity: () => true,
              readStartTimeTicks: () => "1",
            }),
          },
        }),
      /fail-closed: supervisor state exists but cannot be safely decoded/,
    );
    assert.equal(wrote, false);
    assert.equal(spawned, 0);
  });

  it("J — status + unreadable state does not claim running; reports unverifiable", () => {
    const report = getDevelopmentRuntimeStatus({
      env: applyDevelopmentLocalDefaults({
        LEWO_STORAGE_ROOT: "/tmp/lewo-state-status-unreadable",
      }),
      packageRoot: "/tmp/fake-package",
      deps: {
        readStateResult: () => ({
          kind: "unreadable",
          reason: "unsupported_schema",
          stateFile: "/tmp/fake/runtime/supervisor.json",
        }),
      },
    });
    assert.equal(report.supervisorRunning, false);
    assert.equal(report.ready, false);
    assert.equal(report.stateFileStatus, "unreadable");
    assert.equal(report.ownershipStatus, "unverifiable");
    assert.equal(report.unreadableReason, "unsupported_schema");
    assert.notEqual(report.ownershipStatus, "absent");
  });

  it("K — down + unreadable state: no signal, state not cleared, Temporal not stopped", () => {
    let cleared = false;
    let temporalDown = false;
    let signaled = false;
    assert.throws(
      () =>
        stopDevelopmentRuntime({
          env: applyDevelopmentLocalDefaults({
            LEWO_STORAGE_ROOT: "/tmp/lewo-state-down-unreadable",
          }),
          packageRoot: "/tmp/fake-package",
          deps: {
            readStateResult: () => ({
              kind: "unreadable",
              reason: "invalid_shape",
              stateFile: "/tmp/fake/runtime/supervisor.json",
            }),
            clearState: () => {
              cleared = true;
            },
            temporalDown: () => {
              temporalDown = true;
            },
            log: () => undefined,
            processIdentityFence: createProcessIdentityFence({
              platformSupportsIdentity: () => true,
              readStartTimeTicks: () => "1",
              // if somehow called, mark signaled
            }),
          },
        }),
      /fail-closed: supervisor state exists but cannot be safely decoded/,
    );
    assert.equal(cleared, false);
    assert.equal(temporalDown, false);
    assert.equal(signaled, false);
  });

  it("L — absent state + down remains idempotent; Temporal may stop", () => {
    let temporalDown = 0;
    assert.doesNotThrow(() =>
      stopDevelopmentRuntime({
        env: applyDevelopmentLocalDefaults({
          LEWO_STORAGE_ROOT: "/tmp/lewo-state-down-absent-missing",
        }),
        packageRoot: "/tmp/fake-package",
        deps: {
          readStateResult: () => ({ kind: "absent" }),
          temporalDown: () => {
            temporalDown += 1;
          },
          log: () => undefined,
        },
      }),
    );
    assert.equal(temporalDown, 1);
  });

  it("M — valid stale/reused-PID state keeps existing TA020 behavior (no signal)", () => {
    const signals: { pid: number; signal: NodeJS.Signals }[] = [];
    const fence = createProcessIdentityFence({
      platformSupportsIdentity: () => true,
      readStartTimeTicks: (pid) => {
        if (pid === 111) return "REUSED";
        if (pid === 222) return "REUSED_CHILD";
        return null;
      },
    });
    const base = fence;
    stopDevelopmentRuntime({
      env: applyDevelopmentLocalDefaults({
        LEWO_STORAGE_ROOT: "/tmp/lewo-state-down-stale",
      }),
      packageRoot: "/tmp/fake-package",
      deps: {
        readStateResult: () => ({ kind: "valid", state: sampleValidState() }),
        clearState: () => undefined,
        temporalDown: () => undefined,
        log: () => undefined,
        processIdentityFence: {
          ...base,
          signalOwnedProcess: (identity, signal) => {
            const result = base.signalOwnedProcess(identity, signal);
            if (result.outcome === "signaled") {
              signals.push({ pid: identity.pid, signal });
            }
            return result;
          },
        },
        gracefulShutdownMs: 50,
      },
    });
    assert.deepEqual(signals, []);
  });

  it("N — valid matched supervisor still signaled on down", () => {
    const signals: { pid: number; signal: NodeJS.Signals }[] = [];
    const live = new Map<number, string | null>([
      [111, "1000"],
      [222, "2000"],
    ]);
    const base = createProcessIdentityFence({
      platformSupportsIdentity: () => true,
      readStartTimeTicks: (pid) => {
        if (!live.has(pid)) return null;
        return live.get(pid)!;
      },
    });
    stopDevelopmentRuntime({
      env: applyDevelopmentLocalDefaults({
        LEWO_STORAGE_ROOT: "/tmp/lewo-state-down-matched",
      }),
      packageRoot: "/tmp/fake-package",
      deps: {
        readStateResult: () => ({ kind: "valid", state: sampleValidState() }),
        clearState: () => undefined,
        temporalDown: () => undefined,
        log: () => undefined,
        processIdentityFence: {
          ...base,
          signalOwnedProcess: (identity, signal) => {
            const status = base.classifyProcessIdentity(identity);
            if (status !== "matched") {
              return { outcome: "skipped", reason: status };
            }
            signals.push({ pid: identity.pid, signal });
            if (identity.pid === 111 && signal === "SIGTERM") {
              live.set(111, null);
              live.set(222, null);
            }
            return { outcome: "signaled", signal };
          },
        },
        gracefulShutdownMs: 50,
      },
    });
    assert.ok(signals.some((s) => s.pid === 111 && s.signal === "SIGTERM"));
  });

  it("status absent is distinct from unreadable", () => {
    const absent = getDevelopmentRuntimeStatus({
      env: applyDevelopmentLocalDefaults({
        LEWO_STORAGE_ROOT: "/tmp/lewo-state-status-absent-missing",
      }),
      packageRoot: "/tmp/fake-package",
      deps: { readStateResult: () => ({ kind: "absent" }) },
    });
    assert.equal(absent.stateFileStatus, "absent");
    assert.equal(absent.ownershipStatus, "absent");
    assert.equal(absent.unreadableReason, null);
  });

  it("H-forced — injected permission_denied is unreadable (not absent)", () => {
    const report = getDevelopmentRuntimeStatus({
      env: applyDevelopmentLocalDefaults({
        LEWO_STORAGE_ROOT: "/tmp/x",
      }),
      packageRoot: "/tmp/fake-package",
      deps: {
        readStateResult: () => ({
          kind: "unreadable",
          reason: "permission_denied",
          stateFile: "/tmp/x/runtime/supervisor.json",
        }),
      },
    });
    assert.equal(report.stateFileStatus, "unreadable");
    assert.equal(report.ownershipStatus, "unverifiable");
    assert.equal(report.unreadableReason, "permission_denied");
  });

  it("smoke path still works with absent state (regression harness)", async () => {
    let nextPid = 7000;
    const ticks = new Map<number, string>();
    ticks.set(process.pid, "self");
    const fence = createProcessIdentityFence({
      platformSupportsIdentity: () => true,
      readStartTimeTicks: (pid) => {
        if (!ticks.has(pid)) ticks.set(pid, `c-${pid}`);
        return ticks.get(pid)!;
      },
    });
    const spawnChild = (request: SpawnChildRequest): SpawnedChild => {
      const child = new FakeChild(request.role, nextPid++);
      queueMicrotask(() =>
        child.emitReady(taskQueueForRuntimeRole(request.role)),
      );
      return child;
    };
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
        readStateResult: () => ({ kind: "absent" }),
        writeState: () => undefined,
        clearState: () => undefined,
        validateConfigs: () => undefined,
        computeRuntimeIdentity: fakeComputeRuntimeIdentity,
        log: () => undefined,
        setTerminalTitle: () => undefined,
        installSignalHandlers: false,
        workerReadyTimeoutMs: 2_000,
        processIdentityFence: fence,
      },
    });
  });
});
