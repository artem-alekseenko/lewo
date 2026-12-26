/**
 * TA019 focused unit coverage — legacy completion-baseline adoption and
 * resumable campaign control.
 *
 * Scope: baseline source parse + trusted bind (`src/pure/development-completion-baseline.ts`),
 * retry-safe vs terminal classification (`src/pure/development-run-resume-classification.ts`),
 * checkpoint v2 (`src/pure/development-run-checkpoint.ts`), TA019 decoders,
 * and the adopt/pause/resume CLI argv boundary. Temporal execution of the
 * paused/resumed supervisor belongs in
 * `integration/ta019-development-run.integration.test.ts` (see TA019-coverage.md).
 */

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";

import {
  DEVELOPMENT_ADOPT_CLI_ALLOWED_FLAGS,
  DEVELOPMENT_ADOPT_CLI_BANNED_FLAGS,
  DEVELOPMENT_ADOPT_CLI_REQUIRED_FLAGS,
  DEVELOPMENT_CONTROL_CLI_ALLOWED_FLAGS,
  DEVELOPMENT_START_CLI_BANNED_FLAGS,
  parseDevelopmentAdoptCliArgv,
  parseDevelopmentPauseCliArgv,
  parseDevelopmentResumeCliArgv,
} from "../src/client/development-run-cli.js";
import {
  REQUEST_DEVELOPMENT_RUN_PAUSE_SIGNAL,
  REQUEST_DEVELOPMENT_RUN_RESUME_SIGNAL,
  pauseDevelopmentRun,
  resumeDevelopmentRun,
} from "../src/client/development-run-control.js";
import {
  DEVELOPMENT_COMPLETION_BASELINE_SOURCE_SCHEMA_VERSION,
  TRUSTED_DEVELOPMENT_COMPLETION_BASELINE_SCHEMA_VERSION,
} from "../src/contracts/development-completion-baseline.js";
import {
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION,
  DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2,
  TA019_RESUMABLE_CAMPAIGN_PATCH,
  type DevelopmentCompletionBaselineSourceV1,
  type DevelopmentRunPauseReason,
  type DevelopmentRunSupervisorFailureKind,
  type TrustedDevelopmentCompletionBaselineV1,
  type TrustedTaskCompletion,
} from "../src/contracts/development-run.js";
import type {
  RunCorrectionInput,
  RunExecutorInput,
} from "../src/contracts/executor.js";
import {
  SUPPORTED_AGENT_POLICY_VERSION,
  SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  type NonEmptyExternalBlockCodes,
  type WorkflowFailureCode,
} from "../src/contracts/enums.js";
import type { RunReviewerInput } from "../src/contracts/review.js";
import type {
  BlockedResult,
  ExternalBlockedResult,
  FailedResult,
} from "../src/contracts/results.js";
import {
  brandExecutionScopeKey,
  decodeArtifactRef,
} from "../src/decode/artifacts.js";
import { decodeOptionalCompletionBaseline } from "../src/decode/development-completion-baseline.js";
import {
  decodeDevelopmentRunCheckpoint,
  decodeDevelopmentRunInput,
  decodeDevelopmentRunStatus,
} from "../src/decode/development-run.js";
import { DecodeError } from "../src/decode/errors.js";
import {
  brandArtifactDigest,
  brandTaskDefinitionDigest,
  brandTaskPlanDigest,
} from "../src/decode/digests.js";
import { buildCorrectionInstruction } from "../src/executor/correction-instruction.js";
import { buildExecutorInstruction } from "../src/executor/instruction.js";
import { bindTrustedPlanWithRegistry } from "../src/plan/bind.js";
import { readPlanBlobAtRevision } from "../src/plan/git-plan-source.js";
import { isPlanAuthorityError } from "../src/plan/errors.js";
import {
  selectEligibleTask,
  type TrustedPlanSnapshot,
} from "../src/plan/index.js";
import { decodeTreeRevision } from "../src/decode/stages.js";
import {
  DevelopmentCompletionBaselineError,
  assertBaselineCheckboxConsistency,
  assertTrustedDevelopmentCompletionBaseline,
  bindTrustedDevelopmentCompletionBaseline,
  bindTrustedDevelopmentCompletionBaselineOrPlanError,
  parseDevelopmentCompletionBaselineSource,
  projectBaselineForEligibility,
} from "../src/pure/development-completion-baseline.js";
import {
  DevelopmentRunCheckpointError,
  assertCompletionPrefix,
  buildDevelopmentRunCheckpoint,
  checkpointCompletionBaseline,
  isCheckpointV2,
} from "../src/pure/development-run-checkpoint.js";
import {
  TA019_RETRY_SAFE_DOCUMENTATION,
  classifyBlockedForResume,
  classifyFailedForResume,
  classifySupervisorFailureForResume,
} from "../src/pure/development-run-resume-classification.js";
import { buildReviewerInstruction } from "../src/reviewer/instruction.js";
import { buildCommitWorkflowId } from "../src/pure/commit-workflow-id.js";
import {
  buildCorrectionLimitBlockedResult,
  buildFailedResult,
} from "../src/pure/terminal-results.js";
import { buildWorkflowId } from "../src/pure/workflow-id.js";
import { ConfigRepositoryRegistry } from "../src/workspace/repository-registry.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";
import {
  blockedImplementation,
  blockedReview,
  brandScope,
} from "./helpers/ta011-fixtures.js";

const REPO_KEY = "ta019-demo";
const PLAN_LOCATOR = "specs/demo/tasks.md";
const BASELINE_LOCATOR = "specs/demo/development-baseline.json";

// ---------------------------------------------------------------------------
// Git-backed plan fixtures (bind is the only source of task digests)
// ---------------------------------------------------------------------------

function runGit(cwd: string, args: string[]): string {
  const result = spawnSync("git", args, { cwd, encoding: "utf8" });
  if (result.status !== 0) {
    throw new Error(
      `git ${args.join(" ")} failed: ${result.stderr || result.stdout}`,
    );
  }
  return (result.stdout ?? "").trim();
}

function writeAndCommit(
  repoRoot: string,
  locator: string,
  content: string,
  message: string,
): string {
  const abs = path.join(repoRoot, locator);
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  fs.writeFileSync(abs, content, "utf8");
  runGit(repoRoot, ["add", "-A"]);
  runGit(repoRoot, ["commit", "-m", message]);
  return runGit(repoRoot, ["rev-parse", "HEAD"]);
}

function initRepo(): string {
  const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta019-"));
  runGit(repoRoot, ["init"]);
  runGit(repoRoot, ["config", "user.email", "ta019@example.test"]);
  runGit(repoRoot, ["config", "user.name", "TA019"]);
  runGit(repoRoot, ["checkout", "-b", "main"]);
  return repoRoot;
}

/** Distinguishes fixture repositories so their commit ids never collide. */
let planFixtureSeq = 0;

/**
 * T001 → T002 → T003 legacy chain, T004 the first task the control plane owns.
 * `checked` controls only Markdown checkbox state (never authority); the
 * fixture marker is non-task Markdown and never enters a definition digest.
 */
function planMarkdown(checked: boolean, marker: number): string {
  const box = checked ? "x" : " ";
  return [
    "# Tasks",
    "",
    "## Phase 1: Test",
    "",
    `<!-- ta019 fixture ${marker} -->`,
    "",
    `- [${box}] T001 Legacy first (depends: none)`,
    `- [${box}] T002 Legacy second (depends: T001)`,
    `- [${box}] T003 Legacy third (depends: T002)`,
    "- [ ] T004 First control-plane task (depends: T003)",
    "",
  ].join("\n");
}

interface PlanFixture {
  readonly repoRoot: string;
  readonly revision: string;
  readonly plan: TrustedPlanSnapshot;
  readonly markdown: string;
}

function bindPlanFixture(input?: { checked?: boolean }): PlanFixture {
  const checked = input?.checked ?? true;
  planFixtureSeq += 1;
  const repoRoot = initRepo();
  const markdown = planMarkdown(checked, planFixtureSeq);
  const revision = writeAndCommit(
    repoRoot,
    PLAN_LOCATOR,
    markdown,
    "ta019 plan fixture",
  );
  const registry = new ConfigRepositoryRegistry({
    repositoryKey: REPO_KEY,
    repositoryRoot: repoRoot,
  });
  const plan = bindTrustedPlanWithRegistry(
    {
      repositoryKey: REPO_KEY,
      planSourceRevision: revision,
      sourcePlanLocator: PLAN_LOCATOR,
    },
    registry,
  );
  return { repoRoot, revision, plan, markdown };
}

function baselineSource(
  ids: readonly string[],
): DevelopmentCompletionBaselineSourceV1 {
  return {
    schemaVersion: DEVELOPMENT_COMPLETION_BASELINE_SOURCE_SCHEMA_VERSION,
    completedSourceTaskIds: ids,
  };
}

function bindBaseline(
  plan: TrustedPlanSnapshot,
  ids: readonly string[],
): TrustedDevelopmentCompletionBaselineV1 {
  return bindTrustedDevelopmentCompletionBaseline({
    plan,
    baselineSourceLocator: BASELINE_LOCATOR,
    source: baselineSource(ids),
  });
}

function throwsBaseline(pattern: RegExp) {
  return (error: unknown) =>
    error instanceof DevelopmentCompletionBaselineError &&
    pattern.test(error.message);
}

/** Deterministic 40-hex TreeRevision distinct per index. */
function treeRevisionFor(index: number): string {
  return Math.abs(index).toString(16).padStart(40, "0");
}

/** Canonical lowercase UUID v4 distinct per index. */
function uuidV4For(index: number): string {
  const h = Math.abs(index).toString(16).padStart(32, "0");
  return [
    h.slice(0, 8),
    h.slice(8, 12),
    `4${h.slice(12, 15)}`,
    `8${h.slice(15, 18)}`,
    h.slice(18, 30),
  ].join("-");
}

/** Structurally valid TrustedTaskCompletion for `taskKey` in `plan`. */
function buildCompletion(
  plan: TrustedPlanSnapshot,
  taskKey: string,
  runSeed: number,
): TrustedTaskCompletion {
  const task = plan.tasks.find((entry) => entry.taskKey === taskKey);
  assert.ok(task, `plan fixture must contain ${taskKey}`);
  const sourceRunTaskFirstExecutionRunId = uuidV4For(runSeed);
  return {
    planDigest: plan.planDigest,
    taskKey: task!.taskKey,
    definitionDigest: task!.definitionDigest,
    acceptedRevision: decodeTreeRevision(treeRevisionFor(runSeed * 2)),
    committedRevision: decodeTreeRevision(treeRevisionFor(runSeed * 2 + 1)),
    sourceRunTaskWorkflowId: buildWorkflowId(
      plan.sourceRepositoryKey,
      task!.taskKey,
    ),
    sourceRunTaskFirstExecutionRunId,
    commitWorkflowId: buildCommitWorkflowId(sourceRunTaskFirstExecutionRunId),
  };
}

// ---------------------------------------------------------------------------
// A — parse + bind a legacy baseline against an exact plan revision
// ---------------------------------------------------------------------------

describe("TA019 A — baseline parse + trusted bind", () => {
  it("parses the exact source artifact shape and rejects anything else", () => {
    const parsed = parseDevelopmentCompletionBaselineSource({
      schemaVersion: DEVELOPMENT_COMPLETION_BASELINE_SOURCE_SCHEMA_VERSION,
      completedSourceTaskIds: ["T001", "T002", "T003"],
    });
    assert.deepEqual(parsed.completedSourceTaskIds, ["T001", "T002", "T003"]);

    for (const bad of [
      null,
      "T001",
      {},
      { schemaVersion: "development-completion-baseline/1" },
      {
        schemaVersion: "development-completion-baseline/2",
        completedSourceTaskIds: ["T001"],
      },
      {
        schemaVersion: DEVELOPMENT_COMPLETION_BASELINE_SOURCE_SCHEMA_VERSION,
        completedSourceTaskIds: [],
      },
      {
        schemaVersion: DEVELOPMENT_COMPLETION_BASELINE_SOURCE_SCHEMA_VERSION,
        completedSourceTaskIds: ["T001"],
        planDigest: `sha256:${"a".repeat(64)}`,
      },
      {
        schemaVersion: DEVELOPMENT_COMPLETION_BASELINE_SOURCE_SCHEMA_VERSION,
        completedSourceTaskIds: ["T001"],
        acceptedRevision: "a".repeat(40),
      },
    ]) {
      assert.throws(
        () => parseDevelopmentCompletionBaselineSource(bad),
        (error: unknown) => error instanceof DevelopmentCompletionBaselineError,
        `expected reject: ${JSON.stringify(bad)}`,
      );
    }
  });

  it("binds T001–T003 to the plan: digests come only from the bound plan, next eligible is t004", () => {
    const { plan } = bindPlanFixture();
    const baseline = bindBaseline(plan, ["T001", "T002", "T003"]);

    assert.equal(
      baseline.schemaVersion,
      TRUSTED_DEVELOPMENT_COMPLETION_BASELINE_SCHEMA_VERSION,
    );
    assert.equal(baseline.tasks.length, 3);
    assert.deepEqual(
      baseline.tasks.map((task) => task.taskKey),
      ["t001", "t002", "t003"],
    );
    assert.deepEqual(
      baseline.tasks.map((task) => task.sourceTaskId),
      ["T001", "T002", "T003"],
    );
    assert.equal(baseline.planDigest, plan.planDigest);
    assert.equal(baseline.planSourceRevision, plan.planSourceRevision);
    assert.equal(baseline.sourcePlanLocator, plan.sourcePlanLocator);
    assert.equal(baseline.baselineSourceLocator, BASELINE_LOCATOR);

    // Every baseline definitionDigest is exactly the bound plan's digest.
    for (const entry of baseline.tasks) {
      const planTask = plan.tasks.find((t) => t.taskKey === entry.taskKey);
      assert.ok(planTask);
      assert.equal(entry.definitionDigest, planTask!.definitionDigest);
    }

    // Baseline entries are projected as eligibility completions only.
    const projected = projectBaselineForEligibility(baseline);
    assert.equal(projected.length, 3);
    for (const entry of projected) {
      assert.deepEqual(Object.keys(entry).sort(), [
        "definitionDigest",
        "taskKey",
      ]);
    }

    const selection = selectEligibleTask({ plan, completed: projected });
    assert.equal(selection.kind, "eligible");
    if (selection.kind !== "eligible") return;
    assert.equal(selection.task.taskKey, "t004");
  });

  it("baseline entries are never TrustedTaskCompletion — no revisions or Workflow IDs", () => {
    const { plan } = bindPlanFixture();
    const baseline = bindBaseline(plan, ["T001", "T002", "T003"]);
    for (const entry of baseline.tasks) {
      assert.deepEqual(Object.keys(entry).sort(), [
        "definitionDigest",
        "sourceTaskId",
        "taskKey",
      ]);
    }
    const serialized = JSON.stringify(baseline);
    for (const forbidden of [
      "acceptedRevision",
      "committedRevision",
      "sourceRunTaskWorkflowId",
      "sourceRunTaskFirstExecutionRunId",
      "commitWorkflowId",
    ]) {
      assert.equal(
        serialized.includes(forbidden),
        false,
        `baseline must not carry ${forbidden}`,
      );
    }
  });

  it("re-verification and decode accept the bound baseline and reject a tampered digest", () => {
    const { plan } = bindPlanFixture();
    const baseline = bindBaseline(plan, ["T001", "T002", "T003"]);

    assert.doesNotThrow(() =>
      assertTrustedDevelopmentCompletionBaseline(baseline, plan),
    );
    const decoded = decodeOptionalCompletionBaseline(
      JSON.parse(JSON.stringify(baseline)),
      "baseline",
      plan,
    );
    assert.ok(decoded);
    assert.equal(decoded!.baselineDigest, baseline.baselineDigest);
    assert.equal(decodeOptionalCompletionBaseline(null, "baseline", plan), null);

    const tampered: TrustedDevelopmentCompletionBaselineV1 = {
      ...baseline,
      tasks: baseline.tasks.slice(0, 2),
    };
    assert.throws(
      () => assertTrustedDevelopmentCompletionBaseline(tampered, plan),
      throwsBaseline(/baselineDigest integrity check failed|dependency closure/),
    );
    assert.throws(
      () => decodeOptionalCompletionBaseline(tampered, "baseline", plan),
      (error: unknown) => error instanceof DecodeError,
    );
  });
});

// ---------------------------------------------------------------------------
// B — fail-closed bind
// ---------------------------------------------------------------------------

describe("TA019 B — baseline bind fails closed", () => {
  it("rejects a source task id absent from the bound plan", () => {
    const { plan } = bindPlanFixture();
    assert.throws(
      () => bindBaseline(plan, ["T001", "T002", "T003", "T900"]),
      throwsBaseline(/not in TrustedPlanSnapshot/),
    );
  });

  it("rejects duplicate source task ids", () => {
    const { plan } = bindPlanFixture();
    assert.throws(
      () => bindBaseline(plan, ["T001", "T001"]),
      throwsBaseline(/duplicate/),
    );
  });

  it("rejects a baseline that is not dependency-closed", () => {
    const { plan } = bindPlanFixture();
    // T002 depends on T001; claiming T002 complete without T001 is unprovable.
    assert.throws(
      () => bindBaseline(plan, ["T002"]),
      throwsBaseline(/not dependency-closed/),
    );
    assert.throws(
      () => bindBaseline(plan, ["T001", "T003"]),
      throwsBaseline(/not dependency-closed/),
    );
  });

  it("rejects malformed Speckit ids at parse and at bind", () => {
    const { plan } = bindPlanFixture();
    for (const bad of ["T1", "t001", "T001a", "TASK001", "", "T001 "]) {
      assert.throws(
        () =>
          parseDevelopmentCompletionBaselineSource({
            schemaVersion: DEVELOPMENT_COMPLETION_BASELINE_SOURCE_SCHEMA_VERSION,
            completedSourceTaskIds: [bad],
          }),
        (error: unknown) => error instanceof DevelopmentCompletionBaselineError,
        `expected parse reject: ${JSON.stringify(bad)}`,
      );
      // Bypassing parse must not open a bind hole.
      assert.throws(
        () => bindBaseline(plan, [bad]),
        (error: unknown) => error instanceof DevelopmentCompletionBaselineError,
        `expected bind reject: ${JSON.stringify(bad)}`,
      );
    }
  });

  it("rejects a baseline bound to one plan when checked against another", () => {
    const first = bindPlanFixture();
    const second = bindPlanFixture();
    assert.notEqual(first.plan.planDigest, second.plan.planDigest);

    const baseline = bindBaseline(first.plan, ["T001", "T002", "T003"]);
    assert.throws(
      () => assertTrustedDevelopmentCompletionBaseline(baseline, second.plan),
      throwsBaseline(/planSourceRevision|planDigest|sourceRepositoryKey/),
    );
    assert.throws(
      () => decodeOptionalCompletionBaseline(baseline, "baseline", second.plan),
      (error: unknown) => error instanceof DecodeError,
    );
  });

  it("rejects a forged planDigest / definitionDigest on the trusted baseline", () => {
    const { plan } = bindPlanFixture();
    const baseline = bindBaseline(plan, ["T001", "T002", "T003"]);

    const forgedPlanDigest: TrustedDevelopmentCompletionBaselineV1 = {
      ...baseline,
      planDigest: brandTaskPlanDigest(`sha256:${"9".repeat(64)}`),
    };
    assert.throws(
      () => assertTrustedDevelopmentCompletionBaseline(forgedPlanDigest, plan),
      throwsBaseline(/planDigest/),
    );

    const forgedTaskDigest: TrustedDevelopmentCompletionBaselineV1 = {
      ...baseline,
      tasks: [
        {
          ...baseline.tasks[0]!,
          definitionDigest: brandTaskDefinitionDigest(`sha256:${"8".repeat(64)}`),
        },
        ...baseline.tasks.slice(1),
      ],
    };
    assert.throws(
      () => assertTrustedDevelopmentCompletionBaseline(forgedTaskDigest, plan),
      throwsBaseline(/definitionDigest mismatch/),
    );
  });

  it("rejects an invalid baselineSourceLocator", () => {
    const { plan } = bindPlanFixture();
    for (const locator of ["", "/abs/path.json", "../escape.json", "a:b.json"]) {
      assert.throws(
        () =>
          bindTrustedDevelopmentCompletionBaseline({
            plan,
            baselineSourceLocator: locator,
            source: baselineSource(["T001"]),
          }),
        (error: unknown) => error instanceof DevelopmentCompletionBaselineError,
        `expected reject locator: ${JSON.stringify(locator)}`,
      );
    }
  });

  it("bridges to PlanAuthorityError for plan-boundary callers", () => {
    const { plan } = bindPlanFixture();
    assert.throws(
      () =>
        bindTrustedDevelopmentCompletionBaselineOrPlanError({
          plan,
          baselineSourceLocator: BASELINE_LOCATOR,
          source: baselineSource(["T900"]),
        }),
      (error: unknown) => isPlanAuthorityError(error),
    );
  });
});

// ---------------------------------------------------------------------------
// C — checkbox is a diagnostic, never bind authority
// ---------------------------------------------------------------------------

describe("TA019 C — Speckit checkbox is diagnostic only", () => {
  it("fails the diagnostic when a baseline id is unchecked or absent", () => {
    const unchecked = bindPlanFixture({ checked: false });
    assert.throws(
      () =>
        assertBaselineCheckboxConsistency({
          markdown: unchecked.markdown,
          source: baselineSource(["T001", "T002", "T003"]),
        }),
      throwsBaseline(/unchecked in plan markdown/),
    );

    const checked = bindPlanFixture({ checked: true });
    assert.throws(
      () =>
        assertBaselineCheckboxConsistency({
          markdown: checked.markdown,
          source: baselineSource(["T001", "T900"]),
        }),
      throwsBaseline(/absent from plan markdown/),
    );
    assert.doesNotThrow(() =>
      assertBaselineCheckboxConsistency({
        markdown: checked.markdown,
        source: baselineSource(["T001", "T002", "T003"]),
      }),
    );
  });

  it("bind itself ignores checkbox state — identical definition digests either way", () => {
    const unchecked = bindPlanFixture({ checked: false });
    const checked = bindPlanFixture({ checked: true });

    const uncheckedDigests = unchecked.plan.tasks.map((t) => t.definitionDigest);
    const checkedDigests = checked.plan.tasks.map((t) => t.definitionDigest);
    assert.deepEqual(uncheckedDigests, checkedDigests);

    // Bind succeeds against the all-unchecked plan even though the optional
    // checkbox diagnostic on that same Markdown would fail.
    const baseline = bindBaseline(unchecked.plan, ["T001", "T002", "T003"]);
    assert.equal(baseline.tasks.length, 3);
    assert.deepEqual(
      baseline.tasks.map((t) => t.definitionDigest),
      checked.plan.tasks
        .filter((t) => t.taskKey !== "t004")
        .map((t) => t.definitionDigest),
    );
  });
});

// ---------------------------------------------------------------------------
// D — retry-safe vs terminal classification matrix
// ---------------------------------------------------------------------------

describe("TA019 D — resume classification matrix", () => {
  const scope = brandScope("A".repeat(52));
  const identity = {
    executionScopeKey: scope,
    taskKey: "t004",
    requestCorrelationId: uuidV4For(7),
    correctionAttempts: 3,
  };

  function externalBlocked(): ExternalBlockedResult {
    const codes: NonEmptyExternalBlockCodes = ["external_prerequisite"];
    const implementation = blockedImplementation({
      scope,
      taskKey: identity.taskKey,
      correlation: identity.requestCorrelationId,
      logicalImplementationAttempt: 1,
      codes,
    });
    return {
      outcome: "blocked",
      kind: "external",
      executionScopeKey: scope,
      taskKey: identity.taskKey,
      requestCorrelationId: identity.requestCorrelationId,
      attempts: 1,
      implementation,
      review: blockedReview({
        implementation,
        logicalReviewAttempt: 1,
        renderAttempt: 1,
      }),
      externalBlockCodes: codes,
    };
  }

  it("every RunTask blocked outcome is retry-safe", () => {
    const blocked: readonly BlockedResult[] = [
      buildCorrectionLimitBlockedResult(identity),
      externalBlocked(),
    ];
    for (const result of blocked) {
      assert.equal(classifyBlockedForResume(result), "retry_safe", result.kind);
    }
  });

  it("RunTask failure codes classify exactly per the documented matrix", () => {
    const retrySafe: readonly WorkflowFailureCode[] = [
      "implementation_report_invalid",
      "review_result_invalid",
      "execution_draft_invalid",
      "review_revision_mismatch",
      "agent_policy_unavailable",
      "agent_policy_version_mismatch",
      "executor_attempt_interrupted",
      "reviewer_attempt_interrupted",
      "task_environment_unavailable",
    ];
    const terminal: readonly WorkflowFailureCode[] = [
      "orchestration_invariant_failed",
      "correlation_id_reused",
      "artifact_digest_mismatch",
    ];

    for (const code of retrySafe) {
      const failed: FailedResult = buildFailedResult(identity, code);
      assert.equal(classifyFailedForResume(failed), "retry_safe", code);
    }
    for (const code of terminal) {
      const failed: FailedResult = buildFailedResult(identity, code);
      assert.equal(classifyFailedForResume(failed), "terminal", code);
    }

    // The matrix is exhaustive over the closed WorkflowFailureCode union.
    assert.equal(retrySafe.length + terminal.length, 12);
    assert.deepEqual(
      [...TA019_RETRY_SAFE_DOCUMENTATION.retrySafe.runTaskFailed].sort(),
      [...retrySafe].sort(),
    );
    assert.deepEqual(
      [...TA019_RETRY_SAFE_DOCUMENTATION.terminal.runTaskFailed].sort(),
      [...terminal].sort(),
    );
  });

  it("supervisor failure kinds are never operator-resumable in place", () => {
    const kinds: readonly DevelopmentRunSupervisorFailureKind[] = [
      "no_eligible_task",
      "definition_proof_failed",
      "child_start_failed",
      "child_result_invalid",
      "child_identity_mismatch",
      "campaign_invariant_failed",
      "commit_child_start_failed",
      "commit_result_invalid",
      "commit_identity_mismatch",
      "continuation_rejected",
      "checkpoint_invalid",
      "none_eligible_partial",
      "campaign_payload_capacity_exceeded",
    ];
    for (const kind of kinds) {
      assert.equal(classifySupervisorFailureForResume(kind), "terminal", kind);
    }
    assert.deepEqual(
      [...TA019_RETRY_SAFE_DOCUMENTATION.terminal.supervisor].sort(),
      [...kinds].sort(),
    );
  });
});

// ---------------------------------------------------------------------------
// E — checkpoint v2 carries the baseline through Continue-As-New
// ---------------------------------------------------------------------------

describe("TA019 E — checkpoint v2 + completion prefix under a baseline", () => {
  it("carries the baseline and selects the post-baseline task as the first completion", () => {
    const { plan } = bindPlanFixture();
    const baseline = bindBaseline(plan, ["T001", "T002", "T003"]);
    const t004 = buildCompletion(plan, "t004", 11);

    const checkpoint = buildDevelopmentRunCheckpoint({
      plan,
      completed: [t004],
      executionBaseRevision: t004.committedRevision,
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      completionBaseline: baseline,
    });

    assert.equal(
      checkpoint.schemaVersion,
      DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2,
    );
    assert.equal(isCheckpointV2(checkpoint), true);
    assert.equal(checkpointCompletionBaseline(checkpoint), baseline);
    assert.equal(checkpoint.completed.length, 1);
    assert.equal(checkpoint.completed[0]!.taskKey, "t004");

    const decoded = decodeDevelopmentRunCheckpoint(
      JSON.parse(JSON.stringify(checkpoint)),
    );
    assert.equal(
      decoded.schemaVersion,
      DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2,
    );
    const decodedBaseline = checkpointCompletionBaseline(decoded);
    assert.ok(decodedBaseline);
    assert.equal(decodedBaseline!.baselineDigest, baseline.baselineDigest);
  });

  it("assertCompletionPrefix requires the baseline to authorize the first completion", () => {
    const { plan } = bindPlanFixture();
    const baseline = bindBaseline(plan, ["T001", "T002", "T003"]);
    const t004 = buildCompletion(plan, "t004", 12);

    assert.doesNotThrow(() =>
      assertCompletionPrefix(plan, [t004], baseline),
    );
    // Without the baseline, t004 is unreachable (t001 would be first).
    assert.throws(
      () => assertCompletionPrefix(plan, [t004]),
      (error: unknown) => error instanceof DevelopmentRunCheckpointError,
    );
    assert.throws(
      () => assertCompletionPrefix(plan, [t004], null),
      (error: unknown) => error instanceof DevelopmentRunCheckpointError,
    );
  });

  it("rejects a completion that re-does a baseline task", () => {
    const { plan } = bindPlanFixture();
    const baseline = bindBaseline(plan, ["T001", "T002", "T003"]);
    const t001 = buildCompletion(plan, "t001", 13);
    assert.throws(
      () => assertCompletionPrefix(plan, [t001], baseline),
      (error: unknown) =>
        error instanceof DevelopmentRunCheckpointError &&
        /deterministic selection prefix/.test(error.message),
    );
  });

  it("v1 checkpoints stay baseline-free; v2 checkpoints accept an explicit null", () => {
    const { plan } = bindPlanFixture();
    const baseline = bindBaseline(plan, ["T001", "T002", "T003"]);
    const t004 = buildCompletion(plan, "t004", 14);

    const v2Null = buildDevelopmentRunCheckpoint({
      plan,
      completed: [
        buildCompletion(plan, "t001", 15),
      ],
      executionBaseRevision: buildCompletion(plan, "t001", 15)
        .committedRevision,
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      completionBaseline: null,
    });
    assert.equal(
      v2Null.schemaVersion,
      DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2,
    );
    assert.equal(checkpointCompletionBaseline(v2Null), null);

    const v1 = buildDevelopmentRunCheckpoint({
      plan,
      completed: [buildCompletion(plan, "t001", 16)],
      executionBaseRevision: buildCompletion(plan, "t001", 16).committedRevision,
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    assert.equal(v1.schemaVersion, DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION);
    assert.equal(isCheckpointV2(v1), false);
    assert.equal(checkpointCompletionBaseline(v1), null);

    // A v1 checkpoint may never smuggle a baseline field.
    assert.throws(
      () =>
        decodeDevelopmentRunCheckpoint({
          ...v1,
          completionBaseline: baseline,
        }),
      (error: unknown) => error instanceof DecodeError,
    );
    // A v2 checkpoint whose baseline belongs to a different plan fails closed.
    const other = bindPlanFixture();
    assert.throws(
      () =>
        decodeDevelopmentRunCheckpoint({
          schemaVersion: DEVELOPMENT_RUN_CHECKPOINT_SCHEMA_VERSION_V2,
          plan: other.plan,
          completed: [t004],
          completionBaseline: baseline,
          executionBaseRevision: t004.committedRevision,
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          status: "running",
        }),
      (error: unknown) => error instanceof DecodeError,
    );
  });
});

// ---------------------------------------------------------------------------
// F — start vs adopt input; status decode compatibility
// ---------------------------------------------------------------------------

describe("TA019 F — DevelopmentRunInput start vs adopt", () => {
  it("ordinary start carries an explicit null baseline; adopt carries the bound baseline", () => {
    const { plan } = bindPlanFixture();
    const baseline = bindBaseline(plan, ["T001", "T002", "T003"]);

    const startInput = decodeDevelopmentRunInput({
      plan,
      executionBaseRevision: plan.planSourceRevision,
      runTaskRequestCorrelationId: uuidV4For(21),
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      completionBaseline: null,
    });
    assert.equal(startInput.completionBaseline, null);

    const adoptInput = decodeDevelopmentRunInput({
      plan,
      executionBaseRevision: plan.planSourceRevision,
      runTaskRequestCorrelationId: uuidV4For(22),
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      completionBaseline: baseline,
    });
    assert.ok(adoptInput.completionBaseline);
    assert.equal(
      adoptInput.completionBaseline!.baselineDigest,
      baseline.baselineDigest,
    );
    assert.equal(adoptInput.completionBaseline!.tasks.length, 3);

    // Pre-TA019 payloads (no key at all) still decode.
    const legacyInput = decodeDevelopmentRunInput({
      plan,
      executionBaseRevision: plan.planSourceRevision,
      runTaskRequestCorrelationId: uuidV4For(23),
      orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
      policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    assert.equal("completionBaseline" in legacyInput, false);
  });

  it("rejects a baseline bound to a different plan and any completed[] injection", () => {
    const first = bindPlanFixture();
    const second = bindPlanFixture();
    const foreignBaseline = bindBaseline(second.plan, ["T001", "T002", "T003"]);

    assert.throws(
      () =>
        decodeDevelopmentRunInput({
          plan: first.plan,
          executionBaseRevision: first.plan.planSourceRevision,
          runTaskRequestCorrelationId: uuidV4For(24),
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          completionBaseline: foreignBaseline,
        }),
      (error: unknown) => error instanceof DecodeError,
    );

    assert.throws(
      () =>
        decodeDevelopmentRunInput({
          plan: first.plan,
          executionBaseRevision: first.plan.planSourceRevision,
          runTaskRequestCorrelationId: uuidV4For(25),
          orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
          policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          completionBaseline: null,
          completed: [],
        }),
      (error: unknown) => error instanceof DecodeError,
    );
  });
});

describe("TA019 F — status decode accepts pre-TA019 and TA019 shapes", () => {
  const planDigest = `sha256:${"a".repeat(64)}`;
  const baseStatus = {
    stage: "TASK_RUNNING" as const,
    planDigest,
    activeTaskKey: "t004",
    sourceRunTaskWorkflowId: buildWorkflowId(REPO_KEY, "t004"),
    sourceRunTaskFirstExecutionRunId: uuidV4For(31),
    completedCount: 1,
    executionBaseRevision: treeRevisionFor(31),
    commitWorkflowId: null,
  };

  it("defaults the TA019 fields when replaying a pre-TA019 status", () => {
    const status = decodeDevelopmentRunStatus(baseStatus);
    assert.equal(status.campaignStatus, "running");
    assert.equal(status.baselineCompletedCount, 0);
    assert.equal(status.autonomousCompletedCount, 1);
    assert.equal(status.pauseReason, null);
    assert.equal(status.resumeAllowed, false);
  });

  it("decodes the paused TA019 status with a bounded pause reason", () => {
    const reasons: readonly DevelopmentRunPauseReason[] = [
      "operator_requested",
      "run_task_blocked",
      "run_task_failed_retryable",
      "after_commit_before_next",
    ];
    for (const reason of reasons) {
      const status = decodeDevelopmentRunStatus({
        ...baseStatus,
        stage: "PAUSED",
        campaignStatus: "paused",
        baselineCompletedCount: 96,
        autonomousCompletedCount: 1,
        pauseReason: reason,
        resumeAllowed: true,
      });
      assert.equal(status.stage, "PAUSED");
      assert.equal(status.campaignStatus, "paused");
      assert.equal(status.pauseReason, reason);
      assert.equal(status.resumeAllowed, true);
      assert.equal(status.baselineCompletedCount, 96);
    }
  });

  it("fails closed on partial / inconsistent TA019 status fields", () => {
    // Partial set.
    assert.throws(
      () =>
        decodeDevelopmentRunStatus({ ...baseStatus, campaignStatus: "paused" }),
      (error: unknown) => error instanceof DecodeError,
    );
    // PAUSED stage without the TA019 field set.
    assert.throws(
      () => decodeDevelopmentRunStatus({ ...baseStatus, stage: "PAUSED" }),
      (error: unknown) => error instanceof DecodeError,
    );
    // paused without a reason.
    assert.throws(
      () =>
        decodeDevelopmentRunStatus({
          ...baseStatus,
          campaignStatus: "paused",
          baselineCompletedCount: 0,
          autonomousCompletedCount: 1,
          pauseReason: null,
          resumeAllowed: true,
        }),
      (error: unknown) => error instanceof DecodeError,
    );
    // running with a reason.
    assert.throws(
      () =>
        decodeDevelopmentRunStatus({
          ...baseStatus,
          campaignStatus: "running",
          baselineCompletedCount: 0,
          autonomousCompletedCount: 1,
          pauseReason: "operator_requested",
          resumeAllowed: false,
        }),
      (error: unknown) => error instanceof DecodeError,
    );
    // unknown reason.
    assert.throws(
      () =>
        decodeDevelopmentRunStatus({
          ...baseStatus,
          campaignStatus: "paused",
          baselineCompletedCount: 0,
          autonomousCompletedCount: 1,
          pauseReason: "operator_felt_like_it",
          resumeAllowed: true,
        }),
      (error: unknown) => error instanceof DecodeError,
    );
    // autonomousCompletedCount must mirror completedCount.
    assert.throws(
      () =>
        decodeDevelopmentRunStatus({
          ...baseStatus,
          campaignStatus: "running",
          baselineCompletedCount: 96,
          autonomousCompletedCount: 97,
          pauseReason: null,
          resumeAllowed: false,
        }),
      (error: unknown) => error instanceof DecodeError,
    );
  });
});

// ---------------------------------------------------------------------------
// G — adopt / pause / resume CLI boundary
// ---------------------------------------------------------------------------

describe("TA019 G — development:adopt CLI boundary", () => {
  const validArgv = [
    "--repository-key",
    REPO_KEY,
    "--plan-source-revision",
    "a".repeat(40),
    "--source-plan-locator",
    PLAN_LOCATOR,
    "--baseline-source-locator",
    BASELINE_LOCATOR,
    "--orchestration-policy-version",
    "1.0.0",
    "--policy-version",
    "1.0.0",
  ];

  it("parses exactly the allowlisted flags", () => {
    const request = parseDevelopmentAdoptCliArgv(validArgv);
    assert.deepEqual(request, {
      repositoryKey: REPO_KEY,
      planSourceRevision: "a".repeat(40),
      sourcePlanLocator: PLAN_LOCATOR,
      baselineSourceLocator: BASELINE_LOCATOR,
      orchestrationPolicyVersion: "1.0.0",
      policyVersion: "1.0.0",
    });
    assert.deepEqual([...DEVELOPMENT_ADOPT_CLI_ALLOWED_FLAGS].sort(), [
      "baseline-source-locator",
      "budget-stop-threshold-percent",
      "max-phases-per-run",
      "max-provider-invocations",
      "max-tasks-per-run",
      "max-total-tokens",
      "orchestration-policy-version",
      "plan-source-revision",
      "policy-version",
      "repository-key",
      "source-plan-locator",
    ]);
  });

  it("requires every required flag", () => {
    for (const flag of DEVELOPMENT_ADOPT_CLI_REQUIRED_FLAGS) {
      const index = validArgv.indexOf(`--${flag}`);
      const argv = [...validArgv];
      argv.splice(index, 2);
      assert.throws(
        () => parseDevelopmentAdoptCliArgv(argv),
        new RegExp(`missing --${flag}`),
      );
    }
  });

  it("rejects every banned authority-override flag", () => {
    for (const flag of DEVELOPMENT_ADOPT_CLI_BANNED_FLAGS) {
      assert.throws(
        () => parseDevelopmentAdoptCliArgv([...validArgv, `--${flag}`, "x"]),
        new RegExp(`forbidden flag --${flag}`),
      );
    }
    // Adopt is the only command that may name the baseline artifact.
    assert.equal(
      (DEVELOPMENT_ADOPT_CLI_BANNED_FLAGS as readonly string[]).includes(
        "baseline-source-locator",
      ),
      false,
    );
    assert.equal(
      (DEVELOPMENT_START_CLI_BANNED_FLAGS as readonly string[]).includes(
        "baseline-source-locator",
      ),
      true,
    );
  });

  it("rejects unknown flags, positionals, duplicates and missing values", () => {
    assert.throws(
      () => parseDevelopmentAdoptCliArgv([...validArgv, "--unknown", "x"]),
      /unknown flag --unknown/,
    );
    assert.throws(
      () => parseDevelopmentAdoptCliArgv([...validArgv, "stray"]),
      /unexpected positional argument/,
    );
    assert.throws(
      () =>
        parseDevelopmentAdoptCliArgv([
          ...validArgv,
          "--repository-key",
          "other",
        ]),
      /duplicate flag --repository-key/,
    );
    assert.throws(
      () =>
        parseDevelopmentAdoptCliArgv([
          ...validArgv.slice(0, -1),
          "--policy-version",
        ]),
      /missing value|duplicate flag/,
    );
  });
});

describe("TA019 G — development:pause / development:resume CLI boundary", () => {
  const workflowId = "lewo:development:v1:ta019-demo:" + "a".repeat(64);

  it("accepts only --workflow-id", () => {
    assert.deepEqual(DEVELOPMENT_CONTROL_CLI_ALLOWED_FLAGS, ["workflow-id"]);
    for (const parse of [
      parseDevelopmentPauseCliArgv,
      parseDevelopmentResumeCliArgv,
    ]) {
      assert.deepEqual(parse(["--workflow-id", workflowId]), { workflowId });
      assert.throws(() => parse([]), /missing --workflow-id/);
      assert.throws(() => parse([workflowId]), /unexpected positional/);
      assert.throws(() => parse(["--workflow-id"]), /missing value/);
      assert.throws(
        () => parse(["--workflow-id", workflowId, "--workflow-id", workflowId]),
        /duplicate flag/,
      );
    }
  });

  it("rejects any attempt to redirect campaign authority", () => {
    for (const parse of [
      parseDevelopmentPauseCliArgv,
      parseDevelopmentResumeCliArgv,
    ]) {
      for (const flag of [
        "task-key",
        "repository-key",
        "plan-digest",
        "plan-source-revision",
        "source-plan-locator",
        "baseline-source-locator",
        "execution-base-revision",
        "completed",
        "request-correlation-id",
      ]) {
        assert.throws(
          () => parse(["--workflow-id", workflowId, `--${flag}`, "x"]),
          new RegExp(`forbidden flag --${flag}`),
          `expected reject --${flag}`,
        );
      }
    }
  });

  it("the pause / resume signal API carries no arguments beyond workflowId", () => {
    assert.equal(
      REQUEST_DEVELOPMENT_RUN_PAUSE_SIGNAL,
      "requestDevelopmentRunPause",
    );
    assert.equal(
      REQUEST_DEVELOPMENT_RUN_RESUME_SIGNAL,
      "requestDevelopmentRunResume",
    );
    // (client, workflowId) — no taskKey / plan / completions / correlation id.
    assert.equal(pauseDevelopmentRun.length, 2);
    assert.equal(resumeDevelopmentRun.length, 2);
  });

  it("the resumable-campaign patch id is frozen", () => {
    assert.equal(TA019_RESUMABLE_CAMPAIGN_PATCH, "ta019-resumable-campaign-v1");
  });
});

// ---------------------------------------------------------------------------
// H — product plan proof (001 Speckit plan at HEAD)
//
// Split:
//   1) Stable/dynamic smoke — derives baseline count + next frontier from the
//      trusted baseline file (no hardcoded historical count in the algorithm).
//   2) Explicit current-frontier canary — documents today's T104/T105 edge and
//      is the only place that must update after ordinary human product acceptance.
// ---------------------------------------------------------------------------

const PRODUCT_REPO_KEY = "lewo";
const PRODUCT_PLAN_LOCATOR = "agent-orchestration/test/fixtures/plans/product-plan.md";
const PRODUCT_BASELINE_LOCATOR =
  "agent-orchestration/test/fixtures/plans/product-plan-baseline.json";

function productRepositoryRoot(): string | null {
  const root = path.resolve(agentOrchestrationRoot(), "..");
  if (!fs.existsSync(path.join(root, ".git"))) {
    return null;
  }
  if (!fs.existsSync(path.join(root, PRODUCT_PLAN_LOCATOR))) {
    return null;
  }
  if (!fs.existsSync(path.join(root, PRODUCT_BASELINE_LOCATOR))) {
    return null;
  }
  return root;
}

/**
 * Read the baseline JSON at the exact plan revision when it is committed,
 * falling back to the reviewed working-tree artifact before it lands.
 */
function readProductBaselineJson(
  repositoryRoot: string,
  planSourceRevision: string,
): string {
  try {
    return readPlanBlobAtRevision({
      repositoryRoot,
      planSourceRevision: decodeTreeRevision(planSourceRevision),
      sourcePlanLocator: PRODUCT_BASELINE_LOCATOR,
    });
  } catch {
    return fs.readFileSync(
      path.join(repositoryRoot, PRODUCT_BASELINE_LOCATOR),
      "utf8",
    );
  }
}

function sourceTaskIdToTaskKey(sourceTaskId: string): string {
  assert.match(sourceTaskId, /^T\d{3}$/);
  return sourceTaskId.toLowerCase();
}

describe("TA019 H — product 001 plan adoption proof", () => {
  const repositoryRoot = productRepositoryRoot();

  it(
    "binds canonical plan + baseline and derives a contiguous unique frontier",
    {
      skip:
        repositoryRoot === null
          ? "product plan/baseline not present"
          : false,
    },
    () => {
      assert.ok(repositoryRoot);
      const head = runGit(repositoryRoot!, ["rev-parse", "HEAD"]);
      const registry = new ConfigRepositoryRegistry({
        repositoryKey: PRODUCT_REPO_KEY,
        repositoryRoot: repositoryRoot!,
      });
      const plan = bindTrustedPlanWithRegistry(
        {
          repositoryKey: PRODUCT_REPO_KEY,
          planSourceRevision: head,
          sourcePlanLocator: PRODUCT_PLAN_LOCATOR,
        },
        registry,
      );
      // Product campaign plan size is stable for feature 001.
      assert.equal(plan.tasks.length, 332);

      const source = parseDevelopmentCompletionBaselineSource(
        JSON.parse(readProductBaselineJson(repositoryRoot!, head)) as unknown,
      );
      assert.ok(source.completedSourceTaskIds.length > 0);
      assert.equal(source.completedSourceTaskIds[0], "T001");

      // Contiguous T001..TN derived from the trusted baseline file — not a
      // hardcoded historical count embedded in TA019 algorithm tests.
      const baselineCount = source.completedSourceTaskIds.length;
      for (let i = 0; i < baselineCount; i += 1) {
        assert.equal(
          source.completedSourceTaskIds[i],
          `T${String(i + 1).padStart(3, "0")}`,
        );
      }
      const lastCompleted =
        source.completedSourceTaskIds[baselineCount - 1]!;
      assert.match(lastCompleted, /^T\d{3}$/);

      const baseline = bindTrustedDevelopmentCompletionBaseline({
        plan,
        baselineSourceLocator: PRODUCT_BASELINE_LOCATOR,
        source,
      });
      assert.equal(baseline.tasks.length, baselineCount);
      assert.equal(baseline.planDigest, plan.planDigest);
      assert.equal(baseline.planSourceRevision, plan.planSourceRevision);

      const projected = projectBaselineForEligibility(baseline);
      const selection = selectEligibleTask({ plan, completed: projected });
      const markdown = readPlanBlobAtRevision({
        repositoryRoot: repositoryRoot!,
        planSourceRevision: decodeTreeRevision(head),
        sourcePlanLocator: PRODUCT_PLAN_LOCATOR,
      });
      assert.doesNotThrow(() => assertBaselineCheckboxConsistency({ markdown, source }));
      if (baselineCount === plan.tasks.length) {
        assert.equal(selection.kind, "none_eligible", "completed features must not reopen tasks");
        return;
      }
      assert.equal(selection.kind, "eligible");
      if (selection.kind !== "eligible") return;

      // Unique next = first plan ordinal after the contiguous baseline prefix.
      const expectedNextOrdinal = baselineCount + 1;
      const expectedNextKey = `t${String(expectedNextOrdinal).padStart(3, "0")}`;
      assert.equal(selection.task.taskKey, expectedNextKey);
      assert.equal(
        selection.task.taskKey,
        sourceTaskIdToTaskKey(
          `T${String(expectedNextOrdinal).padStart(3, "0")}`,
        ),
      );

      const baselineKeys = new Set(baseline.tasks.map((task) => task.taskKey));
      assert.equal(baselineKeys.has(selection.task.taskKey), false);
      assert.equal(baselineKeys.size, baselineCount);
      assert.equal(
        typeof selection.task.definitionDigest,
        "string",
        "single-task authority carries exactly one definitionDigest",
      );

      // Future tasks remain in the bound plan as context only.
      const planKeys = new Set(plan.tasks.map((task) => task.taskKey));
      assert.equal(planKeys.has(selection.task.taskKey), true);
      if (expectedNextOrdinal < 332) {
        const later = `t${String(expectedNextOrdinal + 1).padStart(3, "0")}`;
        assert.equal(planKeys.has(later), true);
        assert.notEqual(selection.task.taskKey, later);
      }

    },
  );

  it(
    "product-frontier canary: working baseline matches committed HEAD",
    {
      skip:
        repositoryRoot === null
          ? "product plan/baseline not present"
          : false,
    },
    () => {
      // Keep the frontier tied to trusted HEAD without hard-coding an ordinal.
      assert.ok(repositoryRoot);
      const head = runGit(repositoryRoot!, ["rev-parse", "HEAD"]);
      const registry = new ConfigRepositoryRegistry({
        repositoryKey: PRODUCT_REPO_KEY,
        repositoryRoot: repositoryRoot!,
      });
      const plan = bindTrustedPlanWithRegistry(
        {
          repositoryKey: PRODUCT_REPO_KEY,
          planSourceRevision: head,
          sourcePlanLocator: PRODUCT_PLAN_LOCATOR,
        },
        registry,
      );
      const source = parseDevelopmentCompletionBaselineSource(
        JSON.parse(
          fs.readFileSync(
            path.join(repositoryRoot!, PRODUCT_BASELINE_LOCATOR),
            "utf8",
          ),
        ) as unknown,
      );
      const committedSource = parseDevelopmentCompletionBaselineSource(
        JSON.parse(
          runGit(repositoryRoot!, ["show", `HEAD:${PRODUCT_BASELINE_LOCATOR}`]),
        ) as unknown,
      );
      assert.deepEqual(source, committedSource);
      const baseline = bindTrustedDevelopmentCompletionBaseline({
        plan,
        baselineSourceLocator: PRODUCT_BASELINE_LOCATOR,
        source,
      });
      const selection = selectEligibleTask({
        plan,
        completed: projectBaselineForEligibility(baseline),
      });
      if (baseline.tasks.length === plan.tasks.length) {
        assert.equal(selection.kind, "none_eligible", "completed feature has no frontier");
        return;
      }
      assert.equal(selection.kind, "eligible");
      if (selection.kind !== "eligible") return;
      assert.equal(
        selection.task.taskKey,
        `t${String(source.completedSourceTaskIds.length + 1).padStart(3, "0")}`,
      );
    },
  );
});

// ---------------------------------------------------------------------------
// Single-task atomicity / context-aware scope — instruction + selector proofs
// ---------------------------------------------------------------------------

describe("TA019 single-task atomicity — production instruction builders", () => {
  function executorInput(taskKey: string): RunExecutorInput {
    return {
      workspaceRef: {
        __brand: "WorkspaceRef" as const,
        id: "ws1." + "a".repeat(64),
      },
      executionScopeKey: brandExecutionScopeKey("A".repeat(52)),
      taskKey,
      requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
      agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    };
  }

  it("executor instruction encodes one-task authority, context-only neighbors, and justified prior-code edits", () => {
    const instruction = buildExecutorInstruction(executorInput("t097"));
    assert.match(instruction, /one authorized repository task/);
    assert.match(instruction, /Assigned taskKey: t097/);
    assert.match(instruction, /SINGLE-TASK EXECUTION AUTHORITY/);
    assert.match(instruction, /CONTEXT IS NOT EXECUTION AUTHORITY/);
    assert.match(instruction, /MAY inspect the whole repository/);
    assert.match(instruction, /CONTEXT ONLY/);
    assert.match(
      instruction,
      /does NOT authorize implementing that other task/,
    );
    assert.match(
      instruction,
      /Do not proactively implement, complete, mark complete/,
    );
    assert.match(instruction, /PREVIOUSLY ACCEPTED CODE/);
    assert.match(
      instruction,
      /MAY be modified when necessary for the CURRENT/,
    );
    assert.match(instruction, /NOT automatically scope creep/);
    assert.match(instruction, /not historical file ownership/);
    assert.match(
      instruction,
      /Why was this pre-existing code changed for THIS task/,
    );
    assert.match(instruction, /requirementMapping/);
    assert.match(instruction, /implementationNotes/);
    assert.match(instruction, /deviations/);
    assert.match(instruction, /VALIDATION EVIDENCE/);
    assert.match(
      instruction,
      /evidence for the CURRENT task only/,
    );
    assert.match(instruction, /Implement ONLY the assigned taskKey/);
    assert.match(instruction, /Stop after the assigned task/);
    assert.doesNotMatch(instruction, /phaseKey/);
    assert.doesNotMatch(instruction, /Phase 12/);
  });

  it("reviewer instruction encodes single-task review, justified old-code edits, and future-task scope violations", () => {
    const input = {
      implementation: {
        reportTaskId: "T097",
        policyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      },
    } as unknown as RunReviewerInput;
    const instruction = buildReviewerInstruction(input);
    assert.match(instruction, /SINGLE-TASK REVIEW BOUNDARY/);
    assert.match(instruction, /Review exactly one task/);
    assert.match(instruction, /task_id": "T097"/);
    assert.match(instruction, /CONTEXT IS ALLOWED/);
    assert.match(instruction, /Future\/neighbor tasks are context only/);
    assert.match(
      instruction,
      /not automatically out of scope/,
    );
    assert.match(instruction, /Do NOT reject by path age/);
    assert.match(
      instruction,
      /necessary and justified by the currently assigned task/,
    );
    assert.match(
      instruction,
      /Proactive future-task implementation is a scope violation/,
    );
    assert.match(instruction, /scope_violations/);
    assert.match(instruction, /changes_required/);
    assert.match(
      instruction,
      /Unrelated refactoring, unrelated cleanup, or unjustified changes/,
    );
  });

  it("correction instruction preserves same-task scope and does not authorize the next task", () => {
    const correction: RunCorrectionInput = {
      workspaceRef: {
        __brand: "WorkspaceRef" as const,
        id: "ws1." + "a".repeat(64),
      },
      executionScopeKey: brandExecutionScopeKey("A".repeat(52)),
      taskKey: "t097",
      requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd",
      logicalImplementationAttempt: 1,
      renderAttempt: 0,
      agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      trigger: {
        kind: "changes_required",
        implementationReport: {
          ref: decodeArtifactRef(`ar1.${"11".repeat(32)}`),
          digest: brandArtifactDigest(`sha256:${"aa".repeat(32)}`),
        },
        reviewResult: {
          ref: decodeArtifactRef(`ar1.${"22".repeat(32)}`),
          digest: brandArtifactDigest(`sha256:${"bb".repeat(32)}`),
        },
      },
    };
    const instruction = buildCorrectionInstruction({
      correction,
      evidenceTexts: {
        primary: "implementation report evidence",
        secondary: "reviewer feedback for T097 only",
      },
    });
    assert.match(instruction, /Assigned taskKey: t097/);
    assert.match(instruction, /SAME-TASK CORRECTION BOUNDARY/);
    assert.match(
      instruction,
      /Correction preserves the same assigned taskKey: t097/,
    );
    assert.match(
      instruction,
      /never cause you to start a neighboring or\nfuture task/,
    );
    assert.match(instruction, /Stop after correcting the assigned task/);
    assert.match(instruction, /CONTEXT IS NOT EXECUTION AUTHORITY/);
    assert.doesNotMatch(instruction, /Assigned taskKey: t098/);
  });
});

describe("TA019 single-task atomicity — multiple eligible roots stay serial", () => {
  it("selectEligibleTask chooses exactly one of three independent roots (lowest ordinal)", () => {
    const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta019-serial-"));
    try {
      runGit(repoRoot, ["init"]);
      runGit(repoRoot, ["config", "user.email", "ta019@example.com"]);
      runGit(repoRoot, ["config", "user.name", "TA019"]);
      runGit(repoRoot, ["checkout", "-b", "main"]);
      const planPath = path.join(repoRoot, "specs/demo/tasks.md");
      fs.mkdirSync(path.dirname(planPath), { recursive: true });
      fs.writeFileSync(
        planPath,
        [
          "# Tasks",
          "",
          "## Phase 1: Test",
          "",
          "- [ ] T010 First independent root (depends: none)",
          "- [ ] T011 Second independent root (depends: none)",
          "- [ ] T012 Third independent root (depends: none)",
          "",
        ].join("\n"),
      );
      runGit(repoRoot, ["add", "-A"]);
      runGit(repoRoot, ["commit", "-m", "three independent roots"]);
      const head = runGit(repoRoot, ["rev-parse", "HEAD"]);
      const registry = new ConfigRepositoryRegistry({
        repositoryKey: "ta019-serial",
        repositoryRoot: repoRoot,
      });
      const plan = bindTrustedPlanWithRegistry(
        {
          repositoryKey: "ta019-serial",
          planSourceRevision: head,
          sourcePlanLocator: "specs/demo/tasks.md",
        },
        registry,
      );
      assert.equal(plan.tasks.length, 3);

      const first = selectEligibleTask({ plan, completed: [] });
      assert.equal(first.kind, "eligible");
      if (first.kind !== "eligible") return;
      assert.equal(first.task.taskKey, "t010");

      const afterFirst = selectEligibleTask({
        plan,
        completed: [
          {
            taskKey: "t010",
            definitionDigest: plan.tasks[0]!.definitionDigest,
          },
        ],
      });
      assert.equal(afterFirst.kind, "eligible");
      if (afterFirst.kind !== "eligible") return;
      assert.equal(afterFirst.task.taskKey, "t011");

      const afterSecond = selectEligibleTask({
        plan,
        completed: [
          {
            taskKey: "t010",
            definitionDigest: plan.tasks[0]!.definitionDigest,
          },
          {
            taskKey: "t011",
            definitionDigest: plan.tasks[1]!.definitionDigest,
          },
        ],
      });
      assert.equal(afterSecond.kind, "eligible");
      if (afterSecond.kind !== "eligible") return;
      assert.equal(afterSecond.task.taskKey, "t012");
    } finally {
      fs.rmSync(repoRoot, { recursive: true, force: true });
    }
  });
});
