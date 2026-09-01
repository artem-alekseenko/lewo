/**
 * TA028 — Phase-Bounded Campaign Execution & Stop Policy
 *
 * Pure/decode/bind coverage. Temporal child-start counts live in
 * ta028-development-run.integration.test.ts.
 */

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import {
  parseDevelopmentPauseCliArgv,
  parseDevelopmentResumeCliArgv,
} from "../src/client/development-run-cli.js";
import {
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3,
} from "../src/contracts/development-run.js";
import { brandDevelopmentRuntimeIdentityDigest } from "../src/contracts/development-runtime-identity.js";
import {
  SUPPORTED_AGENT_POLICY_VERSION,
  SUPPORTED_ORCHESTRATION_POLICY_VERSION,
} from "../src/contracts/enums.js";
import {
  decodeDevelopmentRunCheckpoint,
  decodeDevelopmentRunInput,
  decodeDevelopmentRunStatus,
  decodeTrustedPlanSnapshot,
} from "../src/decode/development-run.js";
import { DecodeError } from "../src/decode/errors.js";
import { brandTaskDefinitionDigest } from "../src/decode/digests.js";
import {
  TASK_PLAN_SCHEMA_VERSION,
  TASK_PLAN_SCHEMA_VERSION_V2,
  assertTrustedPlanSnapshotIntegrity,
  bindTrustedPlan,
  canonicalizeTrustedPlanSnapshotBody,
  computePlanDigest,
  digestTrustedPlanSnapshotBody,
  isPlanAuthorityError,
  parseSpeckitTasksMarkdown,
  resolveTrustedTaskDefinition,
  selectEligibleTask,
  type TrustedPlanSnapshot,
  type TrustedPlanTask,
} from "../src/plan/index.js";
import {
  inspectTrustedPhaseKey,
  parseSpeckitPhaseHeadingLine,
  trustedPlanHasPhaseAuthority,
} from "../src/plan/phase.js";
import { ConfigRepositoryRegistry } from "../src/workspace/repository-registry.js";
import {
  buildDevelopmentRunCheckpoint,
} from "../src/pure/development-run-checkpoint.js";
import {
  CampaignContinuationPolicyError,
  evaluateCampaignContinuationPolicy,
} from "../src/pure/development-run-continuation-policy.js";
import { buildCommitWorkflowId } from "../src/pure/commit-workflow-id.js";
import { buildWorkflowId } from "../src/pure/workflow-id.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";

const REPO_KEY = "ta028-demo";
const PLAN_LOCATOR = "specs/demo/tasks.md";
const PRODUCT_REPO_KEY = "lewo";
const PRODUCT_PLAN_LOCATOR =
  "specs/001-language-profile-onboarding/tasks.generated.md";

function hexFromIndex(index: number, length: number): string {
  const seed = Math.abs(Math.trunc(index)).toString(16);
  const repeated = seed.repeat(Math.ceil(length / seed.length));
  return repeated.slice(0, length).padStart(length, "0");
}

function defDigestFor(index: number) {
  return brandTaskDefinitionDigest(`sha256:${hexFromIndex(index, 64)}`);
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

function identityA() {
  return brandDevelopmentRuntimeIdentityDigest(
    `development-runtime-identity/1:sha256:${"a".repeat(64)}`,
  );
}

function buildTask(
  taskKey: string,
  ordinal: number,
  phaseKey: string | undefined,
  dependsOn: readonly string[] = [],
  digestIndex = ordinal + 1,
): TrustedPlanTask {
  const task: TrustedPlanTask = {
    taskKey,
    definitionDigest: defDigestFor(digestIndex),
    dependsOn,
    ordinal,
    ...(phaseKey !== undefined ? { phaseKey } : {}),
  };
  return task;
}

function buildPlan(tasks: readonly TrustedPlanTask[]): TrustedPlanSnapshot {
  const sourceRepositoryKey = REPO_KEY;
  const planSourceRevision = treeRevisionFor(1);
  const sourcePlanLocator = PLAN_LOCATOR;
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

function buildCompletion(
  plan: TrustedPlanSnapshot,
  task: TrustedPlanTask,
  runSeed: number,
) {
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

function runGit(cwd: string, args: string[]): string {
  const result = spawnSync("git", args, { cwd, encoding: "utf8" });
  if (result.status !== 0) {
    throw new Error(
      `git ${args.join(" ")} failed: ${result.stderr || result.stdout}`,
    );
  }
  return (result.stdout ?? "").trim();
}

function makePlanRepo(markdown: string): {
  repoRoot: string;
  revision: string;
  resolveRoot: (key: string) => string;
} {
  const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta028-"));
  runGit(repoRoot, ["init"]);
  runGit(repoRoot, ["config", "user.email", "ta028@example.test"]);
  runGit(repoRoot, ["config", "user.name", "TA028"]);
  runGit(repoRoot, ["checkout", "-b", "main"]);
  const abs = path.join(repoRoot, PLAN_LOCATOR);
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  fs.writeFileSync(abs, markdown);
  runGit(repoRoot, ["add", "-A"]);
  runGit(repoRoot, ["commit", "-m", "plan"]);
  const revision = runGit(repoRoot, ["rev-parse", "HEAD"]);
  const registry = new ConfigRepositoryRegistry({
    repositoryKey: REPO_KEY,
    repositoryRoot: repoRoot,
  });
  return {
    repoRoot,
    revision,
    resolveRoot: (key) => registry.resolve(key),
  };
}

const TWO_PHASE_PLAN = `# Tasks

## Phase 1: First

- [ ] T001 First (depends: none)
- [ ] T002 Second (depends: T001)

## Phase 2: Second

- [ ] T003 Third (depends: T002)
`;

describe("TA028 phase extraction / exact decode", () => {
  it("1/2. extracts phase-{n} from ## Phase N: Title and exact-decodes", () => {
    const parsed = parseSpeckitTasksMarkdown(TWO_PHASE_PLAN);
    assert.equal(parsed.tasks[0]!.phaseKey, "phase-1");
    assert.equal(parsed.tasks[1]!.phaseKey, "phase-1");
    assert.equal(parsed.tasks[2]!.phaseKey, "phase-2");
    assert.equal(inspectTrustedPhaseKey("phase-12"), "phase-12");
    assert.equal(inspectTrustedPhaseKey("phase-0"), null);
    assert.equal(inspectTrustedPhaseKey("phase-01"), null);
    assert.equal(inspectTrustedPhaseKey("Phase-1"), null);
    assert.equal(inspectTrustedPhaseKey("phase/1"), null);
    assert.equal(inspectTrustedPhaseKey("phase:1"), null);
    assert.equal(parseSpeckitPhaseHeadingLine("## Phase 12: LanguageSet"), "phase-12");
    assert.equal(parseSpeckitPhaseHeadingLine("### Phase dependencies"), null);
  });

  it("5. missing phase membership fails closed", () => {
    assert.throws(
      () =>
        parseSpeckitTasksMarkdown(
          `# Tasks\n- [ ] T001 Outside any phase (depends: none)\n`,
        ),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "missing_phase_membership",
    );
  });

  it("6. duplicate/ambiguous phase identity fails closed", () => {
    assert.throws(
      () =>
        parseSpeckitTasksMarkdown(`# Tasks
## Phase 1: Alpha
- [ ] T001 One (depends: none)
## Phase 1: Beta
- [ ] T002 Two (depends: none)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "ambiguous_phase_membership",
    );
  });

  it("7. malformed phase identity fails closed", () => {
    for (const heading of [
      "## Phase 1",
      "## Phase 01: Title",
      "## Phase 0: Title",
      "## Phase : Title",
      "## Phase 1:",
      "## phase 1: Title",
      "## PHASE 2: Title",
      "## pHaSe 2: Title",
    ]) {
      assert.throws(
        () =>
          parseSpeckitTasksMarkdown(
            `# Tasks\n${heading}\n- [ ] T001 Task (depends: none)\n`,
          ),
        (err: unknown) =>
          isPlanAuthorityError(err) && err.code === "malformed_phase_identity",
        `expected malformed for ${JSON.stringify(heading)}`,
      );
    }
  });

  it("29. non-phase H2 terminates active phase", () => {
    assert.throws(
      () =>
        parseSpeckitTasksMarkdown(`# Tasks
## Phase 1: First
- [ ] T001 First (depends: none)
## Appendix
- [ ] T002 After appendix (depends: T001)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "missing_phase_membership",
    );
  });

  it("30. H1 terminates active phase", () => {
    assert.throws(
      () =>
        parseSpeckitTasksMarkdown(`# Tasks
## Phase 1: First
- [ ] T001 First (depends: none)
# Other top-level section
- [ ] T002 After H1 (depends: T001)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "missing_phase_membership",
    );
  });

  it("31. H3 does not terminate active phase", () => {
    const parsed = parseSpeckitTasksMarkdown(`# Tasks
## Phase 1: First
### API
- [ ] T001 First (depends: none)
### Persistence
- [ ] T002 Second (depends: T001)
`);
    assert.equal(parsed.tasks[0]!.phaseKey, "phase-1");
    assert.equal(parsed.tasks[1]!.phaseKey, "phase-1");
  });

  it("32. H4/H5/H6 do not terminate active phase", () => {
    const parsed = parseSpeckitTasksMarkdown(`# Tasks
## Phase 1: First
#### Deep
- [ ] T001 First (depends: none)
##### Deeper
- [ ] T002 Second (depends: T001)
###### Deepest
- [ ] T003 Third (depends: T002)
`);
    assert.equal(parsed.tasks[0]!.phaseKey, "phase-1");
    assert.equal(parsed.tasks[1]!.phaseKey, "phase-1");
    assert.equal(parsed.tasks[2]!.phaseKey, "phase-1");
  });

  it("33. uppercase PHASE candidate fails malformed_phase_identity", () => {
    assert.throws(
      () =>
        parseSpeckitTasksMarkdown(`# Tasks
## PHASE 2: Bad casing
- [ ] T001 Task (depends: none)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "malformed_phase_identity",
    );
  });

  it("34. mixed-case pHaSe candidate fails malformed_phase_identity", () => {
    assert.throws(
      () =>
        parseSpeckitTasksMarkdown(`# Tasks
## pHaSe 2: Title
- [ ] T001 Task (depends: none)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "malformed_phase_identity",
    );
  });

  it("35. malformed phase candidate after a valid phase cannot inherit prior phase", () => {
    assert.throws(
      () =>
        parseSpeckitTasksMarkdown(`# Tasks
## Phase 1: First
- [ ] T001 First (depends: none)
## PHASE 2: Broken
- [ ] T002 Second (depends: T001)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "malformed_phase_identity",
    );
  });

  it("36. ordinary H2 mentioning phase is not phase authority", () => {
    assert.throws(
      () =>
        parseSpeckitTasksMarkdown(`# Tasks
## Phase 1: First
- [ ] T001 First (depends: none)
## Notes about this phase of work
- [ ] T002 After notes (depends: T001)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "missing_phase_membership",
    );
    assert.equal(
      parseSpeckitPhaseHeadingLine("## Notes about this phase of work"),
      null,
    );
  });

  it("37. tasks before the first valid Phase fail missing_phase_membership", () => {
    assert.throws(
      () =>
        parseSpeckitTasksMarkdown(`# Tasks
## Format: checklist
- [ ] T001 Before any phase (depends: none)
## Phase 1: First
- [ ] T002 Inside (depends: T001)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "missing_phase_membership",
    );
  });
});

describe("TA028 plan canonicalization / digest", () => {
  it("3/4. phaseKey is in v2 canonicalization and changing it changes planDigest", () => {
    const { revision, resolveRoot } = makePlanRepo(TWO_PHASE_PLAN);
    const plan = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );
    assert.equal(trustedPlanHasPhaseAuthority(plan.tasks), true);
    const canonical = canonicalizeTrustedPlanSnapshotBody(plan);
    assert.match(canonical, /task-plan\/v2/);
    assert.match(canonical, /"phaseKey":"phase-1"/);
    assert.doesNotThrow(() => assertTrustedPlanSnapshotIntegrity(plan));
    assert.equal(decodeTrustedPlanSnapshot(plan).planDigest, plan.planDigest);

    const moved: TrustedPlanTask[] = plan.tasks.map((t, i) =>
      i === 1 ? { ...t, phaseKey: "phase-2" } : t,
    );
    const movedDigest = computePlanDigest({
      sourceRepositoryKey: plan.sourceRepositoryKey,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
      tasks: moved,
    });
    assert.notEqual(movedDigest, plan.planDigest);

    const renamedPhase: TrustedPlanTask[] = plan.tasks.map((t) =>
      t.phaseKey === "phase-1" ? { ...t, phaseKey: "phase-9" } : t,
    );
    const renamedDigest = computePlanDigest({
      sourceRepositoryKey: plan.sourceRepositoryKey,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
      tasks: renamedPhase,
    });
    assert.notEqual(renamedDigest, plan.planDigest);
  });

  it("A. tampered phaseKey after snapshot construction fails integrity", () => {
    const plan = buildPlan([
      buildTask("t001", 0, "phase-1"),
      buildTask("t002", 1, "phase-1", ["t001"]),
    ]);
    const tampered = {
      ...plan,
      tasks: plan.tasks.map((t, i) =>
        i === 0 ? { ...t, phaseKey: "phase-9" } : t,
      ),
    };
    assert.throws(
      () => assertTrustedPlanSnapshotIntegrity(tampered),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_digest_mismatch",
    );
  });

  it("B. missing phase on one TA028-native task fails closed", () => {
    const withPhase = buildTask("t001", 0, "phase-1");
    const without = buildTask("t002", 1, undefined, ["t001"]);
    assert.throws(
      () => buildPlan([withPhase, without]),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "ambiguous_phase_membership",
    );
  });

  it("legacy v1 snapshots without phaseKey remain digest-stable", () => {
    const plan = buildPlan([
      buildTask("t001", 0, undefined),
      buildTask("t002", 1, undefined, ["t001"]),
    ]);
    const canonical = canonicalizeTrustedPlanSnapshotBody(plan);
    assert.match(canonical, new RegExp(TASK_PLAN_SCHEMA_VERSION));
    assert.doesNotMatch(canonical, /phaseKey/);
    assert.doesNotMatch(canonical, new RegExp(TASK_PLAN_SCHEMA_VERSION_V2));
    assert.equal(trustedPlanHasPhaseAuthority(plan.tasks), false);
    assert.doesNotThrow(() => decodeTrustedPlanSnapshot(plan));
  });

  it("E. source P vs supplied Q fails at resolve compact-row proof", () => {
    const { revision, resolveRoot } = makePlanRepo(TWO_PHASE_PLAN);
    const plan = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );
    const mismatchedTasks = plan.tasks.map((t) =>
      t.taskKey === "t002" ? { ...t, phaseKey: "phase-9" } : t,
    );
    const mismatched = {
      ...plan,
      planDigest: computePlanDigest({
        sourceRepositoryKey: plan.sourceRepositoryKey,
        planSourceRevision: plan.planSourceRevision,
        sourcePlanLocator: plan.sourcePlanLocator,
        tasks: mismatchedTasks,
      }),
      tasks: mismatchedTasks,
    };
    assert.doesNotThrow(() => assertTrustedPlanSnapshotIntegrity(mismatched));
    assert.throws(
      () =>
        resolveTrustedTaskDefinition(mismatched, "t002", {
          resolveRepositoryRoot: resolveRoot,
        }),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "definition_digest_mismatch",
    );
  });
});

describe("TA028 continuation policy", () => {
  it("8. same-phase next task continues", () => {
    const current = buildTask("t001", 0, "phase-1");
    const next = buildTask("t002", 1, "phase-1", ["t001"]);
    assert.deepEqual(
      evaluateCampaignContinuationPolicy({ currentTask: current, nextTask: next }),
      { kind: "continue" },
    );
  });

  it("9. different-phase next task pauses phase_boundary", () => {
    const current = buildTask("t002", 1, "phase-1", ["t001"]);
    const next = buildTask("t003", 2, "phase-2", ["t002"]);
    const decision = evaluateCampaignContinuationPolicy({
      currentTask: current,
      nextTask: next,
    });
    assert.equal(decision.kind, "pause");
    if (decision.kind !== "pause") return;
    assert.equal(decision.reason, "phase_boundary");
    assert.deepEqual(decision.phaseBoundary, {
      completedPhaseKey: "phase-1",
      nextPhaseKey: "phase-2",
      nextTaskKey: "t003",
    });
  });

  it("23. pre-TA028 rows do not manufacture phase-boundary proof", () => {
    const current = buildTask("t001", 0, undefined);
    const next = buildTask("t002", 1, undefined);
    assert.deepEqual(
      evaluateCampaignContinuationPolicy({ currentTask: current, nextTask: next }),
      { kind: "continue" },
    );
  });

  it("mixed phase presence fails closed", () => {
    assert.throws(
      () =>
        evaluateCampaignContinuationPolicy({
          currentTask: buildTask("t001", 0, "phase-1"),
          nextTask: buildTask("t002", 1, undefined),
        }),
      (err: unknown) => err instanceof CampaignContinuationPolicyError,
    );
  });

  it("17. boundary uses actual next eligible task, not ordinal+1", () => {
    const t010 = buildTask("t010", 0, "phase-1");
    const t011 = buildTask("t011", 1, "phase-2");
    const t012 = buildTask("t012", 2, "phase-1", ["t010"]);
    const plan = buildPlan([t010, t011, t012]);
    const selectionAfterT010AndT011 = selectEligibleTask({
      plan,
      completed: [
        { taskKey: "t010", definitionDigest: t010.definitionDigest },
        { taskKey: "t011", definitionDigest: t011.definitionDigest },
      ],
    });
    assert.equal(selectionAfterT010AndT011.kind, "eligible");
    if (selectionAfterT010AndT011.kind !== "eligible") return;
    assert.equal(selectionAfterT010AndT011.task.taskKey, "t012");
    const decision = evaluateCampaignContinuationPolicy({
      currentTask: t010,
      nextTask: selectionAfterT010AndT011.task,
    });
    assert.equal(decision.kind, "continue");
  });

  it("18. mid-phase adoption starts selected next task (no retroactive pause)", () => {
    const tasks = [
      buildTask("t001", 0, "phase-1"),
      buildTask("t002", 1, "phase-1", ["t001"]),
      buildTask("t003", 2, "phase-1", ["t002"]),
      buildTask("t004", 3, "phase-2", ["t003"]),
    ];
    const plan = buildPlan(tasks);
    const selection = selectEligibleTask({
      plan,
      completed: [
        { taskKey: "t001", definitionDigest: tasks[0]!.definitionDigest },
        { taskKey: "t002", definitionDigest: tasks[1]!.definitionDigest },
      ],
    });
    assert.equal(selection.kind, "eligible");
    if (selection.kind !== "eligible") return;
    assert.equal(selection.task.taskKey, "t003");
    assert.equal(selection.task.phaseKey, "phase-1");
  });

  it("19. adoption at a phase edge starts the first next-phase task", () => {
    const tasks = [
      buildTask("t001", 0, "phase-1"),
      buildTask("t002", 1, "phase-1", ["t001"]),
      buildTask("t003", 2, "phase-2", ["t002"]),
    ];
    const plan = buildPlan(tasks);
    const selection = selectEligibleTask({
      plan,
      completed: [
        { taskKey: "t001", definitionDigest: tasks[0]!.definitionDigest },
        { taskKey: "t002", definitionDigest: tasks[1]!.definitionDigest },
      ],
    });
    assert.equal(selection.kind, "eligible");
    if (selection.kind !== "eligible") return;
    assert.equal(selection.task.taskKey, "t003");
    assert.equal(selection.task.phaseKey, "phase-2");
  });
});

describe("TA028 query / checkpoint / resume injection", () => {
  it("27. query exposes bounded phaseBoundary only while paused at the edge", () => {
    const planDigest = `sha256:${"a".repeat(64)}`;
    const paused = decodeDevelopmentRunStatus({
      stage: "PAUSED",
      planDigest,
      activeTaskKey: null,
      sourceRunTaskWorkflowId: null,
      sourceRunTaskFirstExecutionRunId: null,
      completedCount: 2,
      executionBaseRevision: treeRevisionFor(3),
      commitWorkflowId: null,
      campaignStatus: "paused",
      baselineCompletedCount: 0,
      autonomousCompletedCount: 2,
      pauseReason: "phase_boundary",
      resumeAllowed: true,
      phaseBoundary: {
        completedPhaseKey: "phase-1",
        nextPhaseKey: "phase-2",
        nextTaskKey: "t003",
      },
    });
    assert.equal(paused.pauseReason, "phase_boundary");
    assert.equal(paused.resumeAllowed, true);
    assert.equal(paused.activeTaskKey, null);
    assert.deepEqual(paused.phaseBoundary, {
      completedPhaseKey: "phase-1",
      nextPhaseKey: "phase-2",
      nextTaskKey: "t003",
    });

    const running = decodeDevelopmentRunStatus({
      stage: "TASK_COMPLETED",
      planDigest,
      activeTaskKey: null,
      sourceRunTaskWorkflowId: null,
      sourceRunTaskFirstExecutionRunId: null,
      completedCount: 1,
      executionBaseRevision: treeRevisionFor(3),
      commitWorkflowId: null,
      campaignStatus: "running",
      baselineCompletedCount: 0,
      autonomousCompletedCount: 1,
      pauseReason: null,
      resumeAllowed: false,
      phaseBoundary: null,
    });
    assert.equal(running.phaseBoundary, null);

    const legacy = decodeDevelopmentRunStatus({
      stage: "TASK_RUNNING",
      planDigest,
      activeTaskKey: "t001",
      sourceRunTaskWorkflowId: buildWorkflowId(REPO_KEY, "t001"),
      sourceRunTaskFirstExecutionRunId: uuidV4For(1),
      completedCount: 0,
      executionBaseRevision: treeRevisionFor(1),
      commitWorkflowId: null,
      campaignStatus: "running",
      baselineCompletedCount: 0,
      autonomousCompletedCount: 0,
      pauseReason: null,
      resumeAllowed: false,
    });
    assert.equal(legacy.phaseBoundary, null);
  });

  it("F/20. CAN checkpoint preserves phase mapping; conflict fails closed", () => {
    const plan = buildPlan([
      buildTask("t001", 0, "phase-1"),
      buildTask("t002", 1, "phase-2", ["t001"]),
    ]);
    const c1 = buildCompletion(plan, plan.tasks[0]!, 11);
    const checkpoint = buildDevelopmentRunCheckpoint({
      plan,
      completed: [c1],
      executionBaseRevision: c1.committedRevision,
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      completionBaseline: null,
      requiredRuntimeIdentity: identityA(),
    });
    assert.equal(
      checkpoint.schemaVersion,
      DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3,
    );
    const decoded = decodeDevelopmentRunCheckpoint(checkpoint);
    assert.equal(decoded.plan.planDigest, plan.planDigest);
    assert.equal(decoded.plan.tasks[0]!.phaseKey, "phase-1");
    assert.equal(decoded.plan.tasks[1]!.phaseKey, "phase-2");

    const conflicted = {
      ...checkpoint,
      plan: {
        ...plan,
        tasks: plan.tasks.map((t, i) =>
          i === 1 ? { ...t, phaseKey: "phase-9" } : t,
        ),
      },
    };
    assert.throws(
      () => decodeDevelopmentRunCheckpoint(conflicted),
      (err: unknown) => err instanceof DecodeError,
    );

    assert.throws(
      () =>
        decodeDevelopmentRunCheckpoint({
          ...checkpoint,
          nextPhaseKey: "phase-2",
        }),
      (err: unknown) => err instanceof DecodeError,
    );
  });

  it("22/23. pre-TA028 checkpoint stays replayable without manufactured phase proof", () => {
    const legacyPlan = buildPlan([
      buildTask("t001", 0, undefined),
      buildTask("t002", 1, undefined, ["t001"]),
    ]);
    const c1 = buildCompletion(legacyPlan, legacyPlan.tasks[0]!, 21);
    const checkpoint = {
      schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
      plan: legacyPlan,
      completed: [c1],
      executionBaseRevision: c1.committedRevision,
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      status: "running" as const,
    };
    const decoded = decodeDevelopmentRunCheckpoint(checkpoint);
    assert.equal(trustedPlanHasPhaseAuthority(decoded.plan.tasks), false);
    const decision = evaluateCampaignContinuationPolicy({
      currentTask: decoded.plan.tasks[0]!,
      nextTask: decoded.plan.tasks[1]!,
    });
    assert.equal(decision.kind, "continue");
  });

  it("G/25. resume CLI cannot inject phase or next task", () => {
    const workflowId = `lewo:development:v1:${REPO_KEY}:${"a".repeat(64)}`;
    for (const parse of [
      parseDevelopmentPauseCliArgv,
      parseDevelopmentResumeCliArgv,
    ]) {
      for (const flag of [
        "task-key",
        "phase-key",
        "next-phase-key",
        "next-task-key",
        "completed-phase-key",
        "current-phase-key",
      ]) {
        assert.throws(
          () => parse(["--workflow-id", workflowId, `--${flag}`, "x"]),
          new RegExp(`forbidden flag --${flag}`),
        );
      }
    }
  });

  it("initial start cannot inject phaseBoundary / nextTaskKey", () => {
    const plan = buildPlan([buildTask("t001", 0, "phase-1")]);
    assert.throws(
      () =>
        decodeDevelopmentRunInput({
          plan,
          executionBaseRevision: plan.planSourceRevision,
          runTaskRequestCorrelationId: uuidV4For(9),
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          nextTaskKey: "t099",
        }),
      (err: unknown) => err instanceof DecodeError,
    );
  });
});

describe("TA028 real product plan fixture", () => {
  it("26. 001 generated plan assigns real phaseKeys and digest binds them", () => {
    const repositoryRoot = path.resolve(agentOrchestrationRoot(), "..");
    const locator = path.join(repositoryRoot, PRODUCT_PLAN_LOCATOR);
    if (!fs.existsSync(locator)) {
      return;
    }
    const head = runGit(repositoryRoot, ["rev-parse", "HEAD"]);
    const registry = new ConfigRepositoryRegistry({
      repositoryKey: PRODUCT_REPO_KEY,
      repositoryRoot,
    });
    const plan = bindTrustedPlan(
      {
        repositoryKey: PRODUCT_REPO_KEY,
        planSourceRevision: head,
        sourcePlanLocator: PRODUCT_PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: (key) => registry.resolve(key) },
    );
    assert.equal(plan.tasks.length, 332);
    const byKey = new Map(plan.tasks.map((t) => [t.taskKey, t]));
    const t100 = byKey.get("t100");
    const t117 = byKey.get("t117");
    const t118 = byKey.get("t118");
    const t119 = byKey.get("t119");
    assert.ok(t100 && t117 && t118 && t119);
    assert.equal(t100.phaseKey, "phase-12");
    assert.equal(t117.phaseKey, "phase-12");
    assert.equal(t118.phaseKey, t100.phaseKey);
    assert.notEqual(t119.phaseKey, t118.phaseKey);
    assert.equal(t119.phaseKey, "phase-13");
    const canonical = canonicalizeTrustedPlanSnapshotBody(plan);
    assert.match(canonical, /"phaseKey":"phase-12"/);
    assert.match(canonical, /task-plan\/v2/);

    const tampered = plan.tasks.map((t) =>
      t.taskKey === "t118" ? { ...t, phaseKey: "phase-13" } : t,
    );
    const tamperedDigest = computePlanDigest({
      sourceRepositoryKey: plan.sourceRepositoryKey,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
      tasks: tampered,
    });
    assert.notEqual(tamperedDigest, plan.planDigest);
  });
});

describe("TA028 working-tree mutation after bind is irrelevant", () => {
  it("24. mutating source-plan phase headings in the working tree does not change the frozen snapshot", () => {
    const { repoRoot, revision, resolveRoot } = makePlanRepo(TWO_PHASE_PLAN);
    const plan = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );
    fs.writeFileSync(
      path.join(repoRoot, PLAN_LOCATOR),
      `# Tasks
## Phase 9: Mutated
- [ ] T001 First (depends: none)
- [ ] T002 Second (depends: T001)
## Phase 10: Mutated next
- [ ] T003 Third (depends: T002)
`,
    );
    const again = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );
    assert.equal(again.planDigest, plan.planDigest);
    assert.equal(again.tasks[0]!.phaseKey, "phase-1");
    assert.equal(again.tasks[2]!.phaseKey, "phase-2");
  });
});
