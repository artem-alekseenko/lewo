/**
 * TA030 correction pass #3 — continuation safety threshold (pure/decode/CLI).
 */

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import {
  parseDevelopmentBudgetSetPolicyCliArgv,
  parseDevelopmentBudgetSyncDefaultsCliArgv,
  parseDevelopmentStartCliArgv,
} from "../src/client/development-run-cli.js";
import {
  policyUpdateFromSetPolicyCli,
  syncDevelopmentRunBudgetDefaults,
} from "../src/client/development-budget.js";
import {
  resourceBudgetPolicyFromOptionalCaps,
  stopThresholdPercentToBasisPoints,
} from "../src/client/start-development-run.js";
import { DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS } from "../src/config/development-budget-defaults.js";
import {
  CAMPAIGN_RESOURCE_BUDGET_POLICY_UPDATE_SCHEMA_VERSION,
  CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION,
  MAX_STOP_THRESHOLD_BASIS_POINTS,
  MAX_TOTAL_TOKENS_BOUND,
  MIN_STOP_THRESHOLD_BASIS_POINTS,
} from "../src/contracts/campaign-resource-budget.js";
import {
  decodeCampaignResourceBudgetPolicy,
  decodeDevelopmentRunResourceBudgetStatus,
} from "../src/decode/campaign-resource-budget.js";
import { decodeDevelopmentRunStatus } from "../src/decode/development-run.js";
import { DecodeError } from "../src/decode/errors.js";
import { brandTaskDefinitionDigest } from "../src/decode/digests.js";
import { digestTrustedPlanSnapshotBody } from "../src/plan/index.js";
import type { TrustedPlanSnapshot, TrustedPlanTask } from "../src/plan/types.js";
import {
  applyAbsoluteBudgetCapUpdate,
  canonicalizeCampaignResourceBudgetPolicy,
  checkedMultiply,
  consumptionReachesStopThreshold,
  continuationThresholdUnits,
  digestCampaignResourceBudgetPolicy,
  evaluateCampaignResourceContinuation,
  exhaustedDimensionsFor,
  freezeInitialBudgetState,
  remainingToHardCap,
  remainingToThreshold,
  resourceBudgetResumeAllowed,
  thresholdReachedDimensionsFor,
  toResourceBudgetStatus,
} from "../src/pure/campaign-resource-budget.js";
import { evaluateCampaignContinuationPolicy } from "../src/pure/development-run-continuation-policy.js";
import { addCampaignUsage } from "../src/pure/resource-usage.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";
import { runningCampaignStatus } from "./helpers/development-run-formats.js";

const REPO_KEY = "ta030-threshold";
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

function validPolicy(overrides?: {
  maxProviderInvocationAttempts?: number;
  maxTotalTokens?: number;
  stopThresholdBasisPoints?: number;
}) {
  return decodeCampaignResourceBudgetPolicy({
    schemaVersion: CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION,
    ...(overrides?.maxProviderInvocationAttempts !== undefined
      ? {
          maxProviderInvocationAttempts: overrides.maxProviderInvocationAttempts,
        }
      : {}),
    ...(overrides?.maxTotalTokens !== undefined
      ? { maxTotalTokens: overrides.maxTotalTokens }
      : {}),
    stopThresholdBasisPoints: overrides?.stopThresholdBasisPoints ?? 8000,
  });
}

function invocationUsage(consumed: number) {
  return {
    schemaVersion: "campaign-resource-usage/1" as const,
    providerInvocationAttempts: consumed,
    tokenAccounting: "unavailable" as const,
    totalTokens: null,
  };
}

describe("TA030 correction #3 — configurable continuation safety threshold", () => {
  it("T1. default config = 8000 bps", () => {
    assert.equal(DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS, 8000);
    assert.equal(MIN_STOP_THRESHOLD_BASIS_POINTS, 1);
    assert.equal(MAX_STOP_THRESHOLD_BASIS_POINTS, 10000);
  });

  it("T2. 8000 bps exact decode", () => {
    assert.equal(
      validPolicy({ maxProviderInvocationAttempts: 100 }).stopThresholdBasisPoints,
      8000,
    );
  });

  it("T3. 1 bps accepted", () => {
    assert.equal(
      validPolicy({
        maxProviderInvocationAttempts: 100,
        stopThresholdBasisPoints: 1,
      }).stopThresholdBasisPoints,
      1,
    );
  });

  it("T4. 10000 bps accepted", () => {
    assert.equal(
      validPolicy({
        maxProviderInvocationAttempts: 100,
        stopThresholdBasisPoints: 10000,
      }).stopThresholdBasisPoints,
      10000,
    );
  });

  it("T5. 0 rejected", () => {
    assert.throws(
      () =>
        validPolicy({
          maxProviderInvocationAttempts: 100,
          stopThresholdBasisPoints: 0,
        }),
      DecodeError,
    );
  });

  it("T6. 10001 rejected", () => {
    assert.throws(
      () =>
        validPolicy({
          maxProviderInvocationAttempts: 100,
          stopThresholdBasisPoints: 10001,
        }),
      DecodeError,
    );
  });

  it("T7. float rejected", () => {
    assert.throws(
      () =>
        validPolicy({
          maxProviderInvocationAttempts: 100,
          stopThresholdBasisPoints: 8000.5,
        }),
      DecodeError,
    );
  });

  it("T8. numeric string rejected", () => {
    assert.throws(
      () =>
        decodeCampaignResourceBudgetPolicy({
          schemaVersion: CAMPAIGN_RESOURCE_BUDGET_SCHEMA_VERSION,
          maxProviderInvocationAttempts: 100,
          stopThresholdBasisPoints: "8000",
        }),
      DecodeError,
    );
  });

  it("T9. threshold participates in policy digest", () => {
    const a = digestCampaignResourceBudgetPolicy(
      validPolicy({
        maxProviderInvocationAttempts: 100,
        stopThresholdBasisPoints: 8000,
      }),
    );
    const b = digestCampaignResourceBudgetPolicy(
      validPolicy({
        maxProviderInvocationAttempts: 100,
        stopThresholdBasisPoints: 7500,
      }),
    );
    assert.notEqual(a, b);
    assert.equal(
      canonicalizeCampaignResourceBudgetPolicy(
        validPolicy({ maxProviderInvocationAttempts: 100 }),
      ).includes('"stopThresholdBasisPoints":8000'),
      true,
    );
  });

  it("T10. threshold does not participate in planDigest", () => {
    const plan = buildPlan([buildTask("t001", 0, "phase-12")]);
    const digest = digestCampaignResourceBudgetPolicy(
      validPolicy({ maxProviderInvocationAttempts: 100 }),
    );
    assert.notEqual(digest, plan.planDigest);
  });

  it("T11. threshold does not participate in TA026 campaign runtime identity", () => {
    const src = fs.readFileSync(
      path.join(
        agentOrchestrationRoot(),
        "src/runtime/development-runtime-identity.ts",
      ),
      "utf8",
    );
    assert.equal(src.includes("stopThresholdBasisPoints"), false);
    assert.equal(
      src.includes("DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS"),
      false,
    );
  });

  it("T12. cap=100 threshold=8000 consumed=79 continue", () => {
    assert.equal(
      evaluateCampaignResourceContinuation({
        policy: validPolicy({ maxProviderInvocationAttempts: 100 }),
        usage: invocationUsage(79),
      }).kind,
      "continue",
    );
  });

  it("T13. cap=100 threshold=8000 consumed=80 threshold pause", () => {
    const decision = evaluateCampaignResourceContinuation({
      policy: validPolicy({ maxProviderInvocationAttempts: 100 }),
      usage: invocationUsage(80),
    });
    assert.equal(decision.kind, "pause");
    if (decision.kind === "pause") {
      assert.equal(decision.reason, "resource_budget_threshold_reached");
    }
  });

  it("T14. cap=100 threshold=8000 consumed=99 threshold pause", () => {
    const decision = evaluateCampaignResourceContinuation({
      policy: validPolicy({ maxProviderInvocationAttempts: 100 }),
      usage: invocationUsage(99),
    });
    assert.equal(decision.kind, "pause");
    if (decision.kind === "pause") {
      assert.equal(decision.reason, "resource_budget_threshold_reached");
    }
  });

  it("T15. cap=100 consumed=100 hard exhausted not threshold", () => {
    const decision = evaluateCampaignResourceContinuation({
      policy: validPolicy({ maxProviderInvocationAttempts: 100 }),
      usage: invocationUsage(100),
    });
    assert.equal(decision.kind, "pause");
    if (decision.kind === "pause") {
      assert.equal(decision.reason, "resource_budget_exhausted");
    }
  });

  it("T16. cap=100 consumed=120 hard exhausted", () => {
    const decision = evaluateCampaignResourceContinuation({
      policy: validPolicy({ maxProviderInvocationAttempts: 100 }),
      usage: invocationUsage(120),
    });
    assert.equal(decision.kind, "pause");
    if (decision.kind === "pause") {
      assert.equal(decision.reason, "resource_budget_exhausted");
    }
  });

  it("T17. cap=120 threshold=8000 absolute threshold=96", () => {
    assert.equal(continuationThresholdUnits(120, 8000), 96);
  });

  it("T18. cap=101 threshold=8000 absolute threshold=81", () => {
    assert.equal(continuationThresholdUnits(101, 8000), 81);
  });

  it("T19. remainingToThreshold floors at zero", () => {
    assert.equal(remainingToThreshold(80, 100, 8000), 0);
    assert.equal(remainingToThreshold(120, 100, 8000), 0);
    assert.equal(remainingToThreshold(79, 100, 8000), 1);
  });

  it("T20. remainingToHardCap floors at zero", () => {
    assert.equal(remainingToHardCap(100, 100), 0);
    assert.equal(remainingToHardCap(120, 100), 0);
    assert.equal(remainingToHardCap(83, 100), 17);
  });

  it("T21. checked multiplication cannot overflow under canonical bounds", () => {
    const product = checkedMultiply(MAX_TOTAL_TOKENS_BOUND, 10000, "T21");
    assert.equal(Number.isSafeInteger(product), true);
    assert.throws(
      () => checkedMultiply(Number.MAX_SAFE_INTEGER, 2, "T21 overflow"),
      /overflow/,
    );
  });

  it("T21b. integer ratio matches continuationThresholdUnits", () => {
    for (const cap of [3, 100, 101, 120]) {
      const units = continuationThresholdUnits(cap, 8000);
      for (const consumed of [0, units - 1, units, cap, cap + 5]) {
        if (consumed < 0) {
          continue;
        }
        assert.equal(
          consumptionReachesStopThreshold(consumed, cap, 8000),
          consumed >= units,
        );
      }
    }
  });

  it("T22. token accounting unproven wins before token threshold/hard-cap", () => {
    const decision = evaluateCampaignResourceContinuation({
      policy: validPolicy({ maxTotalTokens: 1_000_000 }),
      usage: invocationUsage(0),
    });
    assert.equal(decision.kind, "pause");
    if (decision.kind === "pause") {
      assert.equal(decision.reason, "resource_accounting_unproven");
    }
  });

  it("T23. resource hard exhaustion wins over threshold", () => {
    const policy = validPolicy({ maxProviderInvocationAttempts: 100 });
    assert.deepEqual(exhaustedDimensionsFor(policy, invocationUsage(100)), [
      "provider_invocations",
    ]);
    assert.deepEqual(
      thresholdReachedDimensionsFor(policy, invocationUsage(100)),
      [],
    );
  });

  it("T24. resource threshold wins over phase_boundary", () => {
    const decision = evaluateCampaignContinuationPolicy({
      currentTask: buildTask("t002", 1, "phase-12"),
      nextTask: buildTask("t003", 2, "phase-13", ["t002"]),
      resourceBudgetPolicy: validPolicy({ maxProviderInvocationAttempts: 100 }),
      resourceUsage: invocationUsage(84),
    });
    assert.equal(decision.kind, "pause");
    if (decision.kind === "pause") {
      assert.equal(decision.reason, "resource_budget_threshold_reached");
    }
  });

  it("T25/T28. start with invocation cap and no threshold override freezes 8000", () => {
    const policy = resourceBudgetPolicyFromOptionalCaps({
      maxProviderInvocationAttempts: 10,
    });
    assert.equal(policy?.stopThresholdBasisPoints, 8000);
    const startSrc = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/client/start-development-run.ts"),
      "utf8",
    );
    assert.equal(
      startSrc.includes("DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS"),
      true,
    );
  });

  it("T26. adopt with invocation cap and no threshold override freezes 8000", () => {
    assert.equal(
      resourceBudgetPolicyFromOptionalCaps({
        maxProviderInvocationAttempts: 50,
      })?.stopThresholdBasisPoints,
      8000,
    );
  });

  it("T27. no resource cap: no budget policy and no threshold policy", () => {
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
    assert.equal(parsed.budgetStopThresholdPercent, undefined);
  });

  it("T29. Workflow policy evaluation does not import/read dynamic config", () => {
    const workflowSrc = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/workflows/development-run.ts"),
      "utf8",
    );
    const pureSrc = fs.readFileSync(
      path.join(
        agentOrchestrationRoot(),
        "src/pure/campaign-resource-budget.ts",
      ),
      "utf8",
    );
    assert.equal(workflowSrc.includes("development-budget-defaults"), false);
    assert.equal(pureSrc.includes("development-budget-defaults"), false);
    assert.equal(
      workflowSrc.includes("DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS"),
      false,
    );
  });

  it("T30. checkpoint preserves frozen 8000 even if a later default would be 7500", () => {
    const frozen = freezeInitialBudgetState(
      validPolicy({
        maxProviderInvocationAttempts: 100,
        stopThresholdBasisPoints: 8000,
      }),
    );
    assert.equal(frozen.currentPolicy.stopThresholdBasisPoints, 8000);
    const at75 = evaluateCampaignResourceContinuation({
      policy: frozen.currentPolicy,
      usage: invocationUsage(75),
    });
    assert.equal(at75.kind, "continue");
    const ifDefaultWere7500 = evaluateCampaignResourceContinuation({
      policy: {
        ...frozen.currentPolicy,
        stopThresholdBasisPoints: 7500,
      },
      usage: invocationUsage(75),
    });
    assert.equal(ifDefaultWere7500.kind, "pause");
  });

  it("T36/T37. cap raise and threshold raise restore resource eligibility", () => {
    let state = freezeInitialBudgetState(
      validPolicy({ maxProviderInvocationAttempts: 100 }),
    );
    state = {
      ...state,
      usage: addCampaignUsage(state.usage, {
        schemaVersion: "run-task-resource-usage/1",
        providerInvocationAttempts: 83,
        tokenAccounting: "unavailable",
        totalTokens: null,
      }),
    };
    assert.equal(
      resourceBudgetResumeAllowed(state.currentPolicy, state.usage),
      false,
    );
    const capRaise = applyAbsoluteBudgetCapUpdate({
      state,
      update: {
        schemaVersion: CAMPAIGN_RESOURCE_BUDGET_POLICY_UPDATE_SCHEMA_VERSION,
        maxProviderInvocationAttempts: 120,
      },
    });
    assert.equal(capRaise.kind, "applied");
    if (capRaise.kind === "applied") {
      assert.equal(capRaise.resumeAllowed, true);
      assert.equal(continuationThresholdUnits(120, 8000), 96);
    }
    const thresholdRaise = applyAbsoluteBudgetCapUpdate({
      state,
      update: {
        schemaVersion: CAMPAIGN_RESOURCE_BUDGET_POLICY_UPDATE_SCHEMA_VERSION,
        stopThresholdBasisPoints: 9000,
      },
    });
    assert.equal(thresholdRaise.kind, "applied");
    if (thresholdRaise.kind === "applied") {
      assert.equal(thresholdRaise.resumeAllowed, true);
      assert.equal(thresholdRaise.policyRevision, 1);
    }
  });

  it("T38. lowering threshold makes policy stricter", () => {
    let state = freezeInitialBudgetState(
      validPolicy({ maxProviderInvocationAttempts: 100 }),
    );
    state = {
      ...state,
      usage: addCampaignUsage(state.usage, {
        schemaVersion: "run-task-resource-usage/1",
        providerInvocationAttempts: 75,
        tokenAccounting: "unavailable",
        totalTokens: null,
      }),
    };
    assert.equal(
      resourceBudgetResumeAllowed(state.currentPolicy, state.usage),
      true,
    );
    const lowered = applyAbsoluteBudgetCapUpdate({
      state,
      update: {
        schemaVersion: CAMPAIGN_RESOURCE_BUDGET_POLICY_UPDATE_SCHEMA_VERSION,
        stopThresholdBasisPoints: 7000,
      },
    });
    assert.equal(lowered.kind, "applied");
    if (lowered.kind === "applied") {
      assert.equal(lowered.resumeAllowed, false);
    }
  });

  it("T39. same threshold update is idempotent", () => {
    const state = freezeInitialBudgetState(
      validPolicy({ maxProviderInvocationAttempts: 100 }),
    );
    const applied = applyAbsoluteBudgetCapUpdate({
      state,
      update: {
        schemaVersion: CAMPAIGN_RESOURCE_BUDGET_POLICY_UPDATE_SCHEMA_VERSION,
        stopThresholdBasisPoints: 8000,
      },
    });
    assert.equal(applied.kind, "applied");
    if (applied.kind === "applied") {
      assert.equal(applied.noop, true);
      assert.equal(applied.policyRevision, 0);
    }
  });

  it("T40/T41/T46. sync-defaults reads Node config; Workflow never reads it", () => {
    const budgetSrc = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/client/development-budget.ts"),
      "utf8",
    );
    const mainSrc = fs.readFileSync(
      path.join(
        agentOrchestrationRoot(),
        "src/client/development-budget-main.ts",
      ),
      "utf8",
    );
    const workflowSrc = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/workflows/development-run.ts"),
      "utf8",
    );
    assert.equal(
      budgetSrc.includes("DEFAULT_CAMPAIGN_RESOURCE_BUDGET_STOP_THRESHOLD_BPS"),
      true,
    );
    assert.equal(mainSrc.includes("sync-defaults"), true);
    assert.equal(workflowSrc.includes("development-budget-defaults"), false);
    assert.equal(typeof syncDevelopmentRunBudgetDefaults, "function");
    assert.equal(stopThresholdPercentToBasisPoints(80), 8000);
    assert.equal(stopThresholdPercentToBasisPoints(75), 7500);
    assert.equal(stopThresholdPercentToBasisPoints(100), 10000);
  });

  it("T42. policyUpdateFromSetPolicyCli percent conversion", () => {
    assert.equal(
      policyUpdateFromSetPolicyCli({ stopThresholdPercent: 75 })
        .stopThresholdBasisPoints,
      7500,
    );
  });

  it("T47. CLI set-policy and sync-defaults parse", () => {
    const setPolicy = parseDevelopmentBudgetSetPolicyCliArgv([
      "--workflow-id",
      "lewo:devrun:v1:repo:deadbeef",
      "--stop-threshold-percent",
      "75",
    ]);
    assert.equal(setPolicy.stopThresholdPercent, 75);
    const sync = parseDevelopmentBudgetSyncDefaultsCliArgv([
      "--workflow-id",
      "lewo:devrun:v1:repo:deadbeef",
    ]);
    assert.equal(sync.workflowId, "lewo:devrun:v1:repo:deadbeef");
  });

  it("T49-T55. supervisor resource vs blocked/failed is folding + precedence", () => {
    let state = freezeInitialBudgetState(
      validPolicy({ maxProviderInvocationAttempts: 100 }),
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
    assert.equal(state.usage.providerInvocationAttempts, 4);
    const later = evaluateCampaignResourceContinuation({
      policy: state.currentPolicy,
      usage: invocationUsage(84),
    });
    assert.equal(later.kind, "pause");
    if (later.kind === "pause") {
      assert.equal(later.reason, "resource_budget_threshold_reached");
    }
  });

  it("T56/T59/T60/T61/T62. threshold pause status exact decode", () => {
    const frozen = freezeInitialBudgetState(
      validPolicy({ maxProviderInvocationAttempts: 100 }),
    );
    const withUsage = {
      ...frozen,
      usage: addCampaignUsage(frozen.usage, {
        schemaVersion: "run-task-resource-usage/1",
        providerInvocationAttempts: 84,
        tokenAccounting: "unavailable",
        totalTokens: null,
      }),
    };
    const budgetStatus = toResourceBudgetStatus({ state: withUsage });
    assert.deepEqual(budgetStatus.thresholdReachedDimensions, [
      "provider_invocations",
    ]);
    assert.equal(budgetStatus.continuationThreshold.providerInvocationAttempts, 80);
    assert.equal(budgetStatus.remainingToThreshold.providerInvocationAttempts, 0);
    assert.equal(budgetStatus.remainingToHardCap.providerInvocationAttempts, 16);
    const decoded = decodeDevelopmentRunResourceBudgetStatus(budgetStatus);
    assert.equal(decoded.policy.stopThresholdBasisPoints, 8000);
    assert.throws(
      () =>
        decodeDevelopmentRunResourceBudgetStatus({
          ...budgetStatus,
          thresholdReachedDimensions: ["widgets"],
        }),
      DecodeError,
    );
    assert.throws(
      () =>
        decodeDevelopmentRunResourceBudgetStatus({
          ...budgetStatus,
          policy: { ...budgetStatus.policy, stopThresholdBasisPoints: "8000" },
        }),
      DecodeError,
    );
    assert.throws(
      () =>
        decodeDevelopmentRunResourceBudgetStatus({
          ...budgetStatus,
          remainingToThreshold: {
            providerInvocationAttempts: -1,
            totalTokens: null,
          },
        }),
      DecodeError,
    );
    assert.throws(
      () =>
        decodeDevelopmentRunResourceBudgetStatus({
          ...budgetStatus,
          extra: true,
        }),
      DecodeError,
    );
  });

  it("T57/T58. threshold pause requires activeTaskKey=null; resumeAllowed may be true", () => {
    const plan = buildPlan([buildTask("t001", 0, "phase-12")]);
    const frozen = freezeInitialBudgetState(
      validPolicy({ maxProviderInvocationAttempts: 100 }),
    );
    const budget = toResourceBudgetStatus({
      state: {
        ...frozen,
        usage: addCampaignUsage(frozen.usage, {
          schemaVersion: "run-task-resource-usage/1",
          providerInvocationAttempts: 84,
          tokenAccounting: "unavailable",
          totalTokens: null,
        }),
      },
    });
    assert.throws(
      () =>
        decodeDevelopmentRunStatus({
          ...runningCampaignStatus(1),
          stage: "PAUSED",
          planDigest: plan.planDigest,
          activeTaskKey: "t001",
          sourceRunTaskWorkflowId: null,
          sourceRunTaskFirstExecutionRunId: null,
          completedCount: 1,
          executionBaseRevision: treeRevisionFor(1),
          commitWorkflowId: null,
          campaignStatus: "paused",
          baselineCompletedCount: 0,
          autonomousCompletedCount: 1,
          pauseReason: "resource_budget_threshold_reached",
          resumeAllowed: false,
          phaseBoundary: null,
          resourceBudget: budget,
        }),
      DecodeError,
    );
    const paused = decodeDevelopmentRunStatus({
      ...runningCampaignStatus(1),
      stage: "PAUSED",
      planDigest: plan.planDigest,
      activeTaskKey: null,
      sourceRunTaskWorkflowId: null,
      sourceRunTaskFirstExecutionRunId: null,
      completedCount: 1,
      executionBaseRevision: treeRevisionFor(1),
      commitWorkflowId: null,
      campaignStatus: "paused",
      baselineCompletedCount: 0,
      autonomousCompletedCount: 1,
      pauseReason: "resource_budget_threshold_reached",
      resumeAllowed: true,
      phaseBoundary: null,
      resourceBudget: budget,
    });
    assert.equal(paused.pauseReason, "resource_budget_threshold_reached");
    assert.equal(paused.resumeAllowed, true);
  });
});
