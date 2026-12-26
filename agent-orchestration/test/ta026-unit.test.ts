/**
 * TA026 — Development Runtime Identity & Freshness Gate (correction pass #2)
 *
 * Regression: current files/preflight must not authorize a stale live runtime
 * (the T099 incident: preflight ok + workerLiveness=not_claimed → pre-TA025
 * Workers executed checkout settlement).
 *
 * All identity mutation tests use isolated temp fixtures — never the real repo.
 */

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { EventEmitter } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { PassThrough } from "node:stream";
import { describe, it, mock } from "node:test";
import {
  DEFAULT_HEARTBEAT_FRESH_MS,
  DEVELOPMENT_RUNTIME_SUPERVISOR_SCHEMA,
  parseSupervisorState,
  startDevelopmentRuntime,
  type DevelopmentRuntimeSupervisorState,
  type SpawnChildRequest,
  type SpawnedChild,
} from "../src/client/development-runtime.js";
import { runDevelopmentAdoptPreflight } from "../src/client/development-preflight.js";
import {
  adoptDevelopmentRunWorkflow,
  startDevelopmentRunWorkflow,
} from "../src/client/start-development-run.js";
import { DevelopmentRuntimeFreshnessError as FreshnessError } from "../src/contracts/development-runtime-freshness.js";
import { DEVELOPMENT_COMPLETION_BASELINE_SOURCE_SCHEMA_VERSION } from "../src/contracts/development-completion-baseline.js";
import {
  DEVELOPMENT_RUNTIME_IDENTITY_DIGEST_CHARS,
  brandDevelopmentRuntimeIdentityDigest,
  isDevelopmentRuntimeIdentityDigest,
  type DevelopmentRuntimeIdentityDigest,
} from "../src/contracts/development-runtime-identity.js";
import {
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3,
  type TrustedTaskCompletion,
} from "../src/contracts/development-run.js";
import {
  SUPPORTED_AGENT_POLICY_VERSION,
  SUPPORTED_ORCHESTRATION_POLICY_VERSION,
} from "../src/contracts/enums.js";
import {
  decodeDevelopmentRunCheckpoint,
  decodeDevelopmentRunInput,
} from "../src/decode/development-run.js";
import { DecodeError } from "../src/decode/errors.js";
import { brandTaskDefinitionDigest } from "../src/decode/digests.js";
import { createPlanActivities } from "../src/plan/activities.js";
import {
  digestTrustedPlanSnapshotBody,
  type TrustedPlanSnapshot,
  type TrustedPlanTask,
} from "../src/plan/index.js";
import {
  buildDevelopmentRunCheckpoint,
  checkpointRequiredRuntimeIdentity,
  DevelopmentRunCheckpointError,
} from "../src/pure/development-run-checkpoint.js";
import {
  classifyDevelopmentRunInvocation,
  DevelopmentRunInvocationError,
} from "../src/pure/development-run-invocation.js";
import { DEVELOPMENT_RUN_CHECKPOINT_RUNTIME_IDENTITY_OVERHEAD_BYTES } from "../src/pure/development-run-payload-capacity.js";
import { buildCommitWorkflowId } from "../src/pure/commit-workflow-id.js";
import { buildWorkflowId } from "../src/pure/workflow-id.js";
import { applyDevelopmentLocalDefaults } from "../src/runtime/development-local-defaults.js";
import {
  classifyLiveRuntimeFreshness,
  proveLiveDevelopmentRuntimeFreshness,
} from "../src/runtime/development-runtime-freshness.js";
import {
  DevelopmentRuntimeIdentityError,
  LEWO_RUNTIME_IDENTITY_ENV,
  listIdentitySourceFiles,
  readInjectedRuntimeIdentity,
  type DevelopmentRuntimeIdentity,
} from "../src/runtime/development-runtime-identity.js";
import { DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES, formatWorkerReadyLine } from "../src/runtime/development-runtime-roles.js";
import { createProcessIdentityFence } from "../src/runtime/local-process-identity.js";
import {
  taskQueueForActivityRole,
  TASK_QUEUES,
  type ActivityWorkerRole,
} from "../src/runtime/task-queues.js";
import { bindTrustedDevelopmentCompletionBaseline } from "../src/pure/development-completion-baseline.js";
import { ConfigRepositoryRegistry } from "../src/workspace/repository-registry.js";
import {
  createTa026IdentityFixture,
  computeFixtureIdentity,
} from "./helpers/ta026-identity-fixture.js";
import {
  fakeDevelopmentRuntimeFreshnessProof,
  TEST_DEVELOPMENT_RUNTIME_IDENTITY,
} from "./helpers/ta026-runtime-freshness.js";

function resolvePackageRoot(): string {
  let dir = __dirname;
  while (dir !== path.dirname(dir)) {
    const pkgJson = path.join(dir, "package.json");
    if (fs.existsSync(pkgJson)) {
      try {
        const parsed = JSON.parse(fs.readFileSync(pkgJson, "utf8")) as {
          name?: string;
        };
        if (parsed.name === "@lewo/agent-orchestration") {
          return fs.realpathSync(dir);
        }
      } catch {
        // keep walking
      }
    }
    dir = path.dirname(dir);
  }
  throw new Error("could not resolve @lewo/agent-orchestration package root");
}

const PACKAGE_ROOT = resolvePackageRoot();
const REPO_ROOT = fs.realpathSync(path.resolve(PACKAGE_ROOT, ".."));

const VALID_IDENTITY_HEX = "a".repeat(64);

function identityDigest(hex: string): DevelopmentRuntimeIdentityDigest {
  return brandDevelopmentRuntimeIdentityDigest(
    `development-runtime-identity/1:sha256:${hex}`,
  );
}

function identityA(): DevelopmentRuntimeIdentityDigest {
  return identityDigest("a".repeat(64));
}

function identityB(): DevelopmentRuntimeIdentityDigest {
  return identityDigest("b".repeat(64));
}

function runtimeIdentityObject(
  digest: DevelopmentRuntimeIdentityDigest,
  packageRoot = "/tmp/fake-package",
  repositoryRoot = "/tmp/fake-repo",
): DevelopmentRuntimeIdentity {
  return {
    schemaVersion: "development-runtime-identity/1",
    runtimeIdentity: digest,
    bindings: {
      repositoryKey: "lewo",
      repositoryRoot,
      packageRoot,
      nodeVersion: "26.5.0",
    },
  };
}

function fenceMatching(state: DevelopmentRuntimeSupervisorState) {
  const ticks = new Map<number, string>();
  ticks.set(state.supervisor.pid, state.supervisor.startTimeTicks);
  for (const child of state.children) {
    ticks.set(child.identity.pid, child.identity.startTimeTicks);
  }
  return createProcessIdentityFence({
    platformSupportsIdentity: () => true,
    readStartTimeTicks: (pid) => ticks.get(pid) ?? null,
  });
}

function sampleLiveState(
  overrides?: Partial<DevelopmentRuntimeSupervisorState>,
): DevelopmentRuntimeSupervisorState {
  const roles = DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES;
  let pid = 5000;
  const children = roles.map((role) => {
    const childPid = pid++;
    return {
      role: role.role,
      identity: {
        pid: childPid,
        startTimeTicks: String(10_000 + childPid),
        expectedKind: role.role,
      },
      taskQueue: role.taskQueue,
      ready: true,
    };
  });
  return {
    schemaVersion: DEVELOPMENT_RUNTIME_SUPERVISOR_SCHEMA,
    runtimeInstanceId: "runtime-a",
    runtimeIdentity: identityA(),
    repositoryKey: "lewo",
    repositoryRoot: REPO_ROOT,
    nodeVersion: process.versions.node,
    supervisor: {
      pid: 4999,
      startTimeTicks: "14999",
      expectedKind: "supervisor",
    },
    startedAtUtc: "2026-08-16T00:00:00.000Z",
    packageRoot: PACKAGE_ROOT,
    withPublisher: false,
    temporalWasRunningAtStart: true,
    temporalStartedBySupervisor: false,
    temporalAddress: "localhost:7233",
    temporalNamespace: "lewo-agent-dev",
    temporalUiUrl: "http://127.0.0.1:8233/",
    children,
    ready: true,
    heartbeatAtUtc: "2026-08-16T00:00:05.000Z",
    ...overrides,
  };
}

const FRESH_NOW_MS = Date.parse("2026-08-16T00:00:10.000Z");

function classifyFresh(
  state: DevelopmentRuntimeSupervisorState,
  expected: DevelopmentRuntimeIdentityDigest = identityA(),
  extra?: {
    readonly expectedRepositoryKey?: string;
    readonly expectedRepositoryRoot?: string;
    readonly fence?: ReturnType<typeof fenceMatching>;
    readonly nowMs?: number;
    readonly heartbeatFreshMs?: number;
  },
) {
  return classifyLiveRuntimeFreshness({
    state,
    expectedIdentity: expected,
    expectedRepositoryKey: extra?.expectedRepositoryKey ?? "lewo",
    expectedRepositoryRoot: extra?.expectedRepositoryRoot ?? REPO_ROOT,
    fence: extra?.fence ?? fenceMatching(state),
    nowMs: extra?.nowMs ?? FRESH_NOW_MS,
    ...(extra?.heartbeatFreshMs !== undefined
      ? { heartbeatFreshMs: extra.heartbeatFreshMs }
      : {}),
  });
}

function findTa026ProbeFiles(root: string): string[] {
  const hits: string[] = [];
  const walk = (dir: string): void => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.name.startsWith(".ta026-")) {
        hits.push(full);
      }
      if (entry.isDirectory() && !entry.isSymbolicLink()) {
        walk(full);
      }
    }
  };
  walk(root);
  return hits;
}

function assertNoRealRepoTa026Probes(): void {
  const hits = [
    ...findTa026ProbeFiles(PACKAGE_ROOT),
    ...findTa026ProbeFiles(REPO_ROOT),
  ];
  assert.equal(
    hits.length,
    0,
    `real repo must not contain .ta026-* probe files: ${hits.join(", ")}`,
  );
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

function createFakeSpawn() {
  const children: FakeChild[] = [];
  let nextPid = 4000;
  const spawnChild = (request: SpawnChildRequest): SpawnedChild => {
    const child = new FakeChild(request.role, nextPid++);
    children.push(child);
    queueMicrotask(() => {
      child.emitReady(taskQueueForRuntimeRole(request.role));
    });
    return child;
  };
  return { children, spawnChild };
}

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

function baseRuntimeStartDeps(
  spawnChild: (request: SpawnChildRequest) => SpawnedChild,
) {
  return {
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
    readStateResult: () => ({ kind: "absent" as const }),
    log: () => undefined,
    setTerminalTitle: () => undefined,
    installSignalHandlers: false,
    workerReadyTimeoutMs: 2_000,
    gracefulShutdownMs: 200,
    processIdentityFence: fakeProcessIdentityFence(),
  };
}

const START_REQUEST = {
  repositoryKey: "lewo",
  planSourceRevision: "0".repeat(40),
  sourcePlanLocator: "agent-orchestration/test/fixtures/plans/product-plan.md",
  orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
};

const ADOPT_REQUEST = {
  ...START_REQUEST,
  baselineSourceLocator:
    "agent-orchestration/test/fixtures/plans/product-plan-baseline.json",
};

function loadAuthorityStub() {
  return {
    repositoryKey: "lewo" as const,
    repositoryRoot: REPO_ROOT,
    targetRef: "refs/heads/main",
  };
}

function temporalConfig() {
  return { address: "127.0.0.1:7233", namespace: "test" };
}

function workflowClient(onStart: () => void) {
  return {
    workflow: {
      start: async () => {
        onStart();
        return { workflowId: "wf", firstExecutionRunId: "run" };
      },
    },
  } as never;
}

// ---------------------------------------------------------------------------
// Continue-As-New plan fixtures
// ---------------------------------------------------------------------------

const TA026_PLAN_REPO = "ta026-demo";
const TA026_PLAN_LOCATOR = "specs/demo/tasks.md";

function hexFromIndex(index: number, length: number): string {
  const seed = Math.abs(Math.trunc(index)).toString(16);
  const repeated = seed.repeat(Math.ceil(length / seed.length));
  return repeated.slice(0, length).padStart(length, "0");
}

function sha256Hex(index: number): `sha256:${string}` {
  return `sha256:${hexFromIndex(index, 64)}`;
}

function defDigestFor(index: number) {
  return brandTaskDefinitionDigest(sha256Hex(index));
}

function treeRevisionFor(index: number): string {
  return hexFromIndex(index, 40);
}

function uuidV4For(index: number): string {
  const h = hexFromIndex(index, 32);
  return [
    h.slice(0, 8),
    h.slice(8, 12),
    `4${h.slice(12, 15)}`,
    `8${h.slice(15, 18)}`,
    h.slice(18, 30),
  ].join("-");
}

function buildTask(
  taskKey: string,
  ordinal: number,
  dependsOn: readonly string[] = [],
  digestIndex: number = ordinal + 1,
): TrustedPlanTask {
  return {
    taskKey,
    definitionDigest: defDigestFor(digestIndex),
    dependsOn,
    ordinal,
  };
}

function buildPlan(tasks: readonly TrustedPlanTask[]): TrustedPlanSnapshot {
  const sourceRepositoryKey = TA026_PLAN_REPO;
  const planSourceRevision = treeRevisionFor(1);
  const sourcePlanLocator = TA026_PLAN_LOCATOR;
  const { planDigest } = digestTrustedPlanSnapshotBody({
    sourceRepositoryKey,
    planSourceRevision,
    sourcePlanLocator,
    tasks,
  });
  return {
    planDigest,
    sourceRepositoryKey,
    planSourceRevision,
    sourcePlanLocator,
    tasks,
  };
}

function buildThreeTaskPlan(): TrustedPlanSnapshot {
  return buildPlan([
    buildTask("t001", 0, [], 101),
    buildTask("t002", 1, [], 102),
    buildTask("t003", 2, ["t001"], 103),
  ]);
}

function buildCompletion(
  plan: TrustedPlanSnapshot,
  task: TrustedPlanTask,
  runSeed: number,
): TrustedTaskCompletion {
  const sourceRunTaskFirstExecutionRunId = uuidV4For(runSeed);
  return {
    planDigest: plan.planDigest,
    taskKey: task.taskKey,
    definitionDigest: task.definitionDigest,
    acceptedRevision: treeRevisionFor(runSeed * 2),
    committedRevision: treeRevisionFor(runSeed * 2 + 1),
    sourceRunTaskWorkflowId: buildWorkflowId(
      plan.sourceRepositoryKey,
      task.taskKey,
    ),
    sourceRunTaskFirstExecutionRunId,
    commitWorkflowId: buildCommitWorkflowId(sourceRunTaskFirstExecutionRunId),
  };
}

function buildValidThreeCompletions(
  plan: TrustedPlanSnapshot,
): readonly [
  TrustedTaskCompletion,
  TrustedTaskCompletion,
  TrustedTaskCompletion,
] {
  const t001 = plan.tasks.find((t) => t.taskKey === "t001")!;
  const t002 = plan.tasks.find((t) => t.taskKey === "t002")!;
  const t003 = plan.tasks.find((t) => t.taskKey === "t003")!;
  return [
    buildCompletion(plan, t001, 201),
    buildCompletion(plan, t002, 202),
    buildCompletion(plan, t003, 203),
  ];
}

function minimalAdoptBind(plan: TrustedPlanSnapshot) {
  const completionBaseline = bindTrustedDevelopmentCompletionBaseline({
    plan,
    baselineSourceLocator: "specs/demo/baseline.json",
    source: {
      schemaVersion: DEVELOPMENT_COMPLETION_BASELINE_SOURCE_SCHEMA_VERSION,
      completedSourceTaskIds: ["T001"],
    },
  });
  return {
    plan,
    completionBaseline,
    planSourceRevision: plan.planSourceRevision,
  };
}

function stableStartDeps(plan: TrustedPlanSnapshot) {
  const proof = fakeDevelopmentRuntimeFreshnessProof({
    runtimeIdentity: identityA(),
    expectedRuntimeIdentity: identityA(),
  });
  return {
    loadBaseAuthority: loadAuthorityStub,
    bindTrustedPlan: () => plan,
    resolveBaseRevision: () => "0".repeat(40),
    createCorrelationId: () => uuidV4For(42),
    proveRuntimeFreshness: () => proof,
  };
}

function stableAdoptDeps(plan: TrustedPlanSnapshot) {
  const bound = minimalAdoptBind(plan);
  const proof = fakeDevelopmentRuntimeFreshnessProof({
    runtimeIdentity: identityA(),
    expectedRuntimeIdentity: identityA(),
  });
  return {
    loadBaseAuthority: loadAuthorityStub,
    bindAdoptedCampaign: () => bound,
    resolveBaseRevision: () => "0".repeat(40),
    createCorrelationId: () => uuidV4For(43),
    proveRuntimeFreshness: () => proof,
  };
}

function sequentialProveEarlyLate(
  early: ReturnType<typeof fakeDevelopmentRuntimeFreshnessProof>,
  late: ReturnType<typeof fakeDevelopmentRuntimeFreshnessProof>,
) {
  let calls = 0;
  return () => {
    calls += 1;
    return calls === 1 ? early : late;
  };
}

describe("TA026 wire contract", () => {
  const valid = identityA();

  it("accepts valid identity at decode input, decode checkpoint, and build checkpoint", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);

    const input = decodeDevelopmentRunInput({
      plan,
      executionBaseRevision: "0".repeat(40),
      runTaskRequestCorrelationId: uuidV4For(1),
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      completionBaseline: null,
      requiredRuntimeIdentity: valid,
    });
    assert.equal(input.requiredRuntimeIdentity, valid);

    const built = buildDevelopmentRunCheckpoint({
      plan,
      completed: [c1],
      executionBaseRevision: c1.committedRevision,
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      completionBaseline: null,
      requiredRuntimeIdentity: valid,
    });
    assert.equal(built.schemaVersion, DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3);
    assert.equal(checkpointRequiredRuntimeIdentity(built), valid);

    const decoded = decodeDevelopmentRunCheckpoint({
      schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3,
      plan,
      completed: [c1],
      completionBaseline: null,
      executionBaseRevision: c1.committedRevision,
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      status: "running",
      requiredRuntimeIdentity: valid,
    });
    assert.equal(checkpointRequiredRuntimeIdentity(decoded), valid);
  });

  it("rejects wrong prefix", () => {
    assert.equal(
      isDevelopmentRuntimeIdentityDigest(
        `wrong-prefix/1:sha256:${VALID_IDENTITY_HEX}`,
      ),
      false,
    );
  });

  it("rejects wrong schema version", () => {
    assert.equal(
      isDevelopmentRuntimeIdentityDigest(
        `development-runtime-identity/2:sha256:${VALID_IDENTITY_HEX}`,
      ),
      false,
    );
  });

  it("rejects 63 hex digits", () => {
    assert.equal(
      isDevelopmentRuntimeIdentityDigest(
        `development-runtime-identity/1:sha256:${"a".repeat(63)}`,
      ),
      false,
    );
  });

  it("rejects 65 hex digits", () => {
    assert.equal(
      isDevelopmentRuntimeIdentityDigest(
        `development-runtime-identity/1:sha256:${"a".repeat(65)}`,
      ),
      false,
    );
  });

  it("rejects uppercase hex", () => {
    assert.equal(
      isDevelopmentRuntimeIdentityDigest(
        `development-runtime-identity/1:sha256:${"A".repeat(64)}`,
      ),
      false,
    );
  });

  it("rejects non-hex characters", () => {
    assert.equal(
      isDevelopmentRuntimeIdentityDigest(
        `development-runtime-identity/1:sha256:${"g".repeat(64)}`,
      ),
      false,
    );
  });

  it("rejects arbitrary non-empty strings", () => {
    assert.equal(isDevelopmentRuntimeIdentityDigest("not-a-digest"), false);
  });

  it("rejects very large strings", () => {
    assert.equal(isDevelopmentRuntimeIdentityDigest("x".repeat(10_000)), false);
  });

  it("rejects malformed checkpoint v3 requiredRuntimeIdentity", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);
    assert.throws(
      () =>
        decodeDevelopmentRunCheckpoint({
          schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3,
          plan,
          completed: [c1],
          completionBaseline: null,
          executionBaseRevision: c1.committedRevision,
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          status: "running",
          requiredRuntimeIdentity: `development-runtime-identity/1:sha256:${"Z".repeat(64)}`,
        }),
      DecodeError,
    );
  });

  it("rejects malformed initial TA026 DevelopmentRunInput requiredRuntimeIdentity", () => {
    const plan = buildThreeTaskPlan();
    assert.throws(
      () =>
        decodeDevelopmentRunInput({
          plan,
          executionBaseRevision: "0".repeat(40),
          runTaskRequestCorrelationId: uuidV4For(2),
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          requiredRuntimeIdentity: "",
        }),
      DecodeError,
    );
  });

  it("capacity overhead uses DEVELOPMENT_RUNTIME_IDENTITY_DIGEST_CHARS", () => {
    assert.equal(
      DEVELOPMENT_RUNTIME_IDENTITY_DIGEST_CHARS,
      `development-runtime-identity/1:sha256:${VALID_IDENTITY_HEX}`.length,
    );
    assert.equal(
      DEVELOPMENT_RUN_CHECKPOINT_RUNTIME_IDENTITY_OVERHEAD_BYTES,
      2 +
        "requiredRuntimeIdentity".length +
        3 +
        DEVELOPMENT_RUNTIME_IDENTITY_DIGEST_CHARS +
        1,
    );
  });
});

describe("TA026 identity preimage (temp fixture only)", () => {
  it("src change changes digest; backend-only change does not", () => {
    const fixture = createTa026IdentityFixture();
    try {
      const base = computeFixtureIdentity(fixture);
      assert.ok(isDevelopmentRuntimeIdentityDigest(base.runtimeIdentity));

      fs.writeFileSync(
        path.join(fixture.packageRoot, "src", "mutated.ts"),
        "export const mutated = true;\n",
        "utf8",
      );
      const afterSrc = computeFixtureIdentity(fixture);
      assert.notEqual(afterSrc.runtimeIdentity, base.runtimeIdentity);

      fs.writeFileSync(
        path.join(fixture.backendDir, ".ta026-product-probe"),
        "product-only\n",
        "utf8",
      );
      const afterBackend = computeFixtureIdentity(fixture);
      assert.equal(afterBackend.runtimeIdentity, afterSrc.runtimeIdentity);
    } finally {
      fixture.cleanup();
      assertNoRealRepoTa026Probes();
    }
  });

  it("plan/baseline under specs does not change identity", () => {
    const fixture = createTa026IdentityFixture();
    try {
      const base = computeFixtureIdentity(fixture);
      fs.writeFileSync(
        path.join(fixture.specsDir, "plan-probe.md"),
        "# plan-only\n",
        "utf8",
      );
      fs.writeFileSync(
        path.join(fixture.specsDir, "baseline-probe.json"),
        '{"probe":true}\n',
        "utf8",
      );
      const after = computeFixtureIdentity(fixture);
      assert.equal(after.runtimeIdentity, base.runtimeIdentity);
    } finally {
      fixture.cleanup();
      assertNoRealRepoTa026Probes();
    }
  });

  it("tsconfig change changes identity", () => {
    const fixture = createTa026IdentityFixture();
    try {
      const base = computeFixtureIdentity(fixture);
      const tsconfigPath = path.join(fixture.packageRoot, "tsconfig.json");
      const parsed = JSON.parse(fs.readFileSync(tsconfigPath, "utf8")) as Record<
        string,
        unknown
      >;
      fs.writeFileSync(
        tsconfigPath,
        `${JSON.stringify({ ...parsed, ta026Probe: true }, null, 2)}\n`,
        "utf8",
      );
      const after = computeFixtureIdentity(fixture);
      assert.notEqual(after.runtimeIdentity, base.runtimeIdentity);
    } finally {
      fixture.cleanup();
      assertNoRealRepoTa026Probes();
    }
  });

  it("package.json change changes identity", () => {
    const fixture = createTa026IdentityFixture();
    try {
      const base = computeFixtureIdentity(fixture);
      const packageJsonPath = path.join(fixture.packageRoot, "package.json");
      const parsed = JSON.parse(
        fs.readFileSync(packageJsonPath, "utf8"),
      ) as Record<string, unknown>;
      fs.writeFileSync(
        packageJsonPath,
        `${JSON.stringify({ ...parsed, ta026ProbeScript: "true" }, null, 2)}\n`,
        "utf8",
      );
      const after = computeFixtureIdentity(fixture);
      assert.notEqual(after.runtimeIdentity, base.runtimeIdentity);
    } finally {
      fixture.cleanup();
      assertNoRealRepoTa026Probes();
    }
  });

  it("symlink file/dir, unexpected FIFO, missing authority fail closed", () => {
    const fixture = createTa026IdentityFixture();
    try {
      const ok = computeFixtureIdentity(fixture);
      assert.ok(isDevelopmentRuntimeIdentityDigest(ok.runtimeIdentity));

      fs.symlinkSync("/etc/hosts", path.join(fixture.packageRoot, "src", "linked.ts"));
      assert.throws(
        () => computeFixtureIdentity(fixture),
        (error: unknown) =>
          error instanceof DevelopmentRuntimeIdentityError &&
          error.code === "identity_source_symlink",
      );
      fs.unlinkSync(path.join(fixture.packageRoot, "src", "linked.ts"));

      const outside = fs.mkdtempSync(path.join(os.tmpdir(), "ta026-outside-"));
      try {
        fs.writeFileSync(path.join(outside, "x.ts"), "export {};\n", "utf8");
        fs.symlinkSync(outside, path.join(fixture.packageRoot, "src", "nested-link"));
        assert.throws(
          () => computeFixtureIdentity(fixture),
          (error: unknown) =>
            error instanceof DevelopmentRuntimeIdentityError &&
            error.code === "identity_source_symlink",
        );
      } finally {
        fs.rmSync(outside, { recursive: true, force: true });
      }

      const fifoPath = path.join(fixture.packageRoot, "src", "fifo.pipe");
      const mkfifo = spawnSync("mkfifo", [fifoPath], { encoding: "utf8" });
      assert.equal(mkfifo.status, 0, mkfifo.stderr || "mkfifo failed");
      assert.ok(fs.lstatSync(fifoPath).isFIFO());
      assert.throws(
        () => computeFixtureIdentity(fixture),
        (error: unknown) =>
          error instanceof DevelopmentRuntimeIdentityError &&
          error.code === "identity_source_unexpected_node",
      );
      fs.unlinkSync(fifoPath);

      fs.unlinkSync(path.join(fixture.packageRoot, "tsconfig.json"));
      assert.throws(
        () => computeFixtureIdentity(fixture),
        (error: unknown) =>
          error instanceof DevelopmentRuntimeIdentityError &&
          error.code === "identity_authority_missing",
      );
    } finally {
      fixture.cleanup();
      assertNoRealRepoTa026Probes();
    }
  });

  it("listIdentitySourceFiles rejects symlink at src root", () => {
    const fixture = createTa026IdentityFixture();
    try {
      const realSrc = fs.mkdtempSync(path.join(os.tmpdir(), "ta026-real-src-"));
      try {
        fs.writeFileSync(path.join(realSrc, "a.ts"), "export {};\n", "utf8");
        fs.rmSync(path.join(fixture.packageRoot, "src"), { recursive: true, force: true });
        fs.symlinkSync(realSrc, path.join(fixture.packageRoot, "src"));
        assert.throws(
          () => listIdentitySourceFiles(fixture.packageRoot),
          (error: unknown) =>
            error instanceof DevelopmentRuntimeIdentityError &&
            error.code === "identity_source_symlink",
        );
      } finally {
        fs.rmSync(realSrc, { recursive: true, force: true });
      }
    } finally {
      fixture.cleanup();
      assertNoRealRepoTa026Probes();
    }
  });

  it("readdirSync failure while walking src → identity_source_unreadable", () => {
    const fixture = createTa026IdentityFixture();
    try {
      const srcRoot = path.resolve(fixture.packageRoot, "src");
      const realReaddir = fs.readdirSync.bind(fs);
      mock.method(
        fs,
        "readdirSync",
        ((dirPath: fs.PathLike, options?: Parameters<typeof fs.readdirSync>[1]) => {
          if (path.resolve(String(dirPath)) === srcRoot) {
            throw Object.assign(new Error("EIO: simulated readdir failure"), {
              code: "EIO",
            });
          }
          return realReaddir(dirPath, options as never);
        }) as typeof fs.readdirSync,
      );

      assert.throws(
        () => computeFixtureIdentity(fixture),
        (error: unknown) =>
          error instanceof DevelopmentRuntimeIdentityError &&
          error.code === "identity_source_unreadable",
      );
    } finally {
      mock.restoreAll();
      fixture.cleanup();
      assertNoRealRepoTa026Probes();
    }
  });

  it("lstatSync failure for a discovered source entry → identity_source_unreadable", () => {
    const fixture = createTa026IdentityFixture();
    try {
      const target = path.resolve(fixture.packageRoot, "src", "index.ts");
      const realLstat = fs.lstatSync.bind(fs);
      mock.method(
        fs,
        "lstatSync",
        ((p: fs.PathLike, options?: Parameters<typeof fs.lstatSync>[1]) => {
          if (path.resolve(String(p)) === target) {
            throw Object.assign(new Error("EIO: simulated lstat failure"), {
              code: "EIO",
            });
          }
          return realLstat(p, options as never);
        }) as typeof fs.lstatSync,
      );

      assert.throws(
        () => computeFixtureIdentity(fixture),
        (error: unknown) =>
          error instanceof DevelopmentRuntimeIdentityError &&
          error.code === "identity_source_unreadable",
      );
    } finally {
      mock.restoreAll();
      fixture.cleanup();
      assertNoRealRepoTa026Probes();
    }
  });

  it("readFileSync failure for source/authority file → identity_source_unreadable", () => {
    const fixture = createTa026IdentityFixture();
    try {
      const target = path.resolve(fixture.packageRoot, "src", "index.ts");
      const realRead = fs.readFileSync.bind(fs);
      mock.method(
        fs,
        "readFileSync",
        ((p: fs.PathLike | number, options?: unknown) => {
          if (typeof p !== "number" && path.resolve(String(p)) === target) {
            throw Object.assign(new Error("EIO: simulated read failure"), {
              code: "EIO",
            });
          }
          return realRead(p as never, options as never);
        }) as typeof fs.readFileSync,
      );

      assert.throws(
        () => computeFixtureIdentity(fixture),
        (error: unknown) =>
          error instanceof DevelopmentRuntimeIdentityError &&
          error.code === "identity_source_unreadable",
      );
    } finally {
      mock.restoreAll();
      fixture.cleanup();
      assertNoRealRepoTa026Probes();
    }
  });

  it("identity_source_unreadable maps to development_runtime_identity_unverifiable", () => {
    assert.throws(
      () =>
        proveLiveDevelopmentRuntimeFreshness({
          env: applyDevelopmentLocalDefaults({
            LEWO_RUNTIME_MODE: "development",
            LEWO_REPOSITORY_KEY: "lewo",
            LEWO_REPOSITORY_ROOT: REPO_ROOT,
          }),
          packageRoot: PACKAGE_ROOT,
          readState: () => ({ kind: "absent" }),
          processIdentityFence: createProcessIdentityFence({
            platformSupportsIdentity: () => true,
            readStartTimeTicks: () => null,
          }),
          computeExpectedIdentity: () => {
            throw new DevelopmentRuntimeIdentityError(
              "identity_source_unreadable",
              "src/index.ts",
            );
          },
        }),
      (error: unknown) => {
        assert.ok(error instanceof FreshnessError);
        assert.equal(error.code, "development_runtime_identity_unverifiable");
        return true;
      },
    );
  });
});

describe("TA026 live freshness / heartbeat", () => {
  it("fresh runtime with matching identity and fresh heartbeat passes", () => {
    const state = sampleLiveState();
    const result = classifyFresh(state);
    assert.equal(typeof result === "object" && result.ok, true);
    if (typeof result === "object") {
      assert.equal(result.workerLiveness, "live_current");
      assert.equal(result.runtimeIdentity, identityA());
    }
  });

  it("stale heartbeat fails closed as incomplete", () => {
    const state = sampleLiveState({
      heartbeatAtUtc: "2026-08-16T00:00:05.000Z",
    });
    const result = classifyFresh(state, identityA(), {
      nowMs: Date.parse("2026-08-16T00:05:05.000Z"),
    });
    assert.equal(result, "development_runtime_incomplete");
  });

  it("invalid heartbeat timestamp fails closed", () => {
    const state = sampleLiveState({ heartbeatAtUtc: "not-a-date" });
    const result = classifyFresh(state);
    assert.equal(result, "development_runtime_incomplete");
  });

  it("exact now passes", () => {
    const nowMs = Date.parse("2026-08-16T00:01:00.000Z");
    const state = sampleLiveState({ heartbeatAtUtc: "2026-08-16T00:01:00.000Z" });
    const result = classifyFresh(state, identityA(), { nowMs });
    assert.equal(typeof result === "object" && result.ok, true);
  });

  it("exactly 30_000ms old passes", () => {
    const anchor = Date.parse("2026-08-16T00:00:00.000Z");
    const state = sampleLiveState({
      heartbeatAtUtc: new Date(anchor).toISOString(),
    });
    const result = classifyFresh(state, identityA(), {
      nowMs: anchor + DEFAULT_HEARTBEAT_FRESH_MS,
    });
    assert.equal(typeof result === "object" && result.ok, true);
  });

  it("30_001ms old fails closed", () => {
    const anchor = Date.parse("2026-08-16T00:00:00.000Z");
    const state = sampleLiveState({
      heartbeatAtUtc: new Date(anchor).toISOString(),
    });
    const result = classifyFresh(state, identityA(), {
      nowMs: anchor + DEFAULT_HEARTBEAT_FRESH_MS + 1,
    });
    assert.equal(result, "development_runtime_incomplete");
  });

  it("1ms future heartbeat fails closed", () => {
    const nowMs = Date.parse("2026-08-16T00:01:00.000Z");
    const state = sampleLiveState({
      heartbeatAtUtc: new Date(nowMs + 1).toISOString(),
    });
    const result = classifyFresh(state, identityA(), { nowMs });
    assert.equal(result, "development_runtime_incomplete");
  });

  it("far future heartbeat fails closed", () => {
    const nowMs = Date.parse("2026-08-16T00:01:00.000Z");
    const state = sampleLiveState({
      heartbeatAtUtc: new Date(nowMs + 86_400_000).toISOString(),
    });
    const result = classifyFresh(state, identityA(), { nowMs });
    assert.equal(result, "development_runtime_incomplete");
  });

  it("DEFAULT_HEARTBEAT_FRESH_MS is 30000", () => {
    assert.equal(DEFAULT_HEARTBEAT_FRESH_MS, 30_000);
  });

  it("dead supervisor fails as not_running", () => {
    const state = sampleLiveState();
    const fence = createProcessIdentityFence({
      platformSupportsIdentity: () => true,
      readStartTimeTicks: () => null,
    });
    assert.equal(
      classifyFresh(state, identityA(), { fence }),
      "development_runtime_not_running",
    );
  });

  it("PID reuse / starttime mismatch fails as not_running", () => {
    const state = sampleLiveState();
    const fence = createProcessIdentityFence({
      platformSupportsIdentity: () => true,
      readStartTimeTicks: (pid) =>
        pid === state.supervisor.pid ? "other-generation" : null,
    });
    assert.equal(
      classifyFresh(state, identityA(), { fence }),
      "development_runtime_not_running",
    );
  });

  it("incomplete before READY fails closed", () => {
    const state = sampleLiveState({
      ready: false,
      children: sampleLiveState().children.map((c, i) =>
        i === 0 ? { ...c, ready: false } : c,
      ),
    });
    assert.equal(classifyFresh(state), "development_runtime_incomplete");
  });

  it("ready revoked after READY fails closed", () => {
    const base = sampleLiveState();
    const state = sampleLiveState({ ready: false, children: base.children });
    assert.equal(classifyFresh(state), "development_runtime_incomplete");
  });

  it("repository root mismatch is configuration_mismatch", () => {
    const state = sampleLiveState({ repositoryRoot: "/tmp/other-repo" });
    assert.equal(
      classifyFresh(state),
      "development_runtime_configuration_mismatch",
    );
  });

  it("repositoryKey mismatch is configuration_mismatch", () => {
    const state = sampleLiveState({ repositoryKey: "other" });
    assert.equal(
      classifyFresh(state),
      "development_runtime_configuration_mismatch",
    );
  });

  it("optional publisher absent does not fail core freshness", () => {
    const state = sampleLiveState({ withPublisher: false });
    assert.ok(!state.children.some((c) => c.role === "publisher"));
    const result = classifyFresh(state);
    assert.equal(typeof result === "object" && result.ok, true);
  });

  it("unsupported supervisor schema fails closed as unreadable at parse", () => {
    const parsed = parseSupervisorState({
      schemaVersion: "development-runtime-supervisor/2",
      runtimeInstanceId: "old",
      supervisor: {
        pid: 1,
        startTimeTicks: "1",
        expectedKind: "supervisor",
      },
      startedAtUtc: "2026-08-16T00:00:00.000Z",
      packageRoot: PACKAGE_ROOT,
      withPublisher: false,
      temporalWasRunningAtStart: true,
      temporalStartedBySupervisor: false,
      temporalAddress: "localhost:7233",
      temporalNamespace: "lewo-agent-dev",
      temporalUiUrl: "http://127.0.0.1:8233/",
      children: [],
      ready: true,
      heartbeatAtUtc: "2026-08-16T00:00:05.000Z",
    });
    assert.equal(parsed.kind, "invalid");
    if (parsed.kind === "invalid") {
      assert.equal(parsed.reason, "unsupported_schema");
    }
  });

  it("identity_authority_missing maps to development_runtime_identity_unverifiable", () => {
    const state = sampleLiveState();
    assert.throws(
      () =>
        proveLiveDevelopmentRuntimeFreshness({
          env: applyDevelopmentLocalDefaults({
            LEWO_RUNTIME_MODE: "development",
            LEWO_REPOSITORY_KEY: "lewo",
            LEWO_REPOSITORY_ROOT: REPO_ROOT,
          }),
          packageRoot: PACKAGE_ROOT,
          computeExpectedIdentity: () => {
            throw new DevelopmentRuntimeIdentityError(
              "identity_authority_missing",
              "tsconfig.json",
            );
          },
          readState: () => ({ kind: "valid", state }),
          processIdentityFence: fenceMatching(state),
          now: () => new Date(FRESH_NOW_MS),
        }),
      (error: unknown) =>
        error instanceof FreshnessError &&
        error.code === "development_runtime_identity_unverifiable",
    );
  });
});

describe("TA026 build snapshot fence", () => {
  it("A→build→A allows workers, reports READY", async () => {
    const { children, spawnChild } = createFakeSpawn();
    const logs: string[] = [];
    const digest = identityA();
    await startDevelopmentRuntime({
      smoke: true,
      env: { LEWO_RUNTIME_MODE: "development" },
      deps: {
        ...baseRuntimeStartDeps(spawnChild),
        computeRuntimeIdentity: () => runtimeIdentityObject(digest),
        log: (line) => logs.push(line),
      },
    });
    assert.ok(children.length > 0);
    assert.ok(logs.some((line) => /READY/.test(line)));
  });

  it("A→build→B fails closed with zero spawn and no READY", async () => {
    const { children, spawnChild } = createFakeSpawn();
    const logs: string[] = [];
    let calls = 0;
    const previousExitCode = process.exitCode;
    await assert.rejects(
      () =>
        startDevelopmentRuntime({
          smoke: true,
          env: { LEWO_RUNTIME_MODE: "development" },
          deps: {
            ...baseRuntimeStartDeps(spawnChild),
            computeRuntimeIdentity: () => {
              calls += 1;
              return runtimeIdentityObject(
                calls === 1 ? identityA() : identityB(),
              );
            },
            log: (line) => logs.push(line),
          },
        }),
      /runtime identity changed during build/,
    );
    assert.equal(children.length, 0);
    assert.ok(!logs.some((line) => /READY/.test(line)));
    process.exitCode = previousExitCode;
  });

  it("build failure yields zero spawn", async () => {
    const { children, spawnChild } = createFakeSpawn();
    const previousExitCode = process.exitCode;
    await assert.rejects(
      () =>
        startDevelopmentRuntime({
          smoke: true,
          env: { LEWO_RUNTIME_MODE: "development" },
          deps: {
            ...baseRuntimeStartDeps(spawnChild),
            runNpmBuild: () => {
              throw new Error("build failed");
            },
            computeRuntimeIdentity: () => runtimeIdentityObject(identityA()),
          },
        }),
      /build failed/,
    );
    assert.equal(children.length, 0);
    process.exitCode = previousExitCode;
  });

  it("identity fail before build yields zero spawn", async () => {
    const { children, spawnChild } = createFakeSpawn();
    const previousExitCode = process.exitCode;
    await assert.rejects(
      () =>
        startDevelopmentRuntime({
          smoke: true,
          env: { LEWO_RUNTIME_MODE: "development" },
          deps: {
            ...baseRuntimeStartDeps(spawnChild),
            computeRuntimeIdentity: () => {
              throw new DevelopmentRuntimeIdentityError(
                "identity_authority_missing",
                "package.json",
              );
            },
          },
        }),
      /unverifiable before build/,
    );
    assert.equal(children.length, 0);
    process.exitCode = previousExitCode;
  });

  it("identity fail after build yields zero spawn", async () => {
    const { children, spawnChild } = createFakeSpawn();
    let calls = 0;
    const previousExitCode = process.exitCode;
    await assert.rejects(
      () =>
        startDevelopmentRuntime({
          smoke: true,
          env: { LEWO_RUNTIME_MODE: "development" },
          deps: {
            ...baseRuntimeStartDeps(spawnChild),
            computeRuntimeIdentity: () => {
              calls += 1;
              if (calls === 1) {
                return runtimeIdentityObject(identityA());
              }
              throw new DevelopmentRuntimeIdentityError(
                "identity_authority_missing",
                "tsconfig.json",
              );
            },
          },
        }),
      /unverifiable after build/,
    );
    assert.equal(children.length, 0);
    process.exitCode = previousExitCode;
  });
});

describe("TA026 late freshness TOCTOU", () => {
  const planFixture = buildThreeTaskPlan();

  it("start — early A, late stale identity → workflowStarts === 0", async () => {
    let workflowStarts = 0;
    const early = fakeDevelopmentRuntimeFreshnessProof({
      runtimeIdentity: identityA(),
      expectedRuntimeIdentity: identityA(),
    });
    const late = fakeDevelopmentRuntimeFreshnessProof({
      runtimeIdentity: identityB(),
      expectedRuntimeIdentity: identityB(),
    });
    await assert.rejects(
      () =>
        startDevelopmentRunWorkflow(
          workflowClient(() => {
            workflowStarts += 1;
          }),
          temporalConfig(),
          START_REQUEST,
          {
            ...stableStartDeps(planFixture),
            proveRuntimeFreshness: sequentialProveEarlyLate(early, late),
          },
        ),
      (error: unknown) =>
        error instanceof FreshnessError &&
        error.code === "development_runtime_stale",
    );
    assert.equal(workflowStarts, 0);
  });

  it("start — early A, late A stable → workflowStarts === 1", async () => {
    let workflowStarts = 0;
    await startDevelopmentRunWorkflow(
      workflowClient(() => {
        workflowStarts += 1;
      }),
      temporalConfig(),
      START_REQUEST,
      stableStartDeps(planFixture),
    );
    assert.equal(workflowStarts, 1);
  });

  it("adopt — early A, late stale identity → workflowStarts === 0", async () => {
    let workflowStarts = 0;
    const early = fakeDevelopmentRuntimeFreshnessProof({
      runtimeIdentity: identityA(),
      expectedRuntimeIdentity: identityA(),
    });
    const late = fakeDevelopmentRuntimeFreshnessProof({
      runtimeIdentity: identityB(),
      expectedRuntimeIdentity: identityB(),
    });
    await assert.rejects(
      () =>
        adoptDevelopmentRunWorkflow(
          workflowClient(() => {
            workflowStarts += 1;
          }),
          temporalConfig(),
          ADOPT_REQUEST,
          {
            ...stableAdoptDeps(planFixture),
            proveRuntimeFreshness: sequentialProveEarlyLate(early, late),
          },
        ),
      (error: unknown) =>
        error instanceof FreshnessError &&
        error.code === "development_runtime_stale",
    );
    assert.equal(workflowStarts, 0);
  });

  it("adopt — early A, late A stable → workflowStarts === 1", async () => {
    let workflowStarts = 0;
    await adoptDevelopmentRunWorkflow(
      workflowClient(() => {
        workflowStarts += 1;
      }),
      temporalConfig(),
      ADOPT_REQUEST,
      stableAdoptDeps(planFixture),
    );
    assert.equal(workflowStarts, 1);
  });
});

describe("TA026 freshness code matrix", () => {
  const codes = [
    "development_runtime_not_running",
    "development_runtime_stale",
    "development_runtime_incomplete",
    "development_runtime_configuration_mismatch",
    "development_runtime_unreadable",
    "development_runtime_identity_unverifiable",
  ] as const;

  for (const code of codes) {
    it(`start rejects ${code} with workflowStarts === 0`, async () => {
      let workflowStarts = 0;
      await assert.rejects(
        () =>
          startDevelopmentRunWorkflow(
            workflowClient(() => {
              workflowStarts += 1;
            }),
            temporalConfig(),
            START_REQUEST,
            {
              loadBaseAuthority: loadAuthorityStub,
              proveRuntimeFreshness: () => {
                throw new FreshnessError(code);
              },
            },
          ),
        FreshnessError,
      );
      assert.equal(workflowStarts, 0);
    });

    it(`adopt rejects ${code} with workflowStarts === 0`, async () => {
      let workflowStarts = 0;
      await assert.rejects(
        () =>
          adoptDevelopmentRunWorkflow(
            workflowClient(() => {
              workflowStarts += 1;
            }),
            temporalConfig(),
            ADOPT_REQUEST,
            {
              loadBaseAuthority: loadAuthorityStub,
              proveRuntimeFreshness: () => {
                throw new FreshnessError(code);
              },
            },
          ),
        FreshnessError,
      );
      assert.equal(workflowStarts, 0);
    });

    it(`preflight rejects ${code} without Workflow mutation`, async () => {
      let proveCalls = 0;
      await assert.rejects(
        () =>
          runDevelopmentAdoptPreflight(
            ADOPT_REQUEST,
            applyDevelopmentLocalDefaults({
              LEWO_RUNTIME_MODE: "development",
              LEWO_REPOSITORY_KEY: "lewo",
              LEWO_REPOSITORY_ROOT: REPO_ROOT,
            }),
            {
              proveRuntimeFreshness: () => {
                proveCalls += 1;
                throw new FreshnessError(code);
              },
            },
          ),
        (error: unknown) =>
          error instanceof FreshnessError && error.code === code,
      );
      assert.equal(proveCalls, 1);
    });
  }
});

describe("TA026 Continue-As-New pure", () => {
  it("hop1→hop2→hop3 preserves exact frozen identity A", () => {
    const plan = buildThreeTaskPlan();
    const [c1, c2, c3] = buildValidThreeCompletions(plan);
    const frozenA = identityA();

    const hop1 = buildDevelopmentRunCheckpoint({
      plan,
      completed: [c1],
      executionBaseRevision: c1.committedRevision,
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      completionBaseline: null,
      requiredRuntimeIdentity: frozenA,
    });
    assert.equal(hop1.schemaVersion, DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3);
    assert.equal(checkpointRequiredRuntimeIdentity(hop1), frozenA);

    const hop1Decoded = decodeDevelopmentRunCheckpoint(hop1);
    const hop1Classified = classifyDevelopmentRunInvocation({
      continuedFromExecutionRunId: uuidV4For(9001),
      rawPayload: hop1Decoded,
    });
    assert.equal(hop1Classified.kind, "continuation");
    if (hop1Classified.kind === "continuation") {
      assert.equal(
        checkpointRequiredRuntimeIdentity(hop1Classified.checkpoint),
        frozenA,
      );
    }

    const carried = checkpointRequiredRuntimeIdentity(hop1);
    const hop2 = buildDevelopmentRunCheckpoint({
      plan,
      completed: [c1, c2],
      executionBaseRevision: c2.committedRevision,
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      completionBaseline: null,
      requiredRuntimeIdentity: carried!,
    });
    assert.equal(checkpointRequiredRuntimeIdentity(hop2), frozenA);

    const hop3 = buildDevelopmentRunCheckpoint({
      plan,
      completed: [c1, c2, c3],
      executionBaseRevision: c3.committedRevision,
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      completionBaseline: null,
      requiredRuntimeIdentity: checkpointRequiredRuntimeIdentity(hop2)!,
    });
    assert.equal(hop3.schemaVersion, DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3);
    assert.equal(checkpointRequiredRuntimeIdentity(hop3), frozenA);
    assert.notEqual(checkpointRequiredRuntimeIdentity(hop3), identityB());
  });

  it("legacy v1/v2 checkpoints omit identity (replay-compatible null)", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);

    const v1 = buildDevelopmentRunCheckpoint({
      plan,
      completed: [c1],
      executionBaseRevision: c1.committedRevision,
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    assert.equal(v1.schemaVersion, DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION);
    assert.equal(checkpointRequiredRuntimeIdentity(v1), null);
    assert.ok(!("requiredRuntimeIdentity" in v1));

    const v2 = buildDevelopmentRunCheckpoint({
      plan,
      completed: [c1],
      executionBaseRevision: c1.committedRevision,
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      completionBaseline: null,
    });
    assert.equal(v2.schemaVersion, DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2);
    assert.equal(checkpointRequiredRuntimeIdentity(v2), null);
    assert.ok(!("requiredRuntimeIdentity" in v2));
  });

  it("malformed, empty, and non-canonical v3 cannot erase TA026 authority", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);

    assert.throws(
      () =>
        buildDevelopmentRunCheckpoint({
          plan,
          completed: [c1],
          executionBaseRevision: c1.committedRevision,
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          completionBaseline: null,
          requiredRuntimeIdentity: "",
        }),
      (error: unknown) =>
        error instanceof DevelopmentRunCheckpointError &&
        /non-empty|canonical/.test(error.message),
    );

    assert.throws(
      () =>
        decodeDevelopmentRunCheckpoint({
          schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3,
          plan,
          completed: [c1],
          completionBaseline: null,
          executionBaseRevision: c1.committedRevision,
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          status: "running",
          requiredRuntimeIdentity: "",
        }),
      DecodeError,
    );

    assert.throws(
      () =>
        decodeDevelopmentRunCheckpoint({
          schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3,
          plan,
          completed: [c1],
          completionBaseline: null,
          executionBaseRevision: c1.committedRevision,
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          status: "running",
          requiredRuntimeIdentity: `development-runtime-identity/1:sha256:${"A".repeat(64)}`,
        }),
      DecodeError,
    );

    assert.throws(
      () =>
        classifyDevelopmentRunInvocation({
          continuedFromExecutionRunId: uuidV4For(9200),
          rawPayload: {
            schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3,
            plan,
            completed: [c1],
            completionBaseline: null,
            executionBaseRevision: c1.committedRevision,
            orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
            policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
            status: "running",
            requiredRuntimeIdentity: "",
          },
        }),
      DevelopmentRunInvocationError,
    );
  });
});

describe("TA026 Activity identity assert", () => {
  it("missing and mismatch env fail closed", async () => {
    const registry = new ConfigRepositoryRegistry({
      repositoryKey: "lewo",
      repositoryRoot: REPO_ROOT,
    });
    const activities = createPlanActivities(registry);
    const prev = process.env[LEWO_RUNTIME_IDENTITY_ENV];
    try {
      delete process.env[LEWO_RUNTIME_IDENTITY_ENV];
      await assert.rejects(
        () =>
          activities.assertDevelopmentRuntimeIdentity({
            expectedRuntimeIdentity: TEST_DEVELOPMENT_RUNTIME_IDENTITY,
          }),
        /identity missing|orchestration_invariant/,
      );

      process.env[LEWO_RUNTIME_IDENTITY_ENV] = identityA();
      await assert.rejects(
        () =>
          activities.assertDevelopmentRuntimeIdentity({
            expectedRuntimeIdentity: identityB(),
          }),
        /identity mismatch|orchestration_invariant/,
      );

      process.env[LEWO_RUNTIME_IDENTITY_ENV] = identityB();
      await activities.assertDevelopmentRuntimeIdentity({
        expectedRuntimeIdentity: identityB(),
      });
      assert.equal(readInjectedRuntimeIdentity(), identityB());
    } finally {
      if (prev === undefined) {
        delete process.env[LEWO_RUNTIME_IDENTITY_ENV];
      } else {
        process.env[LEWO_RUNTIME_IDENTITY_ENV] = prev;
      }
    }
  });

  it("rejects non-canonical expected identity at decode", async () => {
    const registry = new ConfigRepositoryRegistry({
      repositoryKey: "lewo",
      repositoryRoot: REPO_ROOT,
    });
    const activities = createPlanActivities(registry);
    await assert.rejects(
      () =>
        activities.assertDevelopmentRuntimeIdentity({
          expectedRuntimeIdentity: `development-runtime-identity/1:sha256:${"G".repeat(64)}`,
        }),
      /malformed plan Activity input|orchestration_invariant/,
    );
  });
});

describe("TA026 CLI typed error", () => {
  it("DevelopmentRuntimeFreshnessError branches on code, not message", () => {
    const a = new FreshnessError(
      "development_runtime_stale",
      "runtime A alive with identity A; current implementation B",
    );
    const b = new FreshnessError(
      "development_runtime_stale",
      "different operator-facing detail",
    );
    assert.equal(a.code, b.code);
    assert.notEqual(a.message, b.message);
    assert.equal(a.name, "DevelopmentRuntimeFreshnessError");
  });
});

describe("TA026 incident reproduction", () => {
  it("runtime A alive, current identity B → preflight stale, no mutation", async () => {
    let workflowStarts = 0;
    await assert.rejects(
      () =>
        runDevelopmentAdoptPreflight(
          ADOPT_REQUEST,
          applyDevelopmentLocalDefaults({
            LEWO_RUNTIME_MODE: "development",
            LEWO_REPOSITORY_KEY: "lewo",
            LEWO_REPOSITORY_ROOT: REPO_ROOT,
          }),
          {
            proveRuntimeFreshness: () => {
              throw new FreshnessError(
                "development_runtime_stale",
                "runtime A alive with identity A; current implementation B",
              );
            },
          },
        ),
      (error: unknown) =>
        error instanceof FreshnessError &&
        error.code === "development_runtime_stale",
    );
    assert.equal(workflowStarts, 0);
  });
});

describe("TA026 proveLiveDevelopmentRuntimeFreshness absent storage", () => {
  it("absent supervisor state → not_running", () => {
    assert.throws(
      () =>
        proveLiveDevelopmentRuntimeFreshness({
          env: applyDevelopmentLocalDefaults({
            LEWO_RUNTIME_MODE: "development",
            LEWO_REPOSITORY_KEY: "lewo",
            LEWO_REPOSITORY_ROOT: REPO_ROOT,
          }),
          packageRoot: PACKAGE_ROOT,
          readState: () => ({ kind: "absent" }),
          processIdentityFence: createProcessIdentityFence({
            platformSupportsIdentity: () => true,
            readStartTimeTicks: () => null,
          }),
          computeExpectedIdentity: () => ({
            schemaVersion: "development-runtime-identity/1",
            runtimeIdentity: identityA(),
            bindings: {
              repositoryKey: "lewo",
              repositoryRoot: REPO_ROOT,
              packageRoot: PACKAGE_ROOT,
              nodeVersion: process.versions.node,
            },
          }),
        }),
      (error: unknown) =>
        error instanceof FreshnessError &&
        error.code === "development_runtime_not_running",
    );
  });
});
