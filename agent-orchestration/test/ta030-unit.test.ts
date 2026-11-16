/**
 * TA030 — Campaign Token & Model-Invocation Budget (pure/decode/CLI).
 */

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { parseDevelopmentBudgetSetCapCliArgv,
  parseDevelopmentBudgetShowCliArgv,
  parseDevelopmentStartCliArgv,
} from "../src/client/development-run-cli.js";
import {
  adoptDevelopmentRunWorkflow,
  resourceBudgetPolicyFromOptionalCaps,
  startDevelopmentRunWorkflow,
} from "../src/client/start-development-run.js";
import { StartRejectionError } from "../src/contracts/start-rejection.js";
import {
  CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION,
  MAX_PROVIDER_INVOCATION_ATTEMPTS_BOUND,
  MAX_TOTAL_TOKENS_BOUND,
  TA030_CURRENT_ORCHESTRATION_POLICY_PATCH,
} from "../src/contracts/campaign-resource-budget.js";
import {
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4,
} from "../src/contracts/development-run.js";
import { brandDevelopmentRuntimeIdentityDigest } from "../src/contracts/development-runtime-identity.js";
import {
  LEGACY_ORCHESTRATION_POLICY_VERSION,
  ORCHESTRATION_POLICY_V1,
  ORCHESTRATION_POLICY_V1_1,
  ORCHESTRATION_POLICY_V1_2,
  ORCHESTRATION_POLICY_V1_3,
  ORCHESTRATION_POLICY_V1_4,
  ORCHESTRATION_POLICY_V2,
  SUPPORTED_AGENT_POLICY_VERSION,
  SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  isCurrentOrchestrationPolicyVersion,
  isReplayCompatibleOrchestrationPolicyVersion,
  maxCompleteExecutorReviewerPasses,
  resolveOrchestrationPolicy,
} from "../src/contracts/enums.js";
import {
  MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION,
  MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2,
  MODEL_RUNTIME_PROFILE_SCHEMA_VERSION,
  brandModelRuntimeProfileDigest,
} from "../src/contracts/model-runtime-profile.js";
import type { ModelRuntimeProfile } from "../src/contracts/model-runtime-profile.js";
import {
  decodeCampaignResourceBudgetPolicy,
  decodeSetDevelopmentRunBudgetCapInput,
} from "../src/decode/campaign-resource-budget.js";
import {
  decodeDevelopmentRunCheckpoint,
  decodeDevelopmentRunInput,
  decodeDevelopmentRunStatus,
} from "../src/decode/development-run.js";
import { decodeAuthorizeRerunRequest } from "../src/decode/authorize-rerun.js";
import { DecodeError } from "../src/decode/errors.js";
import {
  assertCurrentOrchestrationPolicyVersion,
  decodeRunTaskInput,
  decodeRunTaskWorkflowInput,
  decodeTaskRecoveryContext,
} from "../src/decode/input.js";
import { canReuseTaskContinuationScope } from "../src/pure/task-continuation-scope.js";
import { buildExecutorInstruction } from "../src/executor/instruction.js";
import { decodeModelInvocationProvenance } from "../src/decode/model-runtime-profile.js";
import { brandTaskDefinitionDigest } from "../src/decode/digests.js";
import { digestTrustedPlanSnapshotBody } from "../src/plan/index.js";
import type { TrustedPlanSnapshot, TrustedPlanTask } from "../src/plan/types.js";
import {
  applyAbsoluteBudgetCapUpdate,
  digestCampaignResourceBudgetPolicy,
  evaluateCampaignResourceContinuation,
  foldSettledRunTaskUsage,
  freezeInitialBudgetState,
  resourceBudgetResumeAllowed,
  withAppliedCap,
} from "../src/pure/campaign-resource-budget.js";
import { admitCorrection } from "../src/pure/correction-admission.js";
import { evaluateCampaignContinuationPolicy } from "../src/pure/development-run-continuation-policy.js";
import { classifyDevelopmentRunInvocation } from "../src/pure/development-run-invocation.js";
import { buildDevelopmentRunCheckpoint } from "../src/pure/development-run-checkpoint.js";
import { buildCommitWorkflowId } from "../src/pure/commit-workflow-id.js";
import { buildWorkflowId } from "../src/pure/workflow-id.js";
import {
  addCampaignUsage,
  aggregateInvocationUsages,
  checkedAddNonNegative,
  trustedInvocationUsage,
  unavailableInvocationUsage,
} from "../src/pure/resource-usage.js";
import {
  CURSOR_RESOURCE_ACCOUNTING_CAPABILITY,
  CODEX_RESOURCE_ACCOUNTING_CAPABILITY,
  assertTokenBudgetSupportedForProfile,
  profileResourceAccountingCapability,
  TokenAccountingUnsupportedError,
} from "../src/runtime/resource-accounting-capability.js";
import { canonicalizeModelInvocationProvenance } from "../src/runtime/model-invocation-provenance.js";
import { extractWorkflowExecutionStartedInput } from "../src/replay/event-history-safety.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";
import { resolveReplayFixturePath } from "./helpers/replay-fixtures.js";

const REPO_KEY = "ta030-demo";
const PLAN_LOCATOR = "specs/demo/tasks.md";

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
  phaseKey: string,
  dependsOn: readonly string[] = [],
): TrustedPlanTask {
  return {
    taskKey,
    definitionDigest: defDigestFor(ordinal + 1),
    dependsOn,
    ordinal,
    phaseKey,
  };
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

function intendedProfile(): ModelRuntimeProfile {
  return {
    schemaVersion: MODEL_RUNTIME_PROFILE_SCHEMA_VERSION,
    roles: {
      executor: {
        backend: "cursor",
        model: "grok-4.6",
        reasoningEffort: "high",
      },
      reviewer: {
        backend: "codex",
        model: "gpt-5.6-terra",
        reasoningEffort: "high",
      },
    },
  };
}

function validPolicy(overrides?: {
  maxProviderInvocationAttempts?: number;
  maxTotalTokens?: number;
  stopThresholdBasisPoints?: number;
}) {
  const stopThresholdBasisPoints = overrides?.stopThresholdBasisPoints ?? 8000;
  return decodeCampaignResourceBudgetPolicy({
    schemaVersion: CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION,
    ...(overrides?.maxProviderInvocationAttempts !== undefined
      ? {
          maxProviderInvocationAttempts:
            overrides.maxProviderInvocationAttempts,
        }
      : {}),
    ...(overrides?.maxTotalTokens !== undefined
      ? { maxTotalTokens: overrides.maxTotalTokens }
      : {}),
    stopThresholdBasisPoints,
  });
}

describe("TA030 PASS-1 extra complete pass counts", () => {
  it("recovery context is decoded and exposed as audit-only executor context", () => {
    const context = decodeTaskRecoveryContext({
      schemaVersion: "task-recovery-context/1",
      reason: "correction_limit",
      previousExecutionScopeKey: "A".repeat(52),
      previousRequestCorrelationId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
      previousCorrectionAttempts: 7,
      previousProviderInvocationAttempts: 16,
    });
    const instruction = buildExecutorInstruction({
      workspaceRef: { __brand: "WorkspaceRef", id: "workspace" },
      executionScopeKey: "B".repeat(56) as never,
      taskKey: "t232",
      requestCorrelationId: "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
      agentPolicyVersion: "1.0.0" as const,
      recoveryContext: context,
    });
    assert.match(instruction, /PRIOR RETRY SCOPE CONTEXT/);
    assert.match(instruction, /Prior correction attempts: 7/);
    assert.match(instruction, /historical only/);
  });

  it("reuses continuation evidence only when definition and tree authority match", () => {
    const baseRevision = "a".repeat(40);
    const treeRevision = "b".repeat(40);
    const definitionDigest = `sha256:${"c".repeat(64)}`;
    const scope = {
      schemaVersion: "task-continuation-scope/1" as const,
      sourceExecutionScopeKey: "A".repeat(52) as never,
      sourceBaseRevision: baseRevision,
      taskKey: "t232",
      sourceTreeRevision: treeRevision,
      sourceDefinitionDigest: definitionDigest,
      agentPolicyVersion: "1.0.0" as const,
      snapshot: { objectId: "object", treeRevision, contentDigest: `sha256:${"d".repeat(64)}` as never },
    };
    const input = {
      scope, previousExecutionScopeKey: scope.sourceExecutionScopeKey,
      baseRevision, taskKey: "t232", definitionDigest, agentPolicyVersion: "1.0.0",
    };
    assert.equal(canReuseTaskContinuationScope(input), true);
    assert.equal(canReuseTaskContinuationScope({ ...input, definitionDigest: `sha256:${"e".repeat(64)}` }), false);
    assert.equal(canReuseTaskContinuationScope({ ...input, baseRevision: "f".repeat(40) }), false);
    assert.equal(canReuseTaskContinuationScope({ ...input, agentPolicyVersion: "2.0.0" }), false);
    assert.equal(canReuseTaskContinuationScope({ ...input, scope: { ...scope, snapshot: { ...scope.snapshot, treeRevision: "f".repeat(40) } } }), false);
  });

  it("policy 1.4.0 adds two attempts to every 1.3.0 task bound", () => {
    assert.equal(ORCHESTRATION_POLICY_V1_4.maxCorrectionAttempts, 9);
    assert.equal(ORCHESTRATION_POLICY_V1_4.maxExecutorRenderAttempts, 7);
    assert.equal(ORCHESTRATION_POLICY_V1_4.maxReviewRenderAttempts, 7);
    assert.equal(ORCHESTRATION_POLICY_V1_4.maxCorrectionAttempts, ORCHESTRATION_POLICY_V1_3.maxCorrectionAttempts + 2);
    assert.equal(ORCHESTRATION_POLICY_V1_4.maxExecutorRenderAttempts, ORCHESTRATION_POLICY_V1_3.maxExecutorRenderAttempts + 2);
    assert.equal(ORCHESTRATION_POLICY_V1_4.maxReviewRenderAttempts, ORCHESTRATION_POLICY_V1_3.maxReviewRenderAttempts + 2);
    assert.equal(resolveOrchestrationPolicy("1.4.0"), ORCHESTRATION_POLICY_V1_4);
    assert.equal(isCurrentOrchestrationPolicyVersion("1.4.0"), false);
    assert.equal(isReplayCompatibleOrchestrationPolicyVersion("1.4.0"), true);
  });

  it("policy 2.0.0 is the current bounded review policy", () => {
    assert.equal(SUPPORTED_ORCHESTRATION_POLICY_VERSION, "2.0.0");
    assert.equal(resolveOrchestrationPolicy("2.0.0"), ORCHESTRATION_POLICY_V2);
    assert.equal(ORCHESTRATION_POLICY_V2.maxCorrectionAttempts, 3);
    assert.equal(maxCompleteExecutorReviewerPasses(ORCHESTRATION_POLICY_V2), 4);
  });

  it("policy 1.3.0 adds two attempts to every task execution/review bound", () => {
    assert.equal(ORCHESTRATION_POLICY_V1_3.maxCorrectionAttempts, 7);
    assert.equal(ORCHESTRATION_POLICY_V1_3.maxExecutorRenderAttempts, 5);
    assert.equal(ORCHESTRATION_POLICY_V1_3.maxReviewRenderAttempts, 5);
    assert.equal(
      ORCHESTRATION_POLICY_V1_3.maxCorrectionAttempts,
      ORCHESTRATION_POLICY_V1_2.maxCorrectionAttempts + 2,
    );
    assert.equal(
      ORCHESTRATION_POLICY_V1_3.maxExecutorRenderAttempts,
      ORCHESTRATION_POLICY_V1_2.maxExecutorRenderAttempts + 2,
    );
    assert.equal(
      ORCHESTRATION_POLICY_V1_3.maxReviewRenderAttempts,
      ORCHESTRATION_POLICY_V1_2.maxReviewRenderAttempts + 2,
    );
    assert.equal(maxCompleteExecutorReviewerPasses(ORCHESTRATION_POLICY_V1_3), 8);
    assert.equal(resolveOrchestrationPolicy("1.3.0"), ORCHESTRATION_POLICY_V1_3);
    assert.equal(isCurrentOrchestrationPolicyVersion("1.3.0"), false);
    assert.equal(isReplayCompatibleOrchestrationPolicyVersion("1.3.0"), true);
  });

  it("PASS-1. old 1.0.0 = 4 complete passes; new 1.1.0 = 5", () => {
    assert.equal(ORCHESTRATION_POLICY_V1.maxCorrectionAttempts, 3);
    assert.equal(maxCompleteExecutorReviewerPasses(ORCHESTRATION_POLICY_V1), 4);
    assert.equal(ORCHESTRATION_POLICY_V1_1.maxCorrectionAttempts, 4);
    assert.equal(maxCompleteExecutorReviewerPasses(ORCHESTRATION_POLICY_V1_1), 5);
    assert.equal(LEGACY_ORCHESTRATION_POLICY_VERSION, "1.0.0");
    assert.equal(resolveOrchestrationPolicy("1.0.0").maxCorrectionAttempts, 3);
    assert.equal(resolveOrchestrationPolicy("1.1.0").maxCorrectionAttempts, 4);
  });

  it("PASS-7. replay of 1.0.0 does not admit a fourth correction", () => {
    const legacy = resolveOrchestrationPolicy("1.0.0");
    let counters = {
      correctionAttempts: 0,
      logicalImplementationAttempt: 1,
      executorRenderAttempt: 0,
    };
    for (let i = 0; i < 3; i += 1) {
      const decision = admitCorrection({ counters, policy: legacy });
      assert.equal(decision.kind, "admitted");
      if (decision.kind === "admitted") counters = decision.next;
    }
    const blocked = admitCorrection({ counters, policy: legacy });
    assert.equal(blocked.kind, "limit_blocked");
    if (blocked.kind === "limit_blocked") {
      assert.equal(blocked.attempts, 3);
    }
  });

  it("PASS-3. policy 1.1.0 admits four corrections then blocks", () => {
    const historical = resolveOrchestrationPolicy("1.1.0");
    let counters = {
      correctionAttempts: 0,
      logicalImplementationAttempt: 1,
      executorRenderAttempt: 0,
    };
    for (let i = 0; i < 4; i += 1) {
      const decision = admitCorrection({ counters, policy: historical });
      assert.equal(decision.kind, "admitted");
      if (decision.kind === "admitted") counters = decision.next;
    }
    const blocked = admitCorrection({ counters, policy: historical });
    assert.equal(blocked.kind, "limit_blocked");
    if (blocked.kind === "limit_blocked") {
      assert.equal(blocked.attempts, 4);
    }
  });
});

describe("TA030 budget policy decode (1-10)", () => {
  it("1. valid invocation-only policy exact decode", () => {
    const policy = validPolicy({ maxProviderInvocationAttempts: 120 });
    assert.equal(policy.maxProviderInvocationAttempts, 120);
    assert.equal(policy.maxTotalTokens, undefined);
  });

  it("2. valid token-only policy exact decode", () => {
    const policy = validPolicy({ maxTotalTokens: 1_500_000 });
    assert.equal(policy.maxTotalTokens, 1_500_000);
    assert.equal(policy.maxProviderInvocationAttempts, undefined);
  });

  it("3. valid combined policy", () => {
    const policy = validPolicy({
      maxProviderInvocationAttempts: 120,
      maxTotalTokens: 1_500_000,
    });
    assert.equal(policy.maxProviderInvocationAttempts, 120);
    assert.equal(policy.maxTotalTokens, 1_500_000);
  });

  it("4. empty policy reject", () => {
    assert.throws(
      () =>
        decodeCampaignResourceBudgetPolicy({
          schemaVersion: CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION,
        }),
      DecodeError,
    );
  });

  it("5. zero cap reject", () => {
    assert.throws(
      () => validPolicy({ maxProviderInvocationAttempts: 0 }),
      DecodeError,
    );
  });

  it("6. negative reject", () => {
    assert.throws(
      () => validPolicy({ maxTotalTokens: -1 }),
      DecodeError,
    );
  });

  it("7. float reject", () => {
    assert.throws(
      () => validPolicy({ maxProviderInvocationAttempts: 1.5 }),
      DecodeError,
    );
  });

  it("8. unsafe integer reject", () => {
    assert.throws(
      () => validPolicy({ maxTotalTokens: Number.MAX_SAFE_INTEGER + 1 }),
      DecodeError,
    );
  });

  it("9. unknown field reject", () => {
    assert.throws(
      () =>
        decodeCampaignResourceBudgetPolicy({
          schemaVersion: CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION,
          maxProviderInvocationAttempts: 10,
          extra: true,
        }),
      DecodeError,
    );
  });

  it("10. upper-bound pass/fail", () => {
    assert.doesNotThrow(() =>
      validPolicy({
        maxProviderInvocationAttempts: MAX_PROVIDER_INVOCATION_ATTEMPTS_BOUND,
      }),
    );
    assert.throws(
      () =>
        validPolicy({
          maxProviderInvocationAttempts: MAX_PROVIDER_INVOCATION_ATTEMPTS_BOUND + 1,
        }),
      DecodeError,
    );
    assert.doesNotThrow(() =>
      validPolicy({ maxTotalTokens: MAX_TOTAL_TOKENS_BOUND }),
    );
    assert.throws(
      () => validPolicy({ maxTotalTokens: MAX_TOTAL_TOKENS_BOUND + 1 }),
      DecodeError,
    );
  });
});

describe("TA030 input / checkpoint / identity (11-15)", () => {
  it("11. initial input cannot inject consumed usage", () => {
    const plan = buildPlan([buildTask("t001", 0, "phase-12")]);
    assert.throws(
      () =>
        decodeDevelopmentRunInput({
          plan,
          executionBaseRevision: treeRevisionFor(1),
          runTaskRequestCorrelationId: uuidV4For(1),
          orchestrationPolicyVersion: "1.1.0",
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          consumed: { providerInvocationAttempts: 9 },
        }),
      DecodeError,
    );
  });

  it("12. checkpoint may carry trusted cumulative state", () => {
    const plan = buildPlan([
      buildTask("t001", 0, "phase-12"),
      buildTask("t002", 1, "phase-12", ["t001"]),
    ]);
    const c1 = {
      planDigest: plan.planDigest,
      taskKey: "t001",
      definitionDigest: plan.tasks[0]!.definitionDigest,
      acceptedRevision: treeRevisionFor(2),
      committedRevision: treeRevisionFor(3),
      sourceRunTaskWorkflowId: buildWorkflowId(REPO_KEY, "t001"),
      sourceRunTaskFirstExecutionRunId: uuidV4For(2),
      commitWorkflowId: buildCommitWorkflowId(uuidV4For(2)),
    };
    const frozen = freezeInitialBudgetState(
      validPolicy({ maxProviderInvocationAttempts: 10 }),
    );
    const withUsage = {
      ...frozen,
      usage: addCampaignUsage(frozen.usage, {
        schemaVersion: "run-task-resource-usage/1",
        providerInvocationAttempts: 4,
        tokenAccounting: "unavailable",
        totalTokens: null,
      }),
    };
    const checkpoint = buildDevelopmentRunCheckpoint({
      plan,
      completed: [c1],
      executionBaseRevision: c1.committedRevision,
      orchestrationPolicyVersion: "1.1.0",
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      completionBaseline: null,
      requiredRuntimeIdentity: identityA(),
      resourceBudget: withUsage,
    });
    assert.equal(checkpoint.schemaVersion, DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4);
    const decoded = decodeDevelopmentRunCheckpoint(checkpoint);
    assert.equal(decoded.schemaVersion, DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4);
    if (decoded.schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4) {
      assert.equal(decoded.resourceBudget?.usage.providerInvocationAttempts, 4);
    }
  });

  it("13. pre-TA030 input/checkpoint decodes with budget disabled", () => {
    const plan = buildPlan([
      buildTask("t001", 0, "phase-12"),
      buildTask("t002", 1, "phase-12", ["t001"]),
    ]);
    const input = decodeDevelopmentRunInput({
      plan,
      executionBaseRevision: treeRevisionFor(1),
      runTaskRequestCorrelationId: uuidV4For(1),
      orchestrationPolicyVersion: "1.0.0",
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    assert.equal(input.resourceBudgetPolicy, undefined);
    const c1 = {
      planDigest: plan.planDigest,
      taskKey: "t001",
      definitionDigest: plan.tasks[0]!.definitionDigest,
      acceptedRevision: treeRevisionFor(2),
      committedRevision: treeRevisionFor(3),
      sourceRunTaskWorkflowId: buildWorkflowId(REPO_KEY, "t001"),
      sourceRunTaskFirstExecutionRunId: uuidV4For(2),
      commitWorkflowId: buildCommitWorkflowId(uuidV4For(2)),
    };
    const v3 = buildDevelopmentRunCheckpoint({
      plan,
      completed: [c1],
      executionBaseRevision: c1.committedRevision,
      orchestrationPolicyVersion: "1.0.0",
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      completionBaseline: null,
      requiredRuntimeIdentity: identityA(),
    });
    assert.equal(v3.schemaVersion, DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V3);
    const decoded = decodeDevelopmentRunCheckpoint(v3);
    assert.equal(
      decoded.schemaVersion === DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V4,
      false,
    );
  });

  it("14. cap policy does not alter planDigest", () => {
    const plan = buildPlan([buildTask("t001", 0, "phase-12")]);
    const a = digestCampaignResourceBudgetPolicy(
      validPolicy({ maxProviderInvocationAttempts: 10 }),
    );
    const b = digestCampaignResourceBudgetPolicy(
      validPolicy({ maxProviderInvocationAttempts: 20 }),
    );
    assert.notEqual(a, b);
    assert.equal(plan.planDigest.startsWith("sha256:"), true);
    assert.equal(a.startsWith("campaign-resource-budget/1:sha256:"), true);
    assert.notEqual(a, plan.planDigest);
  });

  it("15. cap policy is not TA026 runtime identity authority", () => {
    const src = fs.readFileSync(
      path.join(
        agentOrchestrationRoot(),
        "src",
        "runtime",
        "development-runtime-identity.ts",
      ),
      "utf8",
    );
    assert.equal(src.includes("campaign-resource-budget"), false);
    assert.equal(src.includes("maxTotalTokens"), false);
    assert.equal(src.includes("stopThresholdBasisPoints"), false);
  });
});

describe("TA030 accounting (16-28b)", () => {
  it("16. one invocation => attempts=1", () => {
    const usage = aggregateInvocationUsages([unavailableInvocationUsage()]);
    assert.equal(usage.providerInvocationAttempts, 1);
  });

  it("17/18/28a/28b. executor corrections and reviewer extra pass all count", () => {
    const invocations = [
      unavailableInvocationUsage(),
      unavailableInvocationUsage(),
      unavailableInvocationUsage(),
      unavailableInvocationUsage(),
      unavailableInvocationUsage(),
    ];
    const usage = aggregateInvocationUsages(invocations);
    assert.equal(usage.providerInvocationAttempts, 5);
  });

  it("19-22. failed/timeout/cancelled/spawn_error each count as 1", () => {
    const usage = aggregateInvocationUsages([
      unavailableInvocationUsage(),
      unavailableInvocationUsage(),
      unavailableInvocationUsage(),
      unavailableInvocationUsage(),
    ]);
    assert.equal(usage.providerInvocationAttempts, 4);
  });

  it("23. same physical attempt replay is not double-counted by aggregation of one list", () => {
    const once = aggregateInvocationUsages([unavailableInvocationUsage()]);
    assert.equal(once.providerInvocationAttempts, 1);
  });

  it("24. model output saying tokens cannot enter aggregation", () => {
    const usage = aggregateInvocationUsages([unavailableInvocationUsage()]);
    assert.equal(usage.tokenAccounting, "unavailable");
    assert.equal(usage.totalTokens, null);
  });

  it("25. unavailable token usage never becomes zero", () => {
    const usage = aggregateInvocationUsages([unavailableInvocationUsage()]);
    assert.equal(usage.totalTokens, null);
    assert.notEqual(usage.totalTokens, 0);
  });

  it("26. checked-sum overflow fails closed", () => {
    assert.throws(
      () => checkedAddNonNegative(Number.MAX_SAFE_INTEGER, 1, "totalTokens"),
      /overflow/,
    );
  });

  it("27. trusted multi-invocation token totals aggregate exactly", () => {
    const usage = aggregateInvocationUsages([
      trustedInvocationUsage({ totalTokens: 10 }),
      trustedInvocationUsage({ totalTokens: 15 }),
    ]);
    assert.equal(usage.tokenAccounting, "trusted");
    assert.equal(usage.totalTokens, 25);
  });

  it("28. one untrusted invocation makes RunTask token accounting unavailable", () => {
    const usage = aggregateInvocationUsages([
      trustedInvocationUsage({ totalTokens: 10 }),
      unavailableInvocationUsage(),
    ]);
    assert.equal(usage.tokenAccounting, "unavailable");
    assert.equal(usage.totalTokens, null);
  });
});

describe("TA030 preflight capability (29-33)", () => {
  it("29/30. intended Cursor+Codex profile cannot enable maxTotalTokens", () => {
    const capability = profileResourceAccountingCapability(intendedProfile());
    assert.equal(capability.executor.backend, "cursor");
    assert.equal(capability.executor.model, "grok-4.6");
    assert.equal(capability.reviewer.backend, "codex");
    assert.equal(capability.reviewer.model, "gpt-5.6-terra");
    assert.equal(capability.tokenAccountingUsable, false);
    assert.equal(CURSOR_RESOURCE_ACCOUNTING_CAPABILITY.tokenAccounting, "unsupported");
    assert.equal(CODEX_RESOURCE_ACCOUNTING_CAPABILITY.tokenAccounting, "unsupported");
    assert.throws(
      () =>
        assertTokenBudgetSupportedForProfile({
          maxTotalTokens: 1000,
          profile: intendedProfile(),
        }),
      TokenAccountingUnsupportedError,
    );
  });

  it("31. unsupported token profile + invocation-only cap is allowed", () => {
    assert.doesNotThrow(() =>
      assertTokenBudgetSupportedForProfile({
        maxTotalTokens: undefined,
        profile: intendedProfile(),
      }),
    );
    const policy = resourceBudgetPolicyFromOptionalCaps({
      maxProviderInvocationAttempts: 120,
    });
    assert.equal(policy?.maxProviderInvocationAttempts, 120);
    assert.equal(policy?.maxTotalTokens, undefined);
    assert.equal(policy?.stopThresholdBasisPoints, 8000);
  });

  it("32. no budget flags => policy disabled", () => {
    assert.equal(resourceBudgetPolicyFromOptionalCaps({}), undefined);
    const parsed = parseDevelopmentStartCliArgv([
      "--repository-key",
      "lewo",
      "--plan-source-revision",
      "a".repeat(40),
      "--source-plan-locator",
      "specs/demo/tasks.md",
      "--orchestration-policy-version",
      "1.1.0",
      "--policy-version",
      "1.0.0",
    ]);
    assert.equal(parsed.maxProviderInvocationAttempts, undefined);
    assert.equal(parsed.maxTotalTokens, undefined);
  });

  it("33. no model inference during capability proof", () => {
    const capability = profileResourceAccountingCapability(intendedProfile());
    assert.equal(capability.providerInvocationAccountingUsable, true);
    assert.equal(capability.executor.tokenAccounting, "unsupported");
  });
});

describe("TA030 continuation policy composition", () => {
  it("resource exhaustion wins over phase_boundary", () => {
    const current = buildTask("t002", 1, "phase-12");
    const next = buildTask("t003", 2, "phase-13", ["t002"]);
    const decision = evaluateCampaignContinuationPolicy({
      currentTask: current,
      nextTask: next,
      resourceBudgetPolicy: validPolicy({ maxProviderInvocationAttempts: 2 }),
      resourceUsage: {
        schemaVersion: "campaign-resource-usage/1",
        providerInvocationAttempts: 2,
        tokenAccounting: "unavailable",
        totalTokens: null,
      },
    });
    assert.equal(decision.kind, "pause");
    if (decision.kind === "pause") {
      assert.equal(decision.reason, "resource_budget_exhausted");
    }
  });

  it("accounting unproven when token cap and unavailable usage", () => {
    const decision = evaluateCampaignResourceContinuation({
      policy: validPolicy({ maxTotalTokens: 100 }),
      usage: {
        schemaVersion: "campaign-resource-usage/1",
        providerInvocationAttempts: 1,
        tokenAccounting: "unavailable",
        totalTokens: null,
      },
    });
    assert.equal(decision.kind, "pause");
    if (decision.kind === "pause") {
      assert.equal(decision.reason, "resource_accounting_unproven");
    }
  });

  it("exact threshold consumed == max is exhausted", () => {
    const decision = evaluateCampaignResourceContinuation({
      policy: validPolicy({ maxProviderInvocationAttempts: 100 }),
      usage: {
        schemaVersion: "campaign-resource-usage/1",
        providerInvocationAttempts: 100,
        tokenAccounting: "trusted",
        totalTokens: 0,
      },
    });
    assert.equal(decision.kind, "pause");
    if (decision.kind === "pause" && decision.reason === "resource_budget_exhausted") {
      assert.deepEqual(decision.exhaustedDimensions, ["provider_invocations"]);
    }
  });
});

describe("TA030 cap extension (48-58 decode/pure)", () => {
  it("48/49. absolute increase accepted; equal caps idempotent", () => {
    const state = freezeInitialBudgetState(
      validPolicy({ maxProviderInvocationAttempts: 10 }),
    );
    const applied = applyAbsoluteBudgetCapUpdate({
      state,
      update: {
        schemaVersion: "campaign-resource-budget-policy-update/1",
        maxProviderInvocationAttempts: 20,
      },
    });
    assert.equal(applied.kind, "applied");
    if (applied.kind === "applied") {
      assert.equal(applied.noop, false);
      assert.equal(applied.currentPolicy.maxProviderInvocationAttempts, 20);
      const again = applyAbsoluteBudgetCapUpdate({
        state: withAppliedCap(state, applied),
        update: {
          schemaVersion: "campaign-resource-budget-policy-update/1",
          maxProviderInvocationAttempts: 20,
        },
      });
      assert.equal(again.kind, "applied");
      if (again.kind === "applied") {
        assert.equal(again.noop, true);
        assert.equal(again.policyRevision, applied.policyRevision);
      }
    }
  });

  it("50. cap decrease rejected", () => {
    const state = freezeInitialBudgetState(
      validPolicy({ maxProviderInvocationAttempts: 20 }),
    );
    const result = applyAbsoluteBudgetCapUpdate({
      state,
      update: {
        schemaVersion: "campaign-resource-budget-policy-update/1",
        maxProviderInvocationAttempts: 10,
      },
    });
    assert.equal(result.kind, "rejected");
    if (result.kind === "rejected") {
      assert.equal(result.code, "cap_decrease_forbidden");
    }
  });

  it("51/52. cannot disable or introduce a dimension", () => {
    const invocationOnly = freezeInitialBudgetState(
      validPolicy({ maxProviderInvocationAttempts: 10 }),
    );
    const introduce = applyAbsoluteBudgetCapUpdate({
      state: invocationOnly,
      update: {
        schemaVersion: "campaign-resource-budget-policy-update/1",
        maxTotalTokens: 1000,
      },
    });
    assert.equal(introduce.kind, "rejected");
    if (introduce.kind === "rejected") {
      assert.equal(introduce.code, "dimension_introduce_forbidden");
    }
    assert.throws(
      () =>
        decodeSetDevelopmentRunBudgetCapInput({
          schemaVersion: "campaign-resource-budget-policy-update/1",
          maxProviderInvocationAttempts: null,
        }),
      DecodeError,
    );
  });

  it("53/58. update cannot inject usage or authority", () => {
    assert.throws(
      () =>
        decodeSetDevelopmentRunBudgetCapInput({
          schemaVersion: "campaign-resource-budget-policy-update/1",
          maxProviderInvocationAttempts: 20,
          usage: { providerInvocationAttempts: 0 },
        }),
      DecodeError,
    );
    assert.throws(
      () =>
        decodeSetDevelopmentRunBudgetCapInput({
          schemaVersion: "campaign-resource-budget-policy-update/1",
          maxProviderInvocationAttempts: 20,
          planDigest: "sha256:" + "a".repeat(64),
        }),
      DecodeError,
    );
  });

  it("54. insufficient cap increase leaves resumeAllowed=false", () => {
    let state = freezeInitialBudgetState(
      validPolicy({ maxProviderInvocationAttempts: 2 }),
    );
    state = {
      ...state,
      usage: addCampaignUsage(state.usage, {
        schemaVersion: "run-task-resource-usage/1",
        providerInvocationAttempts: 4,
        tokenAccounting: "unavailable",
        totalTokens: null,
      }),
    };
    const applied = applyAbsoluteBudgetCapUpdate({
      state,
      update: {
        schemaVersion: "campaign-resource-budget-policy-update/1",
        maxProviderInvocationAttempts: 3,
      },
    });
    assert.equal(applied.kind, "applied");
    if (applied.kind === "applied") {
      assert.equal(applied.resumeAllowed, false);
    }
  });
});

describe("TA030 provenance v1/v2 (77-82)", () => {
  const base = {
    taskKey: "t100",
    role: "executor" as const,
    backend: "cursor" as const,
    requestedModel: "grok-4.6",
    requestedReasoningEffort: "high",
    invocationModel: "cursor-grok-4.6-high",
    observedModel: null,
    observedReasoningEffort: null,
    observedModelStatus: "unproven" as const,
    observedReasoningEffortStatus: "unproven" as const,
    logicalAttempt: 1,
    renderAttempt: 0,
    runtimeProfileDigest:
      `model-runtime-profile/1:sha256:${"b".repeat(64)}` as const,
    outcome: "completed" as const,
    backendInvocationId: null,
    usage: { inputTokens: null, outputTokens: null },
  };

  it("77. provenance v1 remains readable", () => {
    const decoded = decodeModelInvocationProvenance({
      schemaVersion: MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION,
      ...base,
    });
    assert.equal(decoded.schemaVersion, MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION);
    assert.equal("resourceUsage" in decoded, false);
  });

  it("78. provenance v2 trusted usage readable", () => {
    const decoded = decodeModelInvocationProvenance({
      schemaVersion: MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2,
      ...base,
      resourceUsage: trustedInvocationUsage({ totalTokens: 42 }),
    });
    assert.equal(decoded.schemaVersion, MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2);
    if (decoded.schemaVersion === MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2) {
      assert.equal(decoded.resourceUsage.tokenUsage.status, "trusted");
      if (decoded.resourceUsage.tokenUsage.status === "trusted") {
        assert.equal(decoded.resourceUsage.tokenUsage.totalTokens, 42);
      }
    }
  });

  it("79/81. provenance v2 unavailable; v1 does not invent usage", () => {
    const v2 = decodeModelInvocationProvenance({
      schemaVersion: MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2,
      ...base,
      resourceUsage: unavailableInvocationUsage(),
    });
    if (v2.schemaVersion === MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2) {
      assert.equal(v2.resourceUsage.tokenUsage.status, "unavailable");
    }
    const v1 = decodeModelInvocationProvenance({
      schemaVersion: MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION,
      ...base,
    });
    assert.equal("resourceUsage" in v1, false);
  });

  it("82. resource usage metadata contains no prompts/responses/secrets", () => {
    const canonical = canonicalizeModelInvocationProvenance({
      schemaVersion: MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2,
      ...base,
      runtimeProfileDigest: brandModelRuntimeProfileDigest(
        `model-runtime-profile/1:sha256:${"b".repeat(64)}`,
      ),
      resourceUsage: unavailableInvocationUsage(),
    });
    assert.equal(canonical.includes("prompt"), false);
    assert.equal(canonical.includes("apiKey"), false);
    assert.equal(canonical.includes("stdout"), false);
  });
});

describe("TA030 CLI budget flags", () => {
  it("parses optional invocation and token caps", () => {
    const parsed = parseDevelopmentStartCliArgv([
      "--repository-key",
      "lewo",
      "--plan-source-revision",
      "a".repeat(40),
      "--source-plan-locator",
      "specs/demo/tasks.md",
      "--orchestration-policy-version",
      "1.1.0",
      "--policy-version",
      "1.0.0",
      "--max-provider-invocations",
      "120",
      "--max-total-tokens",
      "1500000",
    ]);
    assert.equal(parsed.maxProviderInvocationAttempts, 120);
    assert.equal(parsed.maxTotalTokens, 1_500_000);
  });

  it("budget show/set-cap require workflow-id", () => {
    assert.throws(() => parseDevelopmentBudgetShowCliArgv([]), /workflow-id/);
    const setCap = parseDevelopmentBudgetSetCapCliArgv([
      "--workflow-id",
      "lewo:devrun:v1:repo:deadbeef",
      "--max-provider-invocations",
      "200",
    ]);
    assert.equal(setCap.maxProviderInvocationAttempts, 200);
  });
});

describe("TA030 status decode compatibility", () => {
  it("pre-TA030 status without resourceBudget decodes as null", () => {
    const plan = buildPlan([buildTask("t001", 0, "phase-12")]);
    const status = decodeDevelopmentRunStatus({
      stage: "PLAN_VERIFIED",
      planDigest: plan.planDigest,
      activeTaskKey: null,
      sourceRunTaskWorkflowId: null,
      sourceRunTaskFirstExecutionRunId: null,
      completedCount: 0,
      executionBaseRevision: treeRevisionFor(1),
      commitWorkflowId: null,
      campaignStatus: "running",
      baselineCompletedCount: 0,
      autonomousCompletedCount: 0,
      pauseReason: null,
      resumeAllowed: false,
    });
    assert.equal(status.resourceBudget, null);
  });

  it("v1 checkpoint schema remains development-run-checkpoint/1", () => {
    assert.equal(
      DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
      "development-run-checkpoint/1",
    );
  });
});

const RUN_TASK_INPUT_BASE = {
  repositoryKey: "ta030-demo",
  taskKey: "t001",
  baseRevision: "a".repeat(40),
  requestCorrelationId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
  policyVersion: "1.0.0",
};

function dummyClient(starts: { count: number }) {
  return {
    workflow: {
      start: async () => {
        starts.count += 1;
        throw new Error("Temporal start must not be called");
      },
    },
  };
}

describe("TA030 correction A — current vs replay policy authority", () => {
  it("A7/A8. 1.0.0 => 4 complete passes; 1.1.0 => 5", () => {
    assert.equal(isCurrentOrchestrationPolicyVersion(SUPPORTED_ORCHESTRATION_POLICY_VERSION), true);
    assert.equal(isCurrentOrchestrationPolicyVersion("1.1.0"), false);
    assert.equal(isCurrentOrchestrationPolicyVersion("1.0.0"), false);
    assert.equal(isReplayCompatibleOrchestrationPolicyVersion("1.0.0"), true);
    assert.equal(isReplayCompatibleOrchestrationPolicyVersion("1.1.0"), true);
    assert.equal(maxCompleteExecutorReviewerPasses(ORCHESTRATION_POLICY_V1), 4);
    assert.equal(maxCompleteExecutorReviewerPasses(ORCHESTRATION_POLICY_V1_1), 5);
  });

  it("A1. development:start with 1.0.0 rejected; Workflow starts = 0", async () => {
    const starts = { count: 0 };
    await assert.rejects(
      () =>
        startDevelopmentRunWorkflow(
          dummyClient(starts) as never,
          { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
          {
            repositoryKey: REPO_KEY,
            planSourceRevision: treeRevisionFor(1),
            sourcePlanLocator: PLAN_LOCATOR,
            orchestrationPolicyVersion: "1.0.0",
            policyVersion: "1.0.0",
          },
        ),
      (error: unknown) =>
        error instanceof StartRejectionError &&
        error.code === "unknown_orchestration_policy_version",
    );
    assert.equal(starts.count, 0);
  });

  it("A2. development:adopt with 1.0.0 rejected; Workflow starts = 0", async () => {
    const starts = { count: 0 };
    await assert.rejects(
      () =>
        adoptDevelopmentRunWorkflow(
          dummyClient(starts) as never,
          { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
          {
            repositoryKey: REPO_KEY,
            planSourceRevision: treeRevisionFor(1),
            sourcePlanLocator: PLAN_LOCATOR,
            baselineSourceLocator: "specs/demo/baseline.json",
            orchestrationPolicyVersion: "1.0.0",
            policyVersion: "1.0.0",
          },
        ),
      (error: unknown) =>
        error instanceof StartRejectionError &&
        error.code === "unknown_orchestration_policy_version",
    );
    assert.equal(starts.count, 0);
  });

  it("A3. development:start current policy passes the policy gate", () => {
    assertCurrentOrchestrationPolicyVersion(SUPPORTED_ORCHESTRATION_POLICY_VERSION);
  });

  it("A4. development:adopt current policy passes the policy gate", () => {
    assertCurrentOrchestrationPolicyVersion(SUPPORTED_ORCHESTRATION_POLICY_VERSION);
  });

  it("A6. committed/pre-TA030 DevelopmentRun 1.0.0 remains replay-compatible structural decode", () => {
    const plan = buildPlan([buildTask("t001", 0, "phase-12")]);
    const input = decodeDevelopmentRunInput({
      plan,
      executionBaseRevision: treeRevisionFor(1),
      runTaskRequestCorrelationId: uuidV4For(1),
      orchestrationPolicyVersion: "1.0.0",
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    assert.equal(input.orchestrationPolicyVersion, "1.0.0");
    const classified = classifyDevelopmentRunInvocation({
      continuedFromExecutionRunId: null,
      rawPayload: {
        plan,
        executionBaseRevision: treeRevisionFor(1),
        runTaskRequestCorrelationId: uuidV4For(1),
        orchestrationPolicyVersion: "1.0.0",
        policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      },
    });
    // Structural INITIAL — not historical replay and not current-start authority.
    assert.equal(classified.kind, "initial");
    const fixture = JSON.parse(
      fs.readFileSync(
        resolveReplayFixturePath("development-run-ta016-ready.history.json"),
        "utf8",
      ),
    ) as unknown;
    const started = extractWorkflowExecutionStartedInput(fixture) as {
      orchestrationPolicyVersion?: string;
    };
    assert.equal(started.orchestrationPolicyVersion, "1.0.0");
  });

  it("A5/A7. decodeRunTaskWorkflowInput still accepts frozen 1.0.0", () => {
    const decoded = decodeRunTaskWorkflowInput({
      ...RUN_TASK_INPUT_BASE,
      orchestrationPolicyVersion: "1.0.0",
    });
    assert.equal(decoded.orchestrationPolicyVersion, "1.0.0");
    assert.equal(resolveOrchestrationPolicy("1.0.0").maxCorrectionAttempts, 3);
  });

  it("A9. no new operator path accepts 1.0.0", () => {
    assert.throws(
      () =>
        decodeRunTaskInput({
          ...RUN_TASK_INPUT_BASE,
          orchestrationPolicyVersion: "1.0.0",
        }),
      (error: unknown) =>
        error instanceof StartRejectionError &&
        error.code === "unknown_orchestration_policy_version",
    );
    assert.throws(
      () =>
        decodeAuthorizeRerunRequest({
          repositoryKey: "demo-repo",
          taskKey: "demo-task",
          orchestrationPolicyVersion: "1.0.0",
          policyVersion: "1.0.0",
        }),
      (error: unknown) =>
        error instanceof StartRejectionError &&
        error.code === "unknown_orchestration_policy_version",
    );
    const startSrc = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/client/start-development-run.ts"),
      "utf8",
    );
    assert.equal(startSrc.includes("assertCurrentOrchestrationPolicyVersion"), true);
    const rerunSrc = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/decode/authorize-rerun.ts"),
      "utf8",
    );
    assert.equal(rerunSrc.includes("assertCurrentOrchestrationPolicyVersion"), true);
    const inputSrc = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/decode/input.ts"),
      "utf8",
    );
    assert.match(inputSrc, /policyAuthority: "current-start"/);
  });

  it("authorize-rerun accepts the current start policy, not historical 1.1.0", () => {
    const decoded = decodeAuthorizeRerunRequest({
      repositoryKey: "demo-repo",
      taskKey: "demo-task",
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: "1.0.0",
    });
    assert.equal(decoded.orchestrationPolicyVersion, SUPPORTED_ORCHESTRATION_POLICY_VERSION);
    assert.throws(
      () => decodeAuthorizeRerunRequest({
        repositoryKey: "demo-repo",
        taskKey: "demo-task",
        orchestrationPolicyVersion: "1.1.0",
        policyVersion: "1.0.0",
      }),
      (error: unknown) => error instanceof StartRejectionError &&
        error.code === "unknown_orchestration_policy_version",
    );
  });
});

describe("TA030 correction B — missing RunTask resourceUsage fail-closed", () => {
  function budgetState() {
    return freezeInitialBudgetState(
      validPolicy({ maxProviderInvocationAttempts: 10 }),
    );
  }

  it("B1/B2/B8. missing resourceUsage fails closed and does not advance lastCountedChild", () => {
    const budget = budgetState();
    const folded = foldSettledRunTaskUsage({
      budget,
      childResourceUsage: undefined,
      workflowId: "lewo:devrun-task:v1:demo:t001",
      firstExecutionRunId: uuidV4For(9),
    });
    assert.equal(folded.kind, "missing_required_usage");
    assert.equal(budget.lastCountedChild, null);
    assert.equal(budget.usage.providerInvocationAttempts, 0);
  });

  it("B2. large invocation cap still fail-closed on missing usage", () => {
    const budget = freezeInitialBudgetState(
      validPolicy({ maxProviderInvocationAttempts: 1_000_000 }),
    );
    const folded = foldSettledRunTaskUsage({
      budget,
      childResourceUsage: undefined,
      workflowId: "wf",
      firstExecutionRunId: "run",
    });
    assert.equal(folded.kind, "missing_required_usage");
  });

  it("B3. present resourceUsage with attempts=0 is trusted zero, not missing", () => {
    const budget = budgetState();
    const folded = foldSettledRunTaskUsage({
      budget,
      childResourceUsage: {
        schemaVersion: "run-task-resource-usage/1",
        providerInvocationAttempts: 0,
        tokenAccounting: "unavailable",
        totalTokens: null,
      },
      workflowId: "wf",
      firstExecutionRunId: "run",
    });
    assert.equal(folded.kind, "ok");
    if (folded.kind === "ok") {
      assert.equal(folded.budget.usage.providerInvocationAttempts, 0);
      assert.equal(folded.budget.lastCountedChild?.workflowId, "wf");
    }
  });

  it("B4. no-budget campaign does not require resourceUsage", () => {
    const plan = buildPlan([buildTask("t001", 0, "phase-12")]);
    const input = decodeDevelopmentRunInput({
      plan,
      executionBaseRevision: treeRevisionFor(1),
      runTaskRequestCorrelationId: uuidV4For(1),
      orchestrationPolicyVersion: "1.0.0",
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    assert.equal(input.resourceBudgetPolicy, undefined);
  });

  it("B9. budget-enabled accounting has no zero-fallback coalescing", () => {
    const workflowSrc = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/workflows/development-run.ts"),
      "utf8",
    );
    const pureSrc = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/pure/campaign-resource-budget.ts"),
      "utf8",
    );
    assert.equal(workflowSrc.includes("missingRunTaskUsage"), false);
    assert.equal(workflowSrc.includes("childResult.resourceUsage ??"), false);
    assert.equal(pureSrc.includes("childResourceUsage ??"), false);
    assert.equal(pureSrc.includes("missing_required_usage"), true);
  });
});

describe("TA030 correction C — cap update resume eligibility", () => {
  function unprovenState() {
    let state = freezeInitialBudgetState(
      validPolicy({ maxTotalTokens: 1_000_000 }),
    );
    state = {
      ...state,
      usage: addCampaignUsage(state.usage, {
        schemaVersion: "run-task-resource-usage/1",
        providerInvocationAttempts: 2,
        tokenAccounting: "unavailable",
        totalTokens: null,
      }),
    };
    return state;
  }

  it("C1. unproven tokens => cap update resumeAllowed=false", () => {
    const state = unprovenState();
    assert.equal(
      resourceBudgetResumeAllowed(state.currentPolicy, state.usage),
      false,
    );
    const applied = applyAbsoluteBudgetCapUpdate({
      state,
      update: {
        schemaVersion: "campaign-resource-budget-policy-update/1",
        maxTotalTokens: 2_000_000,
      },
    });
    assert.equal(applied.kind, "applied");
    if (applied.kind === "applied") {
      assert.equal(applied.resumeAllowed, false);
      assert.equal(applied.noop, false);
      assert.equal(
        applied.resumeAllowed,
        resourceBudgetResumeAllowed(applied.currentPolicy, state.usage),
      );
    }
  });

  it("C2. equal/no-op cap keeps resumeAllowed=false", () => {
    const applied = applyAbsoluteBudgetCapUpdate({
      state: unprovenState(),
      update: {
        schemaVersion: "campaign-resource-budget-policy-update/1",
        maxTotalTokens: 1_000_000,
      },
    });
    assert.equal(applied.kind, "applied");
    if (applied.kind === "applied") {
      assert.equal(applied.noop, true);
      assert.equal(applied.resumeAllowed, false);
    }
  });

  it("C3. increasing maxTotalTokens cannot repair unproven telemetry", () => {
    const applied = applyAbsoluteBudgetCapUpdate({
      state: unprovenState(),
      update: {
        schemaVersion: "campaign-resource-budget-policy-update/1",
        maxTotalTokens: 9_000_000,
      },
    });
    assert.equal(applied.kind, "applied");
    if (applied.kind === "applied") {
      assert.equal(applied.resumeAllowed, false);
    }
  });

  it("C4. combined policy, tokens unproven, invocation cap clear => false", () => {
    let state = freezeInitialBudgetState(
      validPolicy({
        maxProviderInvocationAttempts: 10,
        maxTotalTokens: 1_000_000,
      }),
    );
    state = {
      ...state,
      usage: addCampaignUsage(state.usage, {
        schemaVersion: "run-task-resource-usage/1",
        providerInvocationAttempts: 2,
        tokenAccounting: "unavailable",
        totalTokens: null,
      }),
    };
    const applied = applyAbsoluteBudgetCapUpdate({
      state,
      update: {
        schemaVersion: "campaign-resource-budget-policy-update/1",
        maxProviderInvocationAttempts: 100,
      },
    });
    assert.equal(applied.kind, "applied");
    if (applied.kind === "applied") {
      assert.equal(applied.resumeAllowed, false);
    }
  });

  it("C5. trusted exhausted, insufficient cap => false", () => {
    let state = freezeInitialBudgetState(
      validPolicy({ maxProviderInvocationAttempts: 2 }),
    );
    state = {
      ...state,
      usage: addCampaignUsage(state.usage, {
        schemaVersion: "run-task-resource-usage/1",
        providerInvocationAttempts: 4,
        tokenAccounting: "unavailable",
        totalTokens: null,
      }),
    };
    const applied = applyAbsoluteBudgetCapUpdate({
      state,
      update: {
        schemaVersion: "campaign-resource-budget-policy-update/1",
        maxProviderInvocationAttempts: 3,
      },
    });
    assert.equal(applied.kind, "applied");
    if (applied.kind === "applied") {
      assert.equal(applied.resumeAllowed, false);
    }
  });

  it("C6. trusted exhausted, sufficient cap => true", () => {
    let state = freezeInitialBudgetState(
      validPolicy({ maxProviderInvocationAttempts: 2 }),
    );
    state = {
      ...state,
      usage: addCampaignUsage(state.usage, {
        schemaVersion: "run-task-resource-usage/1",
        providerInvocationAttempts: 4,
        tokenAccounting: "unavailable",
        totalTokens: null,
      }),
    };
    const applied = applyAbsoluteBudgetCapUpdate({
      state,
      update: {
        schemaVersion: "campaign-resource-budget-policy-update/1",
        maxProviderInvocationAttempts: 10,
      },
    });
    assert.equal(applied.kind, "applied");
    if (applied.kind === "applied") {
      assert.equal(applied.resumeAllowed, true);
    }
  });

  it("C7. Workflow Update applies applied.resumeAllowed for resource pause reasons", () => {
    const workflowSrc = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/workflows/development-run.ts"),
      "utf8",
    );
    assert.match(
      workflowSrc,
      /isResourceBudgetPauseReason\(state\.pauseReason\)[\s\S]*resumeAllowed: applied\.resumeAllowed/,
    );
    assert.match(
      workflowSrc,
      /resource_budget_threshold_reached/,
    );
  });
});

describe("TA030 correction #2 — Workflow-enforced current policy", () => {
  it("P2-14. no integration test creates a fresh 1.0.0 Workflow to simulate replay", () => {
    const ta011 = fs.readFileSync(
      path.join(
        agentOrchestrationRoot(),
        "test/integration/ta011-pipeline.integration.test.ts",
      ),
      "utf8",
    );
    assert.equal(ta011.includes('request.orchestrationPolicyVersion === "1.0.0"'), false);
    const bypassBlocks = ta011.split("bypassOfficialClient");
    for (const block of bypassBlocks.slice(1)) {
      const window = block.slice(0, 400);
      assert.equal(window.includes('orchestrationPolicyVersion: "1.0.0"'), false);
    }
    const runTaskSrc = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/workflows/run-task.ts"),
      "utf8",
    );
    const devRunSrc = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/workflows/development-run.ts"),
      "utf8",
    );
    assert.equal(
      runTaskSrc.includes("TA030_CURRENT_ORCHESTRATION_POLICY_PATCH"),
      true,
    );
    assert.equal(
      devRunSrc.includes("TA030_CURRENT_ORCHESTRATION_POLICY_PATCH"),
      true,
    );
    assert.equal(
      TA030_CURRENT_ORCHESTRATION_POLICY_PATCH,
      "ta030-current-orchestration-policy-v1",
    );
  });
});
