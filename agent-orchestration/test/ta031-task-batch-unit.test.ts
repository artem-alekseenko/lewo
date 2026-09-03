import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  createCampaignTaskBatch,
  assertDevelopmentRunTaskBatchStatus,
  incrementCampaignTaskBatch,
  resetCampaignTaskBatch,
  toCampaignTaskBatchStatus,
} from "../src/pure/campaign-task-batch.js";
import { evaluateCampaignContinuationPolicy } from "../src/pure/development-run-continuation-policy.js";
import { parseDevelopmentAdoptCliArgv } from "../src/client/development-run-cli.js";
import { SUPPORTED_AGENT_POLICY_VERSION } from "../src/contracts/enums.js";
import {
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5,
} from "../src/contracts/development-run.js";
import { brandDevelopmentRuntimeIdentityDigest } from "../src/contracts/development-runtime-identity.js";
import { brandTaskDefinitionDigest } from "../src/decode/digests.js";
import { decodeDevelopmentRunCheckpoint } from "../src/decode/development-run.js";
import { digestTrustedPlanSnapshotBody } from "../src/plan/canonicalize.js";
import type { TrustedPlanTask } from "../src/plan/types.js";
import { buildDevelopmentRunCheckpoint } from "../src/pure/development-run-checkpoint.js";
import { buildDevelopmentRunTaskWorkflowId } from "../src/pure/development-run-task-workflow-id.js";
import { buildCommitWorkflowId } from "../src/pure/commit-workflow-id.js";

function task(taskKey: string, phaseKey: string): TrustedPlanTask {
  return {
    taskKey,
    definitionDigest:
      "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" as TrustedPlanTask["definitionDigest"],
    dependsOn: [],
    ordinal: 0,
    phaseKey,
  };
}

describe("TA031 task-count execution windows", () => {
  it("counts only settled tasks, exposes remaining capacity, and resets exactly", () => {
    const initial = createCampaignTaskBatch(2);
    assert.deepEqual(toCampaignTaskBatchStatus(initial), {
      maxTasksPerRun: 2,
      completedInRun: 0,
      remainingInRun: 2,
    });
    const exhausted = incrementCampaignTaskBatch(
      incrementCampaignTaskBatch(initial),
    );
    assert.deepEqual(toCampaignTaskBatchStatus(exhausted), {
      maxTasksPerRun: 2,
      completedInRun: 2,
      remainingInRun: 0,
    });
    assert.throws(() => incrementCampaignTaskBatch(exhausted));
    assert.deepEqual(resetCampaignTaskBatch(exhausted), initial);
    assert.doesNotThrow(() =>
      assertDevelopmentRunTaskBatchStatus(toCampaignTaskBatchStatus(exhausted)),
    );
    assert.throws(() =>
      assertDevelopmentRunTaskBatchStatus({
        maxTasksPerRun: 2,
        completedInRun: 1,
        remainingInRun: 0,
      }),
    );
  });

  it("stops at count before a phase edge, without selecting or rewriting the next task", () => {
    const decision = evaluateCampaignContinuationPolicy({
      currentTask: task("t119", "phase-13"),
      nextTask: task("t147", "phase-14"),
      taskBatch: incrementCampaignTaskBatch(createCampaignTaskBatch(1)),
    });
    assert.deepEqual(decision, { kind: "pause", reason: "task_count_limit" });
  });

  it("keeps phase boundaries when the execution window still has capacity", () => {
    const decision = evaluateCampaignContinuationPolicy({
      currentTask: task("t119", "phase-13"),
      nextTask: task("t147", "phase-14"),
      taskBatch: createCampaignTaskBatch(2),
    });
    assert.deepEqual(decision, {
      kind: "pause",
      reason: "phase_boundary",
      phaseBoundary: {
        completedPhaseKey: "phase-13",
        nextPhaseKey: "phase-14",
        nextTaskKey: "t147",
      },
    });
  });

  it("parses max-tasks-per-run only on trusted start/adopt authority paths", () => {
    const request = parseDevelopmentAdoptCliArgv([
      "--repository-key",
      "lewo",
      "--plan-source-revision",
      "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "--source-plan-locator",
      "specs/tasks.md",
      "--baseline-source-locator",
      "specs/development-baseline.json",
      "--orchestration-policy-version",
      "1.2.0",
      "--policy-version",
      "1.0.0",
      "--max-tasks-per-run",
      "10",
    ]);
    assert.equal(request.maxTasksPerRun, 10);
    assert.throws(() =>
      parseDevelopmentAdoptCliArgv([
        "--repository-key",
        "lewo",
        "--plan-source-revision",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "--source-plan-locator",
        "specs/tasks.md",
        "--baseline-source-locator",
        "specs/development-baseline.json",
        "--orchestration-policy-version",
        "1.2.0",
        "--policy-version",
        "1.0.0",
        "--max-tasks-per-run",
        "0",
      ]),
    );
  });

  it("carries the task window in a v5 checkpoint across Continue-As-New", () => {
    const definitionDigest = brandTaskDefinitionDigest(
      `sha256:${"a".repeat(64)}`,
    );
    const tasks: readonly TrustedPlanTask[] = [
      {
        taskKey: "t001",
        definitionDigest,
        dependsOn: [],
        ordinal: 0,
        phaseKey: "phase-1",
      },
    ];
    const planBody = {
      sourceRepositoryKey: "lewo",
      planSourceRevision: "b".repeat(40),
      sourcePlanLocator: "specs/tasks.md",
      tasks,
    };
    const { planDigest } = digestTrustedPlanSnapshotBody(planBody);
    const plan = { ...planBody, planDigest };
    const firstExecutionRunId = "01234567-89ab-4cde-8fab-0123456789ab";
    const completion = {
      planDigest,
      taskKey: "t001",
      definitionDigest,
      acceptedRevision: "c".repeat(40),
      committedRevision: "d".repeat(40),
      sourceRunTaskWorkflowId: buildDevelopmentRunTaskWorkflowId({
        repositoryKey: "lewo",
        planDigest,
        taskKey: "t001",
      }),
      sourceRunTaskFirstExecutionRunId: firstExecutionRunId,
      commitWorkflowId: buildCommitWorkflowId(firstExecutionRunId),
    };
    const checkpoint = buildDevelopmentRunCheckpoint({
      plan,
      completed: [completion],
      executionBaseRevision: completion.committedRevision,
      orchestrationPolicyVersion: "1.2.0",
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      completionBaseline: null,
      requiredRuntimeIdentity: brandDevelopmentRuntimeIdentityDigest(
        `development-runtime-identity/1:sha256:${"e".repeat(64)}`,
      ),
      resourceBudget: null,
      taskBatch: incrementCampaignTaskBatch(createCampaignTaskBatch(2)),
    });
    assert.equal(checkpoint.schemaVersion, DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5);
    const decoded = decodeDevelopmentRunCheckpoint(checkpoint);
    assert.equal(decoded.schemaVersion, DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5);
    if (decoded.schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V5) {
      assert.equal(decoded.taskBatch.completedInRun, 1);
      assert.equal(decoded.taskBatch.maxTasksPerRun, 2);
    }
  });
});
