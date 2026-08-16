/**
 * TA020 process-identity fencing regressions (deterministic; no real kills of
 * unrelated host processes).
 */

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import {
  createProcessIdentityFence,
  parseProcStatStartTimeTicks,
  type LocalProcessIdentity,
  type ProcessIdentityFence,
} from "../src/runtime/local-process-identity.js";
import {
  DEVELOPMENT_RUNTIME_SUPERVISOR_SCHEMA,
  classifyExistingSupervisorState,
  getDevelopmentRuntimeStatus,
  resolveStartupAgainstExistingState,
  startDevelopmentRuntime,
  stopDevelopmentRuntime,
  type DevelopmentRuntimeSupervisorState,
  type SpawnChildRequest,
  type SpawnedChild,
  _developmentRuntimeInternals,
} from "../src/client/development-runtime.js";
import { formatWorkerReadyLine } from "../src/runtime/development-runtime-roles.js";
import { TASK_QUEUES, taskQueueForActivityRole, type ActivityWorkerRole } from "../src/runtime/task-queues.js";
import { EventEmitter } from "node:events";
import { PassThrough } from "node:stream";
import { applyDevelopmentLocalDefaults } from "../src/runtime/development-local-defaults.js";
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
  expectedKind: LocalProcessIdentity["expectedKind"] = "supervisor",
): LocalProcessIdentity {
  return { pid, startTimeTicks, expectedKind };
}

function fenceFromMap(
  live: Map<number, string | null | "unverifiable">,
  options?: { readonly platformSupports?: boolean },
): ProcessIdentityFence {
  return createProcessIdentityFence({
    platformSupportsIdentity: () => options?.platformSupports !== false,
    readStartTimeTicks: (pid) => {
      if (!live.has(pid)) {
        return null;
      }
      return live.get(pid)!;
    },
  });
}

class RecordingKillFence {
  readonly signals: { pid: number; signal: NodeJS.Signals }[] = [];
  readonly fence: ProcessIdentityFence;
  private readonly live: Map<number, string | null | "unverifiable">;
  private readonly mutateOnSignal:
    | ((
        pid: number,
        signal: NodeJS.Signals,
        live: Map<number, string | null | "unverifiable">,
      ) => void)
    | undefined;

  constructor(
    live: Map<number, string | null | "unverifiable">,
    mutateOnSignal?: (
      pid: number,
      signal: NodeJS.Signals,
      live: Map<number, string | null | "unverifiable">,
    ) => void,
  ) {
    this.live = live;
    this.mutateOnSignal = mutateOnSignal;
    const base = fenceFromMap(live);
    this.fence = {
      ...base,
      signalOwnedProcess: (identity, signal) => {
        const status = base.classifyProcessIdentity(identity);
        if (status !== "matched") {
          return { outcome: "skipped", reason: status };
        }
        this.signals.push({ pid: identity.pid, signal });
        this.mutateOnSignal?.(identity.pid, signal, this.live);
        return { outcome: "signaled", signal };
      },
    };
  }
}

function sampleState(overrides?: Partial<DevelopmentRuntimeSupervisorState>): DevelopmentRuntimeSupervisorState {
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
    ...overrides,
  };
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
    this.stderr.write(`${formatWorkerReadyLine({ role: this.role, taskQueue })}\n`);
  }
}

function taskQueueForRuntimeRole(role: SpawnedChild["role"]): string {
  if (role === "orchestration") {
    return TASK_QUEUES.orchestration;
  }
  return taskQueueForActivityRole(role as ActivityWorkerRole);
}

describe("TA020 process identity fencing", () => {
  it("A — same PID + same start token matches", () => {
    const live = new Map<number, string | null | "unverifiable">([[42, "999"]]);
    const fence = fenceFromMap(live);
    const identity = makeIdentity(42, "999");
    assert.equal(fence.classifyProcessIdentity(identity), "matched");
    assert.equal(fence.processIdentityMatches(identity), true);
  });

  it("B — same PID + different start token does not match", () => {
    const live = new Map<number, string | null | "unverifiable">([[42, "1001"]]);
    const fence = fenceFromMap(live);
    const identity = makeIdentity(42, "999");
    assert.equal(fence.classifyProcessIdentity(identity), "stale");
    assert.equal(fence.processIdentityMatches(identity), false);
  });

  it("C — reused supervisor PID does not block startup", async () => {
    const fence = createProcessIdentityFence({
      platformSupportsIdentity: () => true,
      readStartTimeTicks: (pid) => {
        if (pid === 111) return "REUSED";
        if (pid === process.pid) return "self";
        return `child-${pid}`;
      },
    });
    let cleared = false;
    let nextPid = 5000;
    const spawnChild = (request: SpawnChildRequest): SpawnedChild => {
      const child = new FakeChild(request.role, nextPid++);
      queueMicrotask(() => child.emitReady(taskQueueForRuntimeRole(request.role)));
      return child;
    };
    const existing = sampleState();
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
        readStateResult: () => ({ kind: "valid", state: existing }),
        writeState: () => undefined,
        clearState: () => {
          cleared = true;
        },
        validateConfigs: () => undefined,
        computeRuntimeIdentity: fakeComputeRuntimeIdentity,
        log: () => undefined,
        setTerminalTitle: () => undefined,
        installSignalHandlers: false,
        workerReadyTimeoutMs: 2_000,
        processIdentityFence: fence,
      },
    });
    assert.equal(cleared, true);
  });

  it("D — reused supervisor PID is not reported running by status", () => {
    const fence = fenceFromMap(new Map([[111, "REUSED"], [222, "2000"]]));
    const report = getDevelopmentRuntimeStatus({
      env: applyDevelopmentLocalDefaults({
        LEWO_STORAGE_ROOT: "/tmp/lewo-identity-status-missing",
      }),
      packageRoot: "/tmp/fake-package",
      deps: {
        readStateResult: () => ({ kind: "valid", state: sampleState() }),
        processIdentityFence: fence,
      },
    });
    assert.equal(report.supervisorRunning, false);
    assert.equal(report.supervisorIdentityStatus, "stale");
    assert.equal(report.supervisorPid, null);
    assert.equal(report.stateFileStatus, "valid");
    assert.equal(report.ownershipStatus, "established");
    assert.equal(report.children[0]?.alive, true); // child identity still matches in this fixture
  });

  it("E — stale reused child PID receives no signal on down", () => {
    const recorder = new RecordingKillFence(
      new Map([
        [111, null], // supervisor absent
        [222, "REUSED_CHILD"], // child pid reused
      ]),
    );
    stopDevelopmentRuntime({
      env: applyDevelopmentLocalDefaults({
        LEWO_STORAGE_ROOT: "/tmp/lewo-identity-down-e",
      }),
      packageRoot: "/tmp/fake-package",
      deps: {
        readStateResult: () => ({ kind: "valid", state: sampleState() }),
        clearState: () => undefined,
        temporalDown: () => undefined,
        log: () => undefined,
        processIdentityFence: recorder.fence,
        gracefulShutdownMs: 50,
      },
    });
    assert.deepEqual(recorder.signals, []);
  });

  it("F — stale reused supervisor PID receives no signal on down", () => {
    const recorder = new RecordingKillFence(
      new Map([
        [111, "REUSED_SUP"],
        [222, null],
      ]),
    );
    stopDevelopmentRuntime({
      env: applyDevelopmentLocalDefaults({
        LEWO_STORAGE_ROOT: "/tmp/lewo-identity-down-f",
      }),
      packageRoot: "/tmp/fake-package",
      deps: {
        readStateResult: () => ({ kind: "valid", state: sampleState() }),
        clearState: () => undefined,
        temporalDown: () => undefined,
        log: () => undefined,
        processIdentityFence: recorder.fence,
        gracefulShutdownMs: 50,
      },
    });
    assert.ok(!recorder.signals.some((s) => s.pid === 111));
  });

  it("G — matching owned supervisor is signaled on down", () => {
    const recorder = new RecordingKillFence(
      new Map([
        [111, "1000"],
        [222, "2000"],
      ]),
      (pid, signal, live) => {
        if (pid === 111 && signal === "SIGTERM") {
          live.set(111, null);
          live.set(222, null); // supervisor stopped children
        }
      },
    );
    stopDevelopmentRuntime({
      env: applyDevelopmentLocalDefaults({
        LEWO_STORAGE_ROOT: "/tmp/lewo-identity-down-g",
      }),
      packageRoot: "/tmp/fake-package",
      deps: {
        readStateResult: () => ({ kind: "valid", state: sampleState() }),
        clearState: () => undefined,
        temporalDown: () => undefined,
        log: () => undefined,
        processIdentityFence: recorder.fence,
        gracefulShutdownMs: 50,
      },
    });
    assert.ok(
      recorder.signals.some((s) => s.pid === 111 && s.signal === "SIGTERM"),
    );
    // Preferred path: do not race-signal children while supervisor matched first.
    assert.ok(!recorder.signals.some((s) => s.pid === 222 && s.signal === "SIGTERM"));
  });

  it("H — matching orphan Worker may be signaled when supervisor absent", () => {
    const recorder = new RecordingKillFence(
      new Map([
        [111, null],
        [222, "2000"],
      ]),
      (pid, signal, live) => {
        if (pid === 222 && signal === "SIGTERM") {
          live.set(222, null);
        }
      },
    );
    stopDevelopmentRuntime({
      env: applyDevelopmentLocalDefaults({
        LEWO_STORAGE_ROOT: "/tmp/lewo-identity-down-h",
      }),
      packageRoot: "/tmp/fake-package",
      deps: {
        readStateResult: () => ({ kind: "valid", state: sampleState() }),
        clearState: () => undefined,
        temporalDown: () => undefined,
        log: () => undefined,
        processIdentityFence: recorder.fence,
        gracefulShutdownMs: 50,
      },
    });
    assert.ok(
      recorder.signals.some((s) => s.pid === 222 && s.signal === "SIGTERM"),
    );
  });

  it("I — identity change between SIGTERM and SIGKILL skips SIGKILL", () => {
    const recorder = new RecordingKillFence(
      new Map([
        [111, null],
        [222, "2000"],
      ]),
      (pid, signal, live) => {
        if (pid === 222 && signal === "SIGTERM") {
          // PID reused by unrelated process before escalation.
          live.set(222, "REPLACEMENT");
        }
      },
    );
    stopDevelopmentRuntime({
      env: applyDevelopmentLocalDefaults({
        LEWO_STORAGE_ROOT: "/tmp/lewo-identity-down-i",
      }),
      packageRoot: "/tmp/fake-package",
      deps: {
        readStateResult: () => ({ kind: "valid", state: sampleState() }),
        clearState: () => undefined,
        temporalDown: () => undefined,
        log: () => undefined,
        processIdentityFence: recorder.fence,
        gracefulShutdownMs: 50,
      },
    });
    assert.ok(
      recorder.signals.some((s) => s.pid === 222 && s.signal === "SIGTERM"),
    );
    assert.ok(
      !recorder.signals.some((s) => s.pid === 222 && s.signal === "SIGKILL"),
    );
  });

  it("J — unprovable identity fail-closes with no destructive signal", () => {
    const recorder = new RecordingKillFence(
      new Map([
        [111, "unverifiable"],
        [222, "2000"],
      ]),
    );
    assert.throws(
      () =>
        stopDevelopmentRuntime({
          env: applyDevelopmentLocalDefaults({
            LEWO_STORAGE_ROOT: "/tmp/lewo-identity-down-j",
          }),
          packageRoot: "/tmp/fake-package",
          deps: {
            readStateResult: () => ({ kind: "valid", state: sampleState() }),
            clearState: () => {
              throw new Error("must not clear");
            },
            temporalDown: () => undefined,
            log: () => undefined,
            processIdentityFence: recorder.fence,
            gracefulShutdownMs: 50,
          },
        }),
      /unverifiable/,
    );
    assert.deepEqual(recorder.signals, []);
  });

  it("K/L — startedAtUtc stable across persists; heartbeatAtUtc advances", async () => {
    const persisted: DevelopmentRuntimeSupervisorState[] = [];
    let clock = Date.parse("2026-08-15T12:00:00.000Z");
    const liveTicks = new Map<number, string>();
    liveTicks.set(process.pid, "sup");
    let nextPid = 6000;
    const fence = createProcessIdentityFence({
      platformSupportsIdentity: () => true,
      readStartTimeTicks: (pid) => liveTicks.get(pid) ?? null,
    });
    const spawnChild = (request: SpawnChildRequest): SpawnedChild => {
      const pid = nextPid++;
      liveTicks.set(pid, `c-${pid}`);
      const child = new FakeChild(request.role, pid);
      queueMicrotask(() => child.emitReady(taskQueueForRuntimeRole(request.role)));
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
        writeState: (s) => {
          persisted.push(structuredClone(s));
          clock += 1_000;
        },
        clearState: () => undefined,
        validateConfigs: () => undefined,
        computeRuntimeIdentity: fakeComputeRuntimeIdentity,
        readStateResult: () => ({ kind: "absent" as const }),
        log: () => undefined,
        setTerminalTitle: () => undefined,
        installSignalHandlers: false,
        workerReadyTimeoutMs: 2_000,
        processIdentityFence: fence,
        now: () => {
          const d = new Date(clock);
          return d;
        },
      },
    });
    assert.ok(persisted.length >= 2);
    const started = persisted[0]!.startedAtUtc;
    assert.ok(persisted.every((s) => s.startedAtUtc === started));
    const heartbeats = persisted.map((s) => s.heartbeatAtUtc);
    assert.ok(heartbeats[heartbeats.length - 1]! > heartbeats[0]!);
  });

  it("M — state file mode 0600 and runtime dir not world-writable", () => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-runtime-perm-"));
    try {
      const state = sampleState();
      _developmentRuntimeInternals.writeStateFile(state, root);
      const dir = path.join(root, "runtime");
      const file = path.join(dir, "supervisor.json");
      const fileMode = fs.statSync(file).mode & 0o777;
      const dirMode = fs.statSync(dir).mode & 0o777;
      assert.equal(fileMode, 0o600);
      assert.equal(dirMode & 0o022, 0);
      assert.ok((dirMode & 0o700) === 0o700 || dirMode === 0o700);
    } finally {
      fs.rmSync(root, { recursive: true, force: true });
    }
  });

  it("parses /proc stat starttime (field 22) fail-closed", () => {
    const line =
      "1234 (my proc) R 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 987654 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0";
    assert.equal(parseProcStatStartTimeTicks(line), "987654");
    assert.equal(parseProcStatStartTimeTicks(""), null);
    assert.equal(parseProcStatStartTimeTicks("broken"), null);
  });

  it("startup rejects matched supervisor; fail-closes unverifiable", () => {
    const matched = fenceFromMap(new Map([[111, "1000"], [222, "2000"]]));
    assert.equal(
      resolveStartupAgainstExistingState(sampleState(), matched).action,
      "reject_running",
    );
    const unverifiable = fenceFromMap(
      new Map([[111, "unverifiable"], [222, "2000"]]),
    );
    assert.equal(
      resolveStartupAgainstExistingState(sampleState(), unverifiable).action,
      "fail_closed",
    );
    const stale = fenceFromMap(new Map([[111, "OTHER"], [222, null]]));
    assert.equal(
      resolveStartupAgainstExistingState(sampleState(), stale).action,
      "clear_stale",
    );
    assert.equal(
      classifyExistingSupervisorState(sampleState(), stale).allGoneOrStale,
      true,
    );
  });

  it("real /proc capture matches self", () => {
    if (process.platform !== "linux") {
      return;
    }
    const fence = createProcessIdentityFence();
    const identity = fence.captureProcessIdentity(process.pid, "supervisor");
    assert.equal(fence.classifyProcessIdentity(identity), "matched");
    assert.equal(
      fence.classifyProcessIdentity({
        ...identity,
        startTimeTicks: "0",
      }),
      "stale",
    );
  });
});
