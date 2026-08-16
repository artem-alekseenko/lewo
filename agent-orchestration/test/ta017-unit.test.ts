/**
 * TA017 focused unit coverage — Autonomous Commit + TrustedTaskCompletion.
 *
 * Scope: pure causal builder (`src/pure/trusted-task-completion.ts`),
 * Continue-As-New checkpoint validation (`src/pure/development-run-checkpoint.ts`),
 * structural decoders (`src/decode/development-run.ts`), terminal result
 * builders (`src/pure/development-run-terminal.ts`), and the eligibility
 * projection surface. Full DevelopmentRunWorkflow autonomous-loop Temporal
 * execution belongs in `ta016-development-run.integration.test.ts`.
 */

import assert from "node:assert/strict";
import { describe, it } from "node:test";

import {
  TrustedTaskCompletionError,
  assertTrustedTaskCompletionShape,
  buildTrustedTaskCompletion,
  projectCompletionForEligibility,
  trustedTaskCompletionsEqual,
  type TrustedTaskCompletionProof,
} from "../src/pure/trusted-task-completion.js";
import {
  assertCommitTaskResultProvenance,
  CommitTaskResultProvenanceError,
} from "../src/pure/commit-task-result-provenance.js";
import {
  classifyDevelopmentRunInvocation,
  DevelopmentRunInvocationError,
} from "../src/pure/development-run-invocation.js";
import {
  DEVELOPMENT_RUN_CHECKPOINT_MAX_BYTES,
  DevelopmentRunCheckpointError,
  assertCompletionPrefix,
  assertDevelopmentRunCheckpoint,
  buildDevelopmentRunCheckpoint,
} from "../src/pure/development-run-checkpoint.js";
import {
  assertCampaignPayloadByteLength,
  DEVELOPMENT_RUN_CAMPAIGN_COMPLETED_RESULT_MAX_BYTES,
  DEVELOPMENT_RUN_CANCELLED_AFTER_COMMIT_RESULT_MAX_BYTES,
  DevelopmentRunPayloadCapacityError,
  MAX_TRUSTED_TASK_COMPLETION_JSON_BYTES,
  measureGlobalWorstCaseCampaignPayloadBytes,
  proveDevelopmentRunCampaignPayloadCapacity,
} from "../src/pure/development-run-payload-capacity.js";
import {
  buildDevelopmentRunCampaignCompletedResult,
  buildDevelopmentRunCancelledAfterCommitResult,
  buildDevelopmentRunCommitFailedResult,
} from "../src/pure/development-run-terminal.js";
import {
  decodeDevelopmentRunCheckpoint,
  decodeDevelopmentRunInput,
  decodeDevelopmentRunResult,
  decodeDevelopmentRunStatus,
  decodeTrustedTaskCompletion,
} from "../src/decode/development-run.js";
import { DecodeError } from "../src/decode/errors.js";
import { brandTaskDefinitionDigest } from "../src/decode/digests.js";
import { brandExecutionScopeKey } from "../src/decode/artifacts.js";
import {
  digestTrustedPlanSnapshotBody,
  selectEligibleTask,
  type TrustedPlanSnapshot,
  type TrustedPlanTask,
} from "../src/plan/index.js";
import { buildWorkflowId } from "../src/pure/workflow-id.js";
import { buildCommitWorkflowId } from "../src/pure/commit-workflow-id.js";
import {
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
  DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
  type DevelopmentRunAuthorityIdentity,
  type DevelopmentRunCheckpoint,
  type TrustedTaskCompletion,
} from "../src/contracts/development-run.js";
import type { CommitFailedResult, CommittedResult } from "../src/contracts/commit.js";
import type { TaskDefinitionDigest } from "../src/contracts/digests.js";
import {
  SUPPORTED_AGENT_POLICY_VERSION,
  SUPPORTED_ORCHESTRATION_POLICY_VERSION,
} from "../src/contracts/enums.js";
import {
  TA012_REPO_KEY,
  TA012_TASK_KEY,
  prepareReadyForCommitFixture,
} from "./helpers/ta012-fixtures.js";

// ---------------------------------------------------------------------------
// Shared deterministic fixtures
// ---------------------------------------------------------------------------

const REPO_KEY = "ta017-demo";
const PLAN_LOCATOR = "specs/demo/tasks.md";

/** Deterministic lowercase hex of exactly `length` chars, distinct per index. */
function hexFromIndex(index: number, length: number): string {
  const seed = Math.abs(Math.trunc(index)).toString(16);
  const repeated = seed.repeat(Math.ceil(length / seed.length));
  return repeated.slice(0, length).padStart(length, "0");
}

function sha256Hex(index: number): `sha256:${string}` {
  return `sha256:${hexFromIndex(index, 64)}`;
}

function defDigestFor(index: number): TaskDefinitionDigest {
  return brandTaskDefinitionDigest(sha256Hex(index));
}

/** 40 lowercase hex chars — a TreeRevision. */
function treeRevisionFor(index: number): string {
  return hexFromIndex(index, 40);
}

/** Canonical lowercase UUID v4 (version nibble 4, variant nibble 8). */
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

function buildPlan(input: {
  tasks: readonly TrustedPlanTask[];
  sourceRepositoryKey?: string;
  planSourceRevision?: string;
  sourcePlanLocator?: string;
}): TrustedPlanSnapshot {
  const sourceRepositoryKey = input.sourceRepositoryKey ?? REPO_KEY;
  const planSourceRevision = input.planSourceRevision ?? treeRevisionFor(1);
  const sourcePlanLocator = input.sourcePlanLocator ?? PLAN_LOCATOR;
  const { planDigest } = digestTrustedPlanSnapshotBody({
    sourceRepositoryKey,
    planSourceRevision,
    sourcePlanLocator,
    tasks: input.tasks,
  });
  return {
    planDigest,
    sourceRepositoryKey,
    planSourceRevision,
    sourcePlanLocator,
    tasks: input.tasks,
  };
}

/** A structurally valid TrustedTaskCompletion for `task`, keyed by `runSeed`. */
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
    sourceRunTaskWorkflowId: buildWorkflowId(plan.sourceRepositoryKey, task.taskKey),
    sourceRunTaskFirstExecutionRunId,
    commitWorkflowId: buildCommitWorkflowId(sourceRunTaskFirstExecutionRunId),
  };
}

/** T001 (root) → T002 (root) → T003 (depends T001), matching TA016 sample shape. */
function buildThreeTaskPlan(): TrustedPlanSnapshot {
  const t001 = buildTask("t001", 0, [], 101);
  const t002 = buildTask("t002", 1, [], 102);
  const t003 = buildTask("t003", 2, ["t001"], 103);
  return buildPlan({ tasks: [t001, t002, t003], sourceRepositoryKey: REPO_KEY });
}

/** The unique deterministic completion order for {@link buildThreeTaskPlan}. */
function buildValidThreeCompletions(
  plan: TrustedPlanSnapshot,
): readonly [TrustedTaskCompletion, TrustedTaskCompletion, TrustedTaskCompletion] {
  const t001 = plan.tasks.find((t) => t.taskKey === "t001")!;
  const t002 = plan.tasks.find((t) => t.taskKey === "t002")!;
  const t003 = plan.tasks.find((t) => t.taskKey === "t003")!;
  return [
    buildCompletion(plan, t001, 201),
    buildCompletion(plan, t002, 202),
    buildCompletion(plan, t003, 203),
  ];
}

/**
 * Full causal fixture for the {@link buildTrustedTaskCompletion} builder:
 * a real ReadyForCommitResult (via ta012 helpers) plus a matching
 * hand-built CommittedResult and a valid TrustedTaskCompletionProof.
 */
function buildCausalFixture(sourceFirstExecutionRunId?: string): {
  prepared: ReturnType<typeof prepareReadyForCommitFixture>;
  plan: TrustedPlanSnapshot;
  task: TrustedPlanTask;
  commitResult: CommittedResult;
  proof: TrustedTaskCompletionProof;
} {
  const prepared =
    sourceFirstExecutionRunId === undefined
      ? prepareReadyForCommitFixture()
      : prepareReadyForCommitFixture({ sourceFirstExecutionRunId });

  const task = buildTask(TA012_TASK_KEY, 0, [], 1);
  const plan = buildPlan({ tasks: [task], sourceRepositoryKey: TA012_REPO_KEY });

  const commitResult: CommittedResult = {
    outcome: "committed",
    sourceWorkflowId: prepared.sourceWorkflowId,
    sourceFirstExecutionRunId: prepared.sourceFirstExecutionRunId,
    executionScopeKey: prepared.readyForCommit.executionScopeKey,
    taskKey: prepared.readyForCommit.taskKey,
    requestCorrelationId: prepared.readyForCommit.requestCorrelationId,
    acceptedRevision: prepared.readyForCommit.acceptedRevision,
    baseRevision: prepared.baseRevision,
    commitRevision: treeRevisionFor(999),
    targetRef: "refs/heads/main",
    implementationReport: prepared.readyForCommit.implementation.report,
    review: prepared.readyForCommit.review.review,
    reviewedSnapshotId: prepared.readyForCommit.review.reviewedSnapshotId,
    reviewedSnapshotAuthorizationDigest:
      prepared.readyForCommit.review.reviewedSnapshotAuthorizationDigest,
    disposition: "created",
    checkoutSynchronization: { status: "synchronized" },
  };

  const proof: TrustedTaskCompletionProof = {
    plan,
    selectedTaskKey: task.taskKey,
    selectedDefinitionDigest: task.definitionDigest,
    readyForCommit: prepared.readyForCommit,
    commitResult,
    sourceRunTaskWorkflowId: prepared.sourceWorkflowId,
    sourceRunTaskFirstExecutionRunId: prepared.sourceFirstExecutionRunId,
    requestCorrelationId: prepared.readyForCommit.requestCorrelationId,
    executionBaseRevision: prepared.baseRevision,
    expectedExecutionScopeKey: prepared.readyForCommit.executionScopeKey,
  };

  return { prepared, plan, task, commitResult, proof };
}

// ---------------------------------------------------------------------------
// TrustedTaskCompletion causal builder
// ---------------------------------------------------------------------------

describe("TA017 A — TrustedTaskCompletion happy path", () => {
  it("builds the exact 8-field canonical shape from a committed CommitResult", () => {
    const { proof, prepared, task, commitResult } = buildCausalFixture();
    const completion = buildTrustedTaskCompletion(proof);

    assert.deepEqual(Object.keys(completion).sort(), [
      "acceptedRevision",
      "commitWorkflowId",
      "committedRevision",
      "definitionDigest",
      "planDigest",
      "sourceRunTaskFirstExecutionRunId",
      "sourceRunTaskWorkflowId",
      "taskKey",
    ]);
    assert.equal(completion.planDigest, proof.plan.planDigest);
    assert.equal(completion.taskKey, task.taskKey);
    assert.equal(completion.definitionDigest, task.definitionDigest);
    assert.equal(completion.acceptedRevision, prepared.readyForCommit.acceptedRevision);
    assert.equal(completion.committedRevision, commitResult.commitRevision);
    assert.equal(completion.sourceRunTaskWorkflowId, prepared.sourceWorkflowId);
    assert.equal(
      completion.sourceRunTaskFirstExecutionRunId,
      prepared.sourceFirstExecutionRunId,
    );
    assert.equal(
      completion.commitWorkflowId,
      buildCommitWorkflowId(prepared.sourceFirstExecutionRunId),
    );
  });
});

describe("TA017 Q — commitRunId / completedAtUtc are never authority", () => {
  it("the built completion never carries commitRunId or completedAtUtc", () => {
    const { proof } = buildCausalFixture();
    const completion = buildTrustedTaskCompletion(proof);
    assert.equal("commitRunId" in completion, false);
    assert.equal("completedAtUtc" in completion, false);
  });

  it("assertTrustedTaskCompletionShape rejects a completion forged with commitRunId or completedAtUtc", () => {
    const { proof } = buildCausalFixture();
    const completion = buildTrustedTaskCompletion(proof);

    const forgedRunId = { ...completion, commitRunId: "run-123" };
    assert.throws(
      () => assertTrustedTaskCompletionShape(forgedRunId),
      (error: unknown) => error instanceof TrustedTaskCompletionError,
    );

    const forgedTime = { ...completion, completedAtUtc: "2026-01-01T00:00:00Z" };
    assert.throws(
      () => assertTrustedTaskCompletionShape(forgedTime),
      (error: unknown) => error instanceof TrustedTaskCompletionError,
    );
  });

  it("decodeTrustedTaskCompletion rejects the same forged fields and equality ignores nothing else", () => {
    const { proof } = buildCausalFixture();
    const completion = buildTrustedTaskCompletion(proof);

    assert.throws(
      () => decodeTrustedTaskCompletion({ ...completion, commitRunId: "run-123" }),
      (error: unknown) => error instanceof DecodeError,
    );
    assert.throws(
      () =>
        decodeTrustedTaskCompletion({
          ...completion,
          completedAtUtc: "2026-01-01T00:00:00Z",
        }),
      (error: unknown) => error instanceof DecodeError,
    );

    // Rebuilding from the same proof is causally deterministic and equal.
    assert.ok(trustedTaskCompletionsEqual(completion, buildTrustedTaskCompletion(proof)));
  });
});

function throwsCausal(pattern: RegExp) {
  return (error: unknown) =>
    error instanceof TrustedTaskCompletionError && pattern.test(error.message);
}

describe("TA017 I–O — proof / CommittedResult field mismatches fail closed", () => {
  it("I — sourceRunTaskWorkflowId mismatch fails", () => {
    const { proof } = buildCausalFixture();
    const badProof: TrustedTaskCompletionProof = {
      ...proof,
      sourceRunTaskWorkflowId: "lewo:v1:other-repo:demo-task",
    };
    assert.throws(() => buildTrustedTaskCompletion(badProof), throwsCausal(/sourceWorkflowId/));
  });

  it("J — sourceRunTaskFirstExecutionRunId mismatch fails", () => {
    const { proof } = buildCausalFixture();
    const badProof: TrustedTaskCompletionProof = {
      ...proof,
      sourceRunTaskFirstExecutionRunId: uuidV4For(5000),
    };
    assert.throws(
      () => buildTrustedTaskCompletion(badProof),
      throwsCausal(/sourceFirstExecutionRunId/),
    );
  });

  it("K — selectedTaskKey vs ReadyForCommit.taskKey mismatch fails", () => {
    const { proof } = buildCausalFixture();
    const badProof: TrustedTaskCompletionProof = { ...proof, selectedTaskKey: "wrong-task" };
    assert.throws(() => buildTrustedTaskCompletion(badProof), throwsCausal(/taskKey/));
  });

  it("K — CommittedResult.taskKey vs selected taskKey mismatch fails", () => {
    const { proof, commitResult } = buildCausalFixture();
    const badCommit: CommittedResult = { ...commitResult, taskKey: "wrong-task" };
    assert.throws(
      () => buildTrustedTaskCompletion({ ...proof, commitResult: badCommit }),
      throwsCausal(/taskKey/),
    );
  });

  it("L — requestCorrelationId mismatch fails", () => {
    const { proof } = buildCausalFixture();
    const badProof: TrustedTaskCompletionProof = {
      ...proof,
      requestCorrelationId: uuidV4For(6000),
    };
    assert.throws(
      () => buildTrustedTaskCompletion(badProof),
      throwsCausal(/requestCorrelationId/),
    );
  });

  it("M — expectedExecutionScopeKey mismatch fails", () => {
    const { proof } = buildCausalFixture();
    const badProof: TrustedTaskCompletionProof = {
      ...proof,
      expectedExecutionScopeKey: brandExecutionScopeKey("A".repeat(52)),
    };
    assert.throws(() => buildTrustedTaskCompletion(badProof), throwsCausal(/executionScopeKey/));
  });

  it("N — CommittedResult.acceptedRevision vs ReadyForCommit.acceptedRevision mismatch fails", () => {
    const { proof, commitResult } = buildCausalFixture();
    const badCommit: CommittedResult = {
      ...commitResult,
      acceptedRevision: treeRevisionFor(12345),
    };
    assert.throws(
      () => buildTrustedTaskCompletion({ ...proof, commitResult: badCommit }),
      throwsCausal(/acceptedRevision/),
    );
  });

  it("O — CommittedResult.baseRevision vs executionBaseRevision mismatch fails", () => {
    const { proof, commitResult } = buildCausalFixture();
    const badCommit: CommittedResult = { ...commitResult, baseRevision: treeRevisionFor(54321) };
    assert.throws(
      () => buildTrustedTaskCompletion({ ...proof, commitResult: badCommit }),
      throwsCausal(/baseRevision/),
    );
  });
});

describe("TA017 P — commitWorkflowId derives only from sourceFirstExecutionRunId", () => {
  it("commitWorkflowId tracks the run id, not the reusable workflowId", () => {
    const runIdA = uuidV4For(9001);
    const runIdB = uuidV4For(9002);
    const fixtureA = buildCausalFixture(runIdA);
    const fixtureB = buildCausalFixture(runIdB);

    const completionA = buildTrustedTaskCompletion(fixtureA.proof);
    const completionB = buildTrustedTaskCompletion(fixtureB.proof);

    assert.equal(completionA.commitWorkflowId, buildCommitWorkflowId(runIdA));
    assert.equal(completionB.commitWorkflowId, buildCommitWorkflowId(runIdB));
    assert.notEqual(completionA.commitWorkflowId, completionB.commitWorkflowId);

    // Same reusable workflowId across both runs — commitWorkflowId still differs,
    // proving it is bound to the exact execution, not the reusable workflowId.
    assert.equal(completionA.sourceRunTaskWorkflowId, completionB.sourceRunTaskWorkflowId);
  });
});

describe("TA017 E/F — commit-result authority requirements", () => {
  it("E — rejects a commitResult whose outcome is not committed (ReadyForCommit alone is insufficient)", () => {
    const { proof, prepared } = buildCausalFixture();
    const notCommitted = prepared.readyForCommit as unknown as CommittedResult;
    const badProof: TrustedTaskCompletionProof = { ...proof, commitResult: notCommitted };
    assert.throws(
      () => buildTrustedTaskCompletion(badProof),
      throwsCausal(/outcome must be committed/),
    );
  });

  it("F — rejects a CommittedResult carrying commitRunId", () => {
    const { proof, commitResult } = buildCausalFixture();
    const forged = { ...commitResult, commitRunId: "forged-run" } as unknown as CommittedResult;
    const badProof: TrustedTaskCompletionProof = { ...proof, commitResult: forged };
    assert.throws(
      () => buildTrustedTaskCompletion(badProof),
      throwsCausal(/non-authority field commitRunId/),
    );
  });

  it("F — rejects a CommittedResult carrying agent-claimed executorSuccess", () => {
    const { proof, commitResult } = buildCausalFixture();
    const forged = { ...commitResult, executorSuccess: true } as unknown as CommittedResult;
    const badProof: TrustedTaskCompletionProof = { ...proof, commitResult: forged };
    assert.throws(
      () => buildTrustedTaskCompletion(badProof),
      (error: unknown) => error instanceof TrustedTaskCompletionError,
    );
  });
});

// ---------------------------------------------------------------------------
// Checkpoint (Continue-As-New)
// ---------------------------------------------------------------------------

describe("TA017 T/U — start-input vs checkpoint shapes are mutually exclusive", () => {
  const plan = buildThreeTaskPlan();

  it("T — decodeDevelopmentRunInput rejects caller-supplied completed", () => {
    assert.throws(
      () =>
        decodeDevelopmentRunInput({
          plan,
          executionBaseRevision: plan.planSourceRevision,
          runTaskRequestCorrelationId: uuidV4For(1),
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          completed: [],
        }),
      (error: unknown) => error instanceof DecodeError,
    );
  });

  it("T — decodeDevelopmentRunInput rejects caller-supplied schemaVersion", () => {
    assert.throws(
      () =>
        decodeDevelopmentRunInput({
          plan,
          executionBaseRevision: plan.planSourceRevision,
          runTaskRequestCorrelationId: uuidV4For(2),
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
        }),
      (error: unknown) => error instanceof DecodeError,
    );
  });

  it("U — decodeDevelopmentRunCheckpoint rejects a DevelopmentRunInput-shaped payload (runTaskRequestCorrelationId)", () => {
    assert.throws(
      () =>
        decodeDevelopmentRunCheckpoint({
          plan,
          executionBaseRevision: plan.planSourceRevision,
          runTaskRequestCorrelationId: uuidV4For(3),
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
        }),
      (error: unknown) => error instanceof DecodeError,
    );
  });
});

function throwsCheckpoint(pattern: RegExp) {
  return (error: unknown) =>
    error instanceof DevelopmentRunCheckpointError && pattern.test(error.message);
}

describe("TA017 V/W — checkpoint completion validity (forged / duplicate / wrong-digest / order)", () => {
  it("V — rejects a completion forged with commitRunId", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);
    const forged = { ...c1, commitRunId: "forged" };
    assert.throws(
      () =>
        decodeDevelopmentRunCheckpoint({
          schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
          plan,
          completed: [forged],
          executionBaseRevision: c1.committedRevision,
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          status: "running",
        }),
      (error: unknown) => error instanceof DecodeError,
    );
  });

  it("V — rejects a duplicate completed taskKey", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);
    assert.throws(
      () =>
        buildDevelopmentRunCheckpoint({
          plan,
          completed: [c1, c1],
          executionBaseRevision: c1.committedRevision,
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
        }),
      throwsCheckpoint(/duplicate/),
    );
  });

  it("V — rejects a completion whose definitionDigest mismatches the plan manifest", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);
    const wrongDigest: TrustedTaskCompletion = { ...c1, definitionDigest: defDigestFor(9999) };
    // Surfaces as TrustedTaskCompletionError from assertTrustedTaskCompletionMatchesPlan,
    // invoked by assertCompletionPrefix inside the checkpoint boundary check.
    assert.throws(
      () =>
        buildDevelopmentRunCheckpoint({
          plan,
          completed: [wrongDigest],
          executionBaseRevision: wrongDigest.committedRevision,
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
        }),
      (error: unknown) =>
        error instanceof Error && /definitionDigest/.test(error.message),
    );
  });

  it("W — rejects completing t002 before t001 (assertCompletionPrefix)", () => {
    const plan = buildThreeTaskPlan();
    const [c1, c2] = buildValidThreeCompletions(plan);

    assert.throws(
      () => assertCompletionPrefix(plan, [c2]),
      throwsCheckpoint(/breaks deterministic selection prefix/),
    );

    assert.throws(
      () =>
        buildDevelopmentRunCheckpoint({
          plan,
          completed: [c2, c1],
          executionBaseRevision: c1.committedRevision,
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
        }),
      (error: unknown) => error instanceof DevelopmentRunCheckpointError,
    );
  });

  it("W — rejects completing t003 before its dependency t001 is satisfied", () => {
    const plan = buildThreeTaskPlan();
    const [, , c3] = buildValidThreeCompletions(plan);
    assert.throws(
      () => assertCompletionPrefix(plan, [c3]),
      (error: unknown) => error instanceof DevelopmentRunCheckpointError,
    );
  });
});

describe("TA017 X — executionBaseRevision must equal the last committedRevision", () => {
  it("rejects a checkpoint whose executionBaseRevision disagrees with the last completion", () => {
    const plan = buildThreeTaskPlan();
    const completed = buildValidThreeCompletions(plan);
    assert.throws(
      () =>
        buildDevelopmentRunCheckpoint({
          plan,
          completed,
          executionBaseRevision: treeRevisionFor(424242),
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
        }),
      throwsCheckpoint(/executionBaseRevision/),
    );
  });

  it("accepts a checkpoint whose executionBaseRevision equals the last committedRevision", () => {
    const plan = buildThreeTaskPlan();
    const completed = buildValidThreeCompletions(plan);
    const checkpoint = buildDevelopmentRunCheckpoint({
      plan,
      completed,
      executionBaseRevision: completed[2].committedRevision,
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    assert.equal(checkpoint.completed.length, 3);
    assert.equal(checkpoint.executionBaseRevision, completed[2].committedRevision);
  });
});

describe("TA017 — campaign payload capacity (derived bounds + preflight)", () => {
  it("MAX_TRUSTED_TASK_COMPLETION_JSON_BYTES matches the explicit max-field fixture", () => {
    assert.equal(MAX_TRUSTED_TASK_COMPLETION_JSON_BYTES, 826);
  });

  it("derived checkpoint / result bounds cover the global worst-case TA015 plan shape", () => {
    const measured = measureGlobalWorstCaseCampaignPayloadBytes();
    assert.equal(measured.maxCompletionBytes, MAX_TRUSTED_TASK_COMPLETION_JSON_BYTES);
    assert.ok(
      measured.checkpointWithMaxCompletionsBytes <= DEVELOPMENT_RUN_CHECKPOINT_MAX_BYTES,
      `checkpoint ${measured.checkpointWithMaxCompletionsBytes} > ${DEVELOPMENT_RUN_CHECKPOINT_MAX_BYTES}`,
    );
    assert.ok(
      measured.completedResultWithMaxCompletionsBytes <=
        DEVELOPMENT_RUN_CAMPAIGN_COMPLETED_RESULT_MAX_BYTES,
      `completed result ${measured.completedResultWithMaxCompletionsBytes} > ${DEVELOPMENT_RUN_CAMPAIGN_COMPLETED_RESULT_MAX_BYTES}`,
    );
    assert.ok(
      measured.cancelledAfterCommitWithMaxCompletionsBytes <=
        DEVELOPMENT_RUN_CANCELLED_AFTER_COMMIT_RESULT_MAX_BYTES,
      `cancelled-after-commit ${measured.cancelledAfterCommitWithMaxCompletionsBytes} > ${DEVELOPMENT_RUN_CANCELLED_AFTER_COMMIT_RESULT_MAX_BYTES}`,
    );
  });

  it("proveDevelopmentRunCampaignPayloadCapacity accepts the max-task-count plan fixture", () => {
    const TASK_COUNT = 512;
    const tasks: TrustedPlanTask[] = [];
    for (let i = 0; i < TASK_COUNT; i += 1) {
      const taskKey = `t${String(i).padStart(63, "0")}`;
      tasks.push(buildTask(taskKey, i, [], i + 1));
    }
    const plan = buildPlan({ tasks, sourceRepositoryKey: "ta017-capacity" });
    assert.doesNotThrow(() => proveDevelopmentRunCampaignPayloadCapacity(plan));

    const completed = tasks.map((task, i) => buildCompletion(plan, task, 10_000 + i));
    // Largest CAN: n-1 completions
    const checkpoint = buildDevelopmentRunCheckpoint({
      plan,
      completed: completed.slice(0, completed.length - 1),
      executionBaseRevision: completed[completed.length - 2]!.committedRevision,
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    assert.equal(checkpoint.completed.length, TASK_COUNT - 1);

    const finalResult = buildDevelopmentRunCampaignCompletedResult({
      planDigest: plan.planDigest,
      sourceRepositoryKey: plan.sourceRepositoryKey,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
      executionBaseRevision: completed[completed.length - 1]!.committedRevision,
      completed,
    });
    assert.equal(finalResult.completed.length, TASK_COUNT);

    const cancelled = buildDevelopmentRunCancelledAfterCommitResult({
      planDigest: plan.planDigest,
      sourceRepositoryKey: plan.sourceRepositoryKey,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
      executionBaseRevision: completed[completed.length - 1]!.committedRevision,
      completed,
    });
    assert.equal(cancelled.completed.length, TASK_COUNT);
  });

  it("size == max is accepted; size > max is rejected (no truncation)", () => {
    const max = 64;
    assert.doesNotThrow(() =>
      assertCampaignPayloadByteLength("x".repeat(max), max, "probe"),
    );
    assert.throws(
      () => assertCampaignPayloadByteLength("x".repeat(max + 1), max, "probe"),
      (error: unknown) =>
        error instanceof DevelopmentRunPayloadCapacityError &&
        /exceeds bound/.test(error.message),
    );
  });

  it("preflight rejects when injected bounds are below the plan's worst-case payloads", () => {
    const plan = buildThreeTaskPlan();
    assert.throws(
      () =>
        proveDevelopmentRunCampaignPayloadCapacity(plan, {
          checkpointMaxBytes: 1,
          completedResultMaxBytes: 1,
          cancelledAfterCommitMaxBytes: 1,
        }),
      (error: unknown) =>
        error instanceof DevelopmentRunPayloadCapacityError &&
        error.kind === "campaign_payload_capacity_exceeded",
    );
  });

  it("defensive checkpoint size gate still fails closed for impossible oversized serialization", () => {
    // Not a normal accepted plan discovering incapacity after commit: the
    // derived bound covers every TA015-valid plan. This proves the byte gate
    // itself remains fail-closed for corrupted / impossible payloads.
    assert.throws(
      () =>
        assertCampaignPayloadByteLength(
          "z".repeat(DEVELOPMENT_RUN_CHECKPOINT_MAX_BYTES + 1),
          DEVELOPMENT_RUN_CHECKPOINT_MAX_BYTES,
          "checkpoint",
        ),
      (error: unknown) =>
        error instanceof DevelopmentRunPayloadCapacityError &&
        /exceeds bound/.test(error.message),
    );
  });
});

describe("TA017 — checkpoint boundary invariants (activeTaskKey)", () => {
  it("assertDevelopmentRunCheckpoint rejects an encoded activeTaskKey", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);
    const checkpoint = buildDevelopmentRunCheckpoint({
      plan,
      completed: [c1],
      executionBaseRevision: c1.committedRevision,
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    const withActiveTask = { ...checkpoint, activeTaskKey: "t002" };
    assert.throws(
      () =>
        assertDevelopmentRunCheckpoint(
          withActiveTask as unknown as DevelopmentRunCheckpoint,
        ),
      throwsCheckpoint(/activeTaskKey/),
    );
  });

  it("decodeDevelopmentRunCheckpoint rejects a raw payload carrying activeTaskKey", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);
    assert.throws(
      () =>
        decodeDevelopmentRunCheckpoint({
          schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
          plan,
          completed: [c1],
          executionBaseRevision: c1.committedRevision,
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          status: "running",
          activeTaskKey: "t002",
        }),
      (error: unknown) => error instanceof DecodeError,
    );
  });
});

// ---------------------------------------------------------------------------
// Decoders
// ---------------------------------------------------------------------------

describe("TA017 Decoders — decodeTrustedTaskCompletion / decodeDevelopmentRunResult", () => {
  it("decodeTrustedTaskCompletion decodes the exact 8-key TrustedTaskCompletion shape", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);
    const decoded = decodeTrustedTaskCompletion(c1);
    assert.deepEqual(Object.keys(decoded).sort(), [
      "acceptedRevision",
      "commitWorkflowId",
      "committedRevision",
      "definitionDigest",
      "planDigest",
      "sourceRunTaskFirstExecutionRunId",
      "sourceRunTaskWorkflowId",
      "taskKey",
    ]);
    assert.equal(decoded.taskKey, c1.taskKey);
    assert.equal(decoded.commitWorkflowId, c1.commitWorkflowId);
  });

  it("decodeTrustedTaskCompletion rejects commitRunId and completedAtUtc", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);
    assert.throws(
      () => decodeTrustedTaskCompletion({ ...c1, commitRunId: "run-1" }),
      (error: unknown) => error instanceof DecodeError,
    );
    assert.throws(
      () =>
        decodeTrustedTaskCompletion({
          ...c1,
          completedAtUtc: "2026-01-01T00:00:00Z",
        }),
      (error: unknown) => error instanceof DecodeError,
    );
  });

  it("decodeTrustedTaskCompletion requires commitWorkflowId to derive from sourceRunTaskFirstExecutionRunId", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);
    const wrongCommitWorkflowId = {
      ...c1,
      commitWorkflowId: buildCommitWorkflowId(uuidV4For(7777)),
    };
    assert.throws(
      () => decodeTrustedTaskCompletion(wrongCommitWorkflowId),
      (error: unknown) => error instanceof DecodeError,
    );
  });

  it("decodeDevelopmentRunResult decodes outcome=completed with a completed[] array of TrustedTaskCompletion", () => {
    const plan = buildThreeTaskPlan();
    const completed = buildValidThreeCompletions(plan);
    const decoded = decodeDevelopmentRunResult({
      schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
      outcome: "completed",
      planDigest: plan.planDigest,
      sourceRepositoryKey: plan.sourceRepositoryKey,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
      executionBaseRevision: completed[2].committedRevision,
      completed,
    });
    assert.equal(decoded.outcome, "completed");
    if (decoded.outcome !== "completed") return;
    assert.equal(decoded.completed.length, 3);
    assert.equal(decoded.completed[2]!.taskKey, "t003");
  });

  it("decodeDevelopmentRunResult decodes outcome=failed kind=commit with a nested CommitFailedResult", () => {
    const plan = buildThreeTaskPlan();
    const task = plan.tasks[0]!;
    const sourceRunTaskFirstExecutionRunId = uuidV4For(3001);
    const sourceRunTaskWorkflowId = buildWorkflowId(plan.sourceRepositoryKey, task.taskKey);
    const commitFailed: CommitFailedResult = {
      outcome: "failed",
      commitFailureCode: "commit_failed_technical",
      sourceWorkflowId: sourceRunTaskWorkflowId,
      sourceFirstExecutionRunId: sourceRunTaskFirstExecutionRunId,
    };
    const decoded = decodeDevelopmentRunResult({
      schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
      outcome: "failed",
      kind: "commit",
      planDigest: plan.planDigest,
      sourceRepositoryKey: plan.sourceRepositoryKey,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
      executionBaseRevision: plan.planSourceRevision,
      taskKey: task.taskKey,
      definitionDigest: task.definitionDigest,
      sourceRunTaskWorkflowId,
      sourceRunTaskFirstExecutionRunId,
      commitWorkflowId: buildCommitWorkflowId(sourceRunTaskFirstExecutionRunId),
      commitResult: commitFailed,
    });
    assert.equal(decoded.outcome, "failed");
    if (decoded.outcome !== "failed" || decoded.kind !== "commit") return;
    assert.equal(decoded.commitResult.outcome, "failed");
    assert.equal(decoded.commitResult.commitFailureCode, "commit_failed_technical");
  });
});

describe("TA017 Decoders — decodeDevelopmentRunStatus / ready_for_explicit_commit compat", () => {
  it("decodeDevelopmentRunStatus includes completedCount / executionBaseRevision / commitWorkflowId while active", () => {
    const plan = buildThreeTaskPlan();
    const runId = uuidV4For(3100);
    const commitWorkflowId = buildCommitWorkflowId(runId);
    const status = decodeDevelopmentRunStatus({
      stage: "COMMIT_RUNNING",
      planDigest: plan.planDigest,
      activeTaskKey: "t001",
      sourceRunTaskWorkflowId: buildWorkflowId(plan.sourceRepositoryKey, "t001"),
      sourceRunTaskFirstExecutionRunId: runId,
      completedCount: 2,
      executionBaseRevision: plan.planSourceRevision,
      commitWorkflowId,
    });
    assert.equal(status.completedCount, 2);
    assert.equal(status.executionBaseRevision, plan.planSourceRevision);
    assert.equal(status.commitWorkflowId, commitWorkflowId);
    assert.equal(status.activeTaskKey, "t001");
  });

  it("decodeDevelopmentRunStatus decodes null activeTaskKey / sourceRunTask* / commitWorkflowId while idle", () => {
    const plan = buildThreeTaskPlan();
    const status = decodeDevelopmentRunStatus({
      stage: "STARTED",
      planDigest: plan.planDigest,
      activeTaskKey: null,
      sourceRunTaskWorkflowId: null,
      sourceRunTaskFirstExecutionRunId: null,
      completedCount: 0,
      executionBaseRevision: plan.planSourceRevision,
      commitWorkflowId: null,
    });
    assert.equal(status.activeTaskKey, null);
    assert.equal(status.sourceRunTaskWorkflowId, null);
    assert.equal(status.commitWorkflowId, null);
    assert.equal(status.completedCount, 0);
  });

  it("ready_for_explicit_commit still decodes unchanged (TA016 compat)", () => {
    const prepared = prepareReadyForCommitFixture();
    const task = buildTask(TA012_TASK_KEY, 0, [], 500);
    const plan = buildPlan({ tasks: [task], sourceRepositoryKey: TA012_REPO_KEY });
    const decoded = decodeDevelopmentRunResult({
      schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
      outcome: "ready_for_explicit_commit",
      planDigest: plan.planDigest,
      sourceRepositoryKey: plan.sourceRepositoryKey,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
      executionBaseRevision: plan.planSourceRevision,
      taskKey: task.taskKey,
      definitionDigest: task.definitionDigest,
      sourceRunTaskWorkflowId: prepared.sourceWorkflowId,
      sourceRunTaskFirstExecutionRunId: prepared.sourceFirstExecutionRunId,
      readyForCommit: prepared.readyForCommit,
    });
    assert.equal(decoded.outcome, "ready_for_explicit_commit");
    if (decoded.outcome !== "ready_for_explicit_commit") return;
    assert.equal(decoded.readyForCommit.acceptedRevision, prepared.readyForCommit.acceptedRevision);
  });
});

// ---------------------------------------------------------------------------
// Terminal builders
// ---------------------------------------------------------------------------

describe("TA017 Terminal builders", () => {
  it("campaign completed — buildDevelopmentRunCampaignCompletedResult composes identity + completed[] and round-trips", () => {
    const plan = buildThreeTaskPlan();
    const completed = buildValidThreeCompletions(plan);
    const result = buildDevelopmentRunCampaignCompletedResult({
      planDigest: plan.planDigest,
      sourceRepositoryKey: plan.sourceRepositoryKey,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
      executionBaseRevision: completed[2].committedRevision,
      completed,
    });
    assert.equal(result.schemaVersion, DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION);
    assert.equal(result.outcome, "completed");
    assert.equal(result.completed.length, 3);
    assert.equal(result.completed, completed);

    const decoded = decodeDevelopmentRunResult(result);
    assert.equal(decoded.outcome, "completed");
  });

  it("commit failed — buildDevelopmentRunCommitFailedResult composes identity + commitWorkflowId + commitResult and round-trips", () => {
    const plan = buildThreeTaskPlan();
    const task = plan.tasks[0]!;
    const sourceRunTaskFirstExecutionRunId = uuidV4For(4001);
    const identity: DevelopmentRunAuthorityIdentity = {
      planDigest: plan.planDigest,
      sourceRepositoryKey: plan.sourceRepositoryKey,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
      executionBaseRevision: plan.planSourceRevision,
      taskKey: task.taskKey,
      definitionDigest: task.definitionDigest,
      sourceRunTaskWorkflowId: buildWorkflowId(plan.sourceRepositoryKey, task.taskKey),
      sourceRunTaskFirstExecutionRunId,
    };
    const commitWorkflowId = buildCommitWorkflowId(sourceRunTaskFirstExecutionRunId);
    const commitResult: CommitFailedResult = {
      outcome: "failed",
      commitFailureCode: "commit_ref_conflict",
      sourceWorkflowId: identity.sourceRunTaskWorkflowId,
      sourceFirstExecutionRunId: identity.sourceRunTaskFirstExecutionRunId,
    };

    const result = buildDevelopmentRunCommitFailedResult({
      identity,
      commitWorkflowId,
      commitResult,
    });
    assert.equal(result.outcome, "failed");
    assert.equal(result.kind, "commit");
    assert.equal(result.commitWorkflowId, commitWorkflowId);

    const decoded = decodeDevelopmentRunResult(result);
    assert.equal(decoded.outcome, "failed");
    if (decoded.outcome !== "failed" || decoded.kind !== "commit") return;
    assert.equal(decoded.commitResult.commitFailureCode, "commit_ref_conflict");
  });
});

// ---------------------------------------------------------------------------
// Eligibility projection
// ---------------------------------------------------------------------------

describe("TA017 Eligibility projection", () => {
  it("projectCompletionForEligibility only exposes taskKey + definitionDigest", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);
    const projected = projectCompletionForEligibility(c1);
    assert.deepEqual(Object.keys(projected).sort(), ["definitionDigest", "taskKey"]);
    assert.equal(projected.taskKey, c1.taskKey);
    assert.equal(projected.definitionDigest, c1.definitionDigest);
    assert.equal("commitWorkflowId" in projected, false);
    assert.equal("sourceRunTaskWorkflowId" in projected, false);
    assert.equal("acceptedRevision" in projected, false);
    assert.equal("committedRevision" in projected, false);
    assert.equal("planDigest" in projected, false);
  });

  it("selectEligibleTask accepts projected completions and picks the next deterministic task", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);
    const projected = [projectCompletionForEligibility(c1)];
    const selection = selectEligibleTask({ plan, completed: projected });
    assert.equal(selection.kind, "eligible");
    if (selection.kind !== "eligible") return;
    assert.equal(selection.task.taskKey, "t002");
  });

  it("selectEligibleTask returns none_eligible once every completion has been projected", () => {
    const plan = buildThreeTaskPlan();
    const completed = buildValidThreeCompletions(plan).map(projectCompletionForEligibility);
    const selection = selectEligibleTask({ plan, completed });
    assert.equal(selection.kind, "none_eligible");
  });
});

// ---------------------------------------------------------------------------
// CommitFailedResult provenance (common assertion before committed/failed branch)
// ---------------------------------------------------------------------------

describe("TA017 CommitTaskResult provenance assertion", () => {
  function expectedFromCausal(): {
    expected: import("../src/pure/commit-task-result-provenance.js").CommitTaskResultProvenanceExpected;
    sourceWorkflowId: string;
    sourceFirstExecutionRunId: string;
  } {
    const { proof } = buildCausalFixture();
    const sourceFirstExecutionRunId = proof.sourceRunTaskFirstExecutionRunId;
    return {
      sourceWorkflowId: proof.sourceRunTaskWorkflowId,
      sourceFirstExecutionRunId,
      expected: {
        sourceWorkflowId: proof.sourceRunTaskWorkflowId,
        sourceFirstExecutionRunId,
        actualCommitWorkflowId: buildCommitWorkflowId(sourceFirstExecutionRunId),
        selectedTaskKey: proof.selectedTaskKey,
        requestCorrelationId: proof.requestCorrelationId,
        expectedExecutionScopeKey: proof.expectedExecutionScopeKey,
      },
    };
  }

  it("failed — wrong sourceWorkflowId -> commit_identity_mismatch", () => {
    const { expected, sourceFirstExecutionRunId } = expectedFromCausal();
    const failed: CommitFailedResult = {
      outcome: "failed",
      commitFailureCode: "commit_failed_technical",
      sourceWorkflowId: "lewo:v1:foreign:t001",
      sourceFirstExecutionRunId,
    };
    assert.throws(
      () => assertCommitTaskResultProvenance(failed, expected),
      (e: unknown) =>
        e instanceof CommitTaskResultProvenanceError &&
        e.kind === "commit_identity_mismatch",
    );
  });

  it("failed — wrong sourceFirstExecutionRunId -> commit_identity_mismatch", () => {
    const { expected, sourceWorkflowId } = expectedFromCausal();
    const failed: CommitFailedResult = {
      outcome: "failed",
      commitFailureCode: "commit_failed_technical",
      sourceWorkflowId,
      sourceFirstExecutionRunId: uuidV4For(9999),
    };
    assert.throws(
      () => assertCommitTaskResultProvenance(failed, expected),
      (e: unknown) => e instanceof CommitTaskResultProvenanceError,
    );
  });

  it("failed — wrong optional taskKey -> commit_identity_mismatch", () => {
    const { expected, sourceWorkflowId, sourceFirstExecutionRunId } =
      expectedFromCausal();
    const failed: CommitFailedResult = {
      outcome: "failed",
      commitFailureCode: "commit_failed_technical",
      sourceWorkflowId,
      sourceFirstExecutionRunId,
      taskKey: "t999",
    };
    assert.throws(
      () => assertCommitTaskResultProvenance(failed, expected),
      (e: unknown) => e instanceof CommitTaskResultProvenanceError,
    );
  });

  it("failed — wrong optional requestCorrelationId -> commit_identity_mismatch", () => {
    const { expected, sourceWorkflowId, sourceFirstExecutionRunId } =
      expectedFromCausal();
    const failed: CommitFailedResult = {
      outcome: "failed",
      commitFailureCode: "commit_failed_technical",
      sourceWorkflowId,
      sourceFirstExecutionRunId,
      requestCorrelationId: uuidV4For(8888),
    };
    assert.throws(
      () => assertCommitTaskResultProvenance(failed, expected),
      (e: unknown) => e instanceof CommitTaskResultProvenanceError,
    );
  });

  it("failed — wrong optional executionScopeKey -> commit_identity_mismatch", () => {
    const { expected, sourceWorkflowId, sourceFirstExecutionRunId } =
      expectedFromCausal();
    const failed: CommitFailedResult = {
      outcome: "failed",
      commitFailureCode: "commit_failed_technical",
      sourceWorkflowId,
      sourceFirstExecutionRunId,
      executionScopeKey: brandExecutionScopeKey("B".repeat(52)),
    };
    assert.throws(
      () => assertCommitTaskResultProvenance(failed, expected),
      (e: unknown) => e instanceof CommitTaskResultProvenanceError,
    );
  });

  it("failed — only required source IDs matching -> accepted", () => {
    const { expected, sourceWorkflowId, sourceFirstExecutionRunId } =
      expectedFromCausal();
    const failed: CommitFailedResult = {
      outcome: "failed",
      commitFailureCode: "commit_ref_conflict",
      sourceWorkflowId,
      sourceFirstExecutionRunId,
    };
    assert.doesNotThrow(() => assertCommitTaskResultProvenance(failed, expected));
  });

  it("failed — all matching optional fields -> accepted", () => {
    const { expected, sourceWorkflowId, sourceFirstExecutionRunId } =
      expectedFromCausal();
    const failed: CommitFailedResult = {
      outcome: "failed",
      commitFailureCode: "commit_failed_technical",
      sourceWorkflowId,
      sourceFirstExecutionRunId,
      taskKey: expected.selectedTaskKey,
      requestCorrelationId: expected.requestCorrelationId,
      executionScopeKey: expected.expectedExecutionScopeKey,
    };
    assert.doesNotThrow(() => assertCommitTaskResultProvenance(failed, expected));
  });

  it("decode kind=commit rejects nested sourceWorkflowId mismatch", () => {
    const plan = buildThreeTaskPlan();
    const task = plan.tasks[0]!;
    const sourceRunTaskFirstExecutionRunId = uuidV4For(3002);
    const sourceRunTaskWorkflowId = buildWorkflowId(
      plan.sourceRepositoryKey,
      task.taskKey,
    );
    assert.throws(
      () =>
        decodeDevelopmentRunResult({
          schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
          outcome: "failed",
          kind: "commit",
          planDigest: plan.planDigest,
          sourceRepositoryKey: plan.sourceRepositoryKey,
          planSourceRevision: plan.planSourceRevision,
          sourcePlanLocator: plan.sourcePlanLocator,
          executionBaseRevision: plan.planSourceRevision,
          taskKey: task.taskKey,
          definitionDigest: task.definitionDigest,
          sourceRunTaskWorkflowId,
          sourceRunTaskFirstExecutionRunId,
          commitWorkflowId: buildCommitWorkflowId(sourceRunTaskFirstExecutionRunId),
          commitResult: {
            outcome: "failed",
            commitFailureCode: "commit_failed_technical",
            sourceWorkflowId: "lewo:v1:foreign:t001",
            sourceFirstExecutionRunId: sourceRunTaskFirstExecutionRunId,
          },
        }),
      (error: unknown) => error instanceof DecodeError,
    );
  });
});

// ---------------------------------------------------------------------------
// Initial vs continuation invocation discriminator (production path)
// ---------------------------------------------------------------------------

describe("TA017 classifyDevelopmentRunInvocation", () => {
  it("initial execution + initial payload -> accepted", () => {
    const plan = buildThreeTaskPlan();
    const classified = classifyDevelopmentRunInvocation({
      continuedFromExecutionRunId: undefined,
      rawPayload: {
        plan,
        executionBaseRevision: plan.planSourceRevision,
        runTaskRequestCorrelationId: uuidV4For(1),
        orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
        policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      },
    });
    assert.equal(classified.kind, "initial");
  });

  it("initial execution + checkpoint -> rejected", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);
    assert.throws(
      () =>
        classifyDevelopmentRunInvocation({
          continuedFromExecutionRunId: null,
          rawPayload: {
            schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
            plan,
            completed: [c1],
            executionBaseRevision: c1.committedRevision,
            orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
            policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
            status: "running",
          },
        }),
      (e: unknown) => e instanceof DevelopmentRunInvocationError,
    );
  });

  it("initial execution + any completed injection -> rejected", () => {
    assert.throws(
      () =>
        classifyDevelopmentRunInvocation({
          continuedFromExecutionRunId: undefined,
          rawPayload: {
            completed: [],
            runTaskRequestCorrelationId: uuidV4For(2),
            orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
            policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          },
        }),
      (e: unknown) => e instanceof DevelopmentRunInvocationError,
    );
  });

  it("continued execution + checkpoint -> accepted", () => {
    const plan = buildThreeTaskPlan();
    const [c1] = buildValidThreeCompletions(plan);
    const classified = classifyDevelopmentRunInvocation({
      continuedFromExecutionRunId: uuidV4For(42),
      rawPayload: {
        schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
        plan,
        completed: [c1],
        executionBaseRevision: c1.committedRevision,
        orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
        policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
        status: "running",
      },
    });
    assert.equal(classified.kind, "continuation");
    if (classified.kind === "continuation") {
      assert.equal(classified.checkpoint.completed.length, 1);
    }
  });

  it("continued execution + initial payload -> rejected", () => {
    const plan = buildThreeTaskPlan();
    assert.throws(
      () =>
        classifyDevelopmentRunInvocation({
          continuedFromExecutionRunId: uuidV4For(43),
          rawPayload: {
            plan,
            executionBaseRevision: plan.planSourceRevision,
            runTaskRequestCorrelationId: uuidV4For(3),
            orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
            policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          },
        }),
      (e: unknown) => e instanceof DevelopmentRunInvocationError,
    );
  });

  it("continued execution + malformed checkpoint -> rejected", () => {
    assert.throws(
      () =>
        classifyDevelopmentRunInvocation({
          continuedFromExecutionRunId: uuidV4For(44),
          rawPayload: {
            schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
            plan: {},
            completed: [],
            executionBaseRevision: treeRevisionFor(1),
            orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
            policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
            status: "running",
          },
        }),
      (e: unknown) => e instanceof DevelopmentRunInvocationError,
    );
  });
});

describe("TA017 cancelled-after-commit terminal", () => {
  it("buildDevelopmentRunCancelledAfterCommitResult round-trips through decoder", () => {
    const plan = buildThreeTaskPlan();
    const completed = buildValidThreeCompletions(plan).slice(0, 1);
    const result = buildDevelopmentRunCancelledAfterCommitResult({
      planDigest: plan.planDigest,
      sourceRepositoryKey: plan.sourceRepositoryKey,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
      executionBaseRevision: completed[0]!.committedRevision,
      completed,
    });
    assert.equal(result.outcome, "cancelled");
    assert.equal(result.kind, "after_commit");
    const decoded = decodeDevelopmentRunResult(result);
    assert.equal(decoded.outcome, "cancelled");
    if (decoded.outcome === "cancelled" && "kind" in decoded) {
      assert.equal(decoded.kind, "after_commit");
    }
  });
});
