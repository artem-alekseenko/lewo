/**
 * TA016 focused unit coverage — Development Run Supervisor.
 *
 * Scope: pure functions, decoders, canonicalizers, and single-Activity
 * MockActivityEnvironment checks. Full DevelopmentRunWorkflow /
 * RunTaskWorkflow parent-child Temporal execution belongs in
 * `ta016-development-run.integration.test.ts` (see TA016-coverage.md).
 */

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { ApplicationFailure } from "@temporalio/common";
import { MockActivityEnvironment } from "@temporalio/testing";
import {
  DEVELOPMENT_RUN_WORKFLOW_ID_PREFIX,
  assertDevelopmentRunWorkflowIdMatches,
  buildDevelopmentRunWorkflowId,
  parseDevelopmentRunWorkflowId,
  planDigestHex,
} from "../src/pure/development-run-workflow-id.js";
import {
  DEVELOPMENT_START_CLI_BANNED_FLAGS,
  parseDevelopmentStartCliArgv,
} from "../src/client/development-run-cli.js";
import {
  DEVELOPMENT_RUN_START_ID_POLICIES,
  startDevelopmentRunWorkflow,
} from "../src/client/start-development-run.js";
import { proveTestRuntimeFreshness } from "./helpers/ta026-runtime-freshness.js";
import {
  loadAuthorizedRerunBaseAuthority,
  resolveTrustedBaseRevision,
} from "../src/client/rerun-base-authority.js";
import {
  bindTrustedPlanWithRegistry,
  buildTrustedTaskExecutionAuthority,
  createPlanActivities,
  isPlanAuthorityError,
  resolveExactTaskDefinitionFromAuthority,
  resolveTrustedTaskDefinition,
  selectEligibleTask,
  TASK_EXECUTION_AUTHORITY_SCHEMA_VERSION,
  type TrustedPlanSnapshot,
  type TrustedTaskExecutionAuthority,
} from "../src/plan/index.js";
import { ORDINARY_CHECKS_VERIFICATION_AUTHORITY } from "../src/plan/verification-authority.js";
import { ConfigRepositoryRegistry } from "../src/workspace/repository-registry.js";
import {
  decodeDevelopmentRunInput,
  decodeDevelopmentRunResult,
  decodeTrustedTaskExecutionAuthority,
} from "../src/decode/development-run.js";
import { decodeRunTaskInput, decodeRunTaskWorkflowInput } from "../src/decode/input.js";
import { DecodeError } from "../src/decode/errors.js";
import { brandExecutionScopeKey } from "../src/decode/artifacts.js";
import {
  brandTaskDefinitionDigest,
  brandTaskPlanDigest,
} from "../src/decode/digests.js";
import {
  buildDevelopmentRunBlockedResult,
  buildDevelopmentRunCancelledResult,
  buildDevelopmentRunSupervisorFailedResult,
  buildDevelopmentRunTaskFailedResult,
  buildReadyForExplicitCommitResult,
} from "../src/pure/development-run-terminal.js";
import { buildCorrectionInstruction } from "../src/executor/correction-instruction.js";
import { buildExecutorInstruction } from "../src/executor/instruction.js";
import {
  canonicalizeRunExecutorInput,
  digestRunExecutorInput,
} from "../src/canonical/activity-input.js";
import { SUPPORTED_AGENT_POLICY_VERSION, SUPPORTED_ORCHESTRATION_POLICY_VERSION } from "../src/contracts/enums.js";
import {
  DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
  type DevelopmentRunAuthorityIdentity,
} from "../src/contracts/development-run.js";
import type { RunCorrectionInput, RunExecutorInput } from "../src/contracts/executor.js";
import type { WorkspaceRef } from "../src/contracts/identifiers.js";
import { prepareReadyForCommitFixture } from "./helpers/ta012-fixtures.js";
import { binding } from "./helpers/ta011-fixtures.js";
import {
  buildCancelledResult,
  buildCorrectionLimitBlockedResult,
  buildFailedResult,
} from "../src/pure/terminal-results.js";
import { deriveExecutionScopeKey } from "../src/pure/execution-scope.js";

const REPO_KEY = "ta016-demo";
const PLAN_LOCATOR = "specs/demo/tasks.md";
const NAMESPACE = "lewo-agent-dev";
const FIXED_CORRELATION = "aaaaaaaa-bbbb-4ccc-8ddd-111111111111";
const POLICY = {
  orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  policyVersion: "1.0.0",
} as const;

function runGit(cwd: string, args: string[]): string {
  const result = spawnSync("git", args, { cwd, encoding: "utf8" });
  if (result.status !== 0) {
    throw new Error(
      `git ${args.join(" ")} failed: ${result.stderr || result.stdout}`,
    );
  }
  return (result.stdout ?? "").trim();
}

function writePlan(repoRoot: string, content: string): void {
  const abs = path.join(repoRoot, PLAN_LOCATOR);
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  fs.writeFileSync(abs, content, "utf8");
}

function commitAll(repoRoot: string, message: string): string {
  runGit(repoRoot, ["add", "-A"]);
  runGit(repoRoot, ["commit", "-m", message]);
  return runGit(repoRoot, ["rev-parse", "HEAD"]);
}

function makePlanRepo(initialPlan: string): {
  repoRoot: string;
  revision: string;
  registry: ConfigRepositoryRegistry;
  resolveRoot: (key: string) => string;
} {
  const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta016-"));
  runGit(repoRoot, ["init"]);
  runGit(repoRoot, ["config", "user.email", "ta016@example.test"]);
  runGit(repoRoot, ["config", "user.name", "TA016"]);
  runGit(repoRoot, ["checkout", "-b", "main"]);
  writePlan(repoRoot, initialPlan);
  const revision = commitAll(repoRoot, "initial plan");
  const registry = new ConfigRepositoryRegistry({
    repositoryKey: REPO_KEY,
    repositoryRoot: repoRoot,
  });
  return {
    repoRoot,
    revision,
    registry,
    resolveRoot: (key) => registry.resolve(key),
  };
}

/** Sample plan from the TA016 brief: T001/T002 roots, T003 depends T001. */
const SAMPLE_PLAN = `# Tasks

## Phase 1: Test

- [ ] T001 First root FROZEN_SENTINEL_TA016 (depends: none)
- [ ] T002 Second root (depends: none)
- [ ] T003 Depends (depends: T001)
`;

// ---------------------------------------------------------------------------
// A — Campaign workflow ID
// ---------------------------------------------------------------------------

describe("TA016 A — campaign workflow ID", () => {
  const DIGEST_A = `sha256:${"a".repeat(64)}` as const;
  const DIGEST_B = `sha256:${"b".repeat(64)}` as const;

  it("is deterministic for identical repositoryKey + planDigest", () => {
    const id1 = buildDevelopmentRunWorkflowId(REPO_KEY, DIGEST_A);
    const id2 = buildDevelopmentRunWorkflowId(REPO_KEY, DIGEST_A);
    assert.equal(id1, id2);
    assert.equal(id1, `lewo:development:v1:${REPO_KEY}:${"a".repeat(64)}`);
  });

  it("validates repositoryKey grammar before composing the id", () => {
    assert.throws(() => buildDevelopmentRunWorkflowId("bad:repo", DIGEST_A));
    assert.throws(() => buildDevelopmentRunWorkflowId("", DIGEST_A));
    assert.throws(() => buildDevelopmentRunWorkflowId("Also-Bad", DIGEST_A));
  });

  it("validates planDigest grammar before composing the id", () => {
    assert.throws(() =>
      buildDevelopmentRunWorkflowId(REPO_KEY, "not-a-digest"),
    );
    assert.throws(() =>
      buildDevelopmentRunWorkflowId(REPO_KEY, `sha256:${"z".repeat(64)}`),
    );
    assert.throws(() =>
      buildDevelopmentRunWorkflowId(REPO_KEY, `sha256:${"a".repeat(63)}`),
    );
  });

  it("produces different ids for different planDigest with the same repositoryKey", () => {
    const idA = buildDevelopmentRunWorkflowId(REPO_KEY, DIGEST_A);
    const idB = buildDevelopmentRunWorkflowId(REPO_KEY, DIGEST_B);
    assert.notEqual(idA, idB);
  });

  it("assertDevelopmentRunWorkflowIdMatches accepts the exact id and rejects any mismatch", () => {
    const id = buildDevelopmentRunWorkflowId(REPO_KEY, DIGEST_A);
    assert.doesNotThrow(() =>
      assertDevelopmentRunWorkflowIdMatches(id, REPO_KEY, DIGEST_A),
    );
    assert.throws(() =>
      assertDevelopmentRunWorkflowIdMatches(id, REPO_KEY, DIGEST_B),
    );
    assert.throws(() =>
      assertDevelopmentRunWorkflowIdMatches(id, "other-repo", DIGEST_A),
    );
  });

  it("parseDevelopmentRunWorkflowId round-trips and fails closed on malformed ids", () => {
    const id = buildDevelopmentRunWorkflowId(REPO_KEY, DIGEST_A);
    const parsed = parseDevelopmentRunWorkflowId(id);
    assert.equal(parsed.repositoryKey, REPO_KEY);
    assert.equal(parsed.planDigest, DIGEST_A);

    for (const bad of [
      "lewo:v1:demo-repo:demo-task",
      `lewo:development:v1:${REPO_KEY}:`,
      `lewo:development:v1::${"a".repeat(64)}`,
      `lewo:development:v1:${REPO_KEY}:${"g".repeat(64)}`,
      "not-even-close",
    ]) {
      assert.throws(
        () => parseDevelopmentRunWorkflowId(bad),
        `expected reject: ${bad}`,
      );
    }
  });

  it("planDigestHex extracts the exact hex tail and rejects malformed digests", () => {
    assert.equal(planDigestHex(DIGEST_A), "a".repeat(64));
    assert.throws(() => planDigestHex("sha256:short"));
    assert.throws(() => planDigestHex(`sha256:${"g".repeat(64)}`));
  });

  it("carries no Temporal run id — identity is repositoryKey + planDigest only", () => {
    const id = buildDevelopmentRunWorkflowId(REPO_KEY, DIGEST_A);
    const rest = id.slice(DEVELOPMENT_RUN_WORKFLOW_ID_PREFIX.length);
    // Exactly two colon-delimited segments after the fixed prefix.
    assert.equal(rest.split(":").length, 2);
    assert.doesNotMatch(id, /run/i);
  });
});

// ---------------------------------------------------------------------------
// B — Start CLI boundary
// ---------------------------------------------------------------------------

describe("TA016 B — development:start CLI boundary", () => {
  const validArgv = [
    "--repository-key",
    REPO_KEY,
    "--plan-source-revision",
    "a".repeat(40),
    "--source-plan-locator",
    PLAN_LOCATOR,
    "--orchestration-policy-version",
    "1.0.0",
    "--policy-version",
    "1.0.0",
  ];

  it("accepts the exact allowed flag set", () => {
    const parsed = parseDevelopmentStartCliArgv(validArgv);
    assert.deepEqual(parsed, {
      repositoryKey: REPO_KEY,
      planSourceRevision: "a".repeat(40),
      sourcePlanLocator: PLAN_LOCATOR,
      orchestrationPolicyVersion: "1.0.0",
      policyVersion: "1.0.0",
    });
  });

  it("rejects unexpected positional before the first flag", () => {
    assert.throws(
      () => parseDevelopmentStartCliArgv(["junk", ...validArgv]),
      (error: unknown) =>
        error instanceof Error &&
        error.message === "unexpected positional argument: junk",
    );
  });

  it("rejects unexpected positional between flag pairs", () => {
    assert.throws(
      () =>
        parseDevelopmentStartCliArgv([
          "--repository-key",
          REPO_KEY,
          "junk",
          "--plan-source-revision",
          "a".repeat(40),
          "--source-plan-locator",
          PLAN_LOCATOR,
          "--orchestration-policy-version",
          "1.0.0",
          "--policy-version",
          "1.0.0",
        ]),
      (error: unknown) =>
        error instanceof Error &&
        error.message === "unexpected positional argument: junk",
    );
  });

  it("rejects unexpected trailing positional", () => {
    assert.throws(
      () => parseDevelopmentStartCliArgv([...validArgv, "trailing"]),
      (error: unknown) =>
        error instanceof Error &&
        error.message === "unexpected positional argument: trailing",
    );
  });

  it("rejects duplicate allowed flags (no last-flag-wins)", () => {
    assert.throws(
      () =>
        parseDevelopmentStartCliArgv([
          ...validArgv,
          "--repository-key",
          "attacker",
        ]),
      (error: unknown) =>
        error instanceof Error &&
        error.message === "duplicate flag --repository-key",
    );
  });

  it("rejects an arbitrary unknown flag", () => {
    assert.throws(
      () => parseDevelopmentStartCliArgv([...validArgv, "--foo", "bar"]),
      (error: unknown) =>
        error instanceof Error && error.message === "unknown flag --foo",
    );
  });

  it("rejects unknown flag that appears as a duplicate-style attack alone", () => {
    assert.throws(
      () => parseDevelopmentStartCliArgv(["--foo", "bar", ...validArgv]),
      (error: unknown) =>
        error instanceof Error && error.message === "unknown flag --foo",
    );
  });

  it("rejects when a required flag is missing", () => {
    const withoutPolicyVersion = validArgv.slice(0, -2);
    assert.throws(
      () => parseDevelopmentStartCliArgv(withoutPolicyVersion),
      (error: unknown) =>
        error instanceof Error &&
        error.message === "missing --policy-version",
    );
  });

  it("rejects missing value for an allowed flag", () => {
    assert.throws(
      () =>
        parseDevelopmentStartCliArgv([
          "--repository-key",
          "--plan-source-revision",
          "a".repeat(40),
        ]),
      (error: unknown) =>
        error instanceof Error &&
        error.message === "missing value for --repository-key",
    );
  });

  // Covers caller task-key / base-revision / request-correlation-id /
  // plan-digest / execution-scope-key / completed / target-ref /
  // commit-message / accepted-revision, and all three budget overrides.
  for (const flag of DEVELOPMENT_START_CLI_BANNED_FLAGS) {
    it(`rejects caller-controlled --${flag}`, () => {
      assert.throws(
        () =>
          parseDevelopmentStartCliArgv([
            ...validArgv,
            `--${flag}`,
            "attacker-value",
          ]),
        (error: unknown) =>
          error instanceof Error && error.message === `forbidden flag --${flag}`,
      );
    });
  }
});

// ---------------------------------------------------------------------------
// C / D / R — trusted plan binding + independent executionBaseRevision +
// client wiring
// ---------------------------------------------------------------------------

describe("TA016 C — trusted plan binding", () => {
  it("binds from the exact Git revision via bindTrustedPlanWithRegistry", () => {
    const { revision, registry } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    assert.equal(plan.sourceRepositoryKey, REPO_KEY);
    assert.equal(plan.planSourceRevision, revision);
    assert.equal(plan.sourcePlanLocator, PLAN_LOCATOR);
    assert.equal(plan.tasks.length, 3);
    assert.deepEqual(
      plan.tasks.map((t) => t.taskKey),
      ["t001", "t002", "t003"],
    );
  });

  it("mutable working-tree edits after bind do not change planDigest on rebind", () => {
    const { repoRoot, revision, registry } = makePlanRepo(SAMPLE_PLAN);
    const request = {
      repositoryKey: REPO_KEY,
      planSourceRevision: revision,
      sourcePlanLocator: PLAN_LOCATOR,
    };
    const before = bindTrustedPlanWithRegistry(request, registry);

    // Uncommitted working-tree mutation only — must not become authority.
    writePlan(
      repoRoot,
      SAMPLE_PLAN.replace("First root", "Attacker-mutated root"),
    );

    const after = bindTrustedPlanWithRegistry(request, registry);
    assert.equal(after.planDigest, before.planDigest);
    assert.deepEqual(after.tasks, before.tasks);
  });
});

describe("TA016 D/R — executionBaseRevision independent of planSourceRevision", () => {
  it("planSourceRevision (frozen) and executionBaseRevision (tip) may be distinct SHAs", async () => {
    const { repoRoot, revision: planSourceRevision } = makePlanRepo(SAMPLE_PLAN);

    // Advance the trusted branch tip AFTER freezing the plan source revision.
    fs.writeFileSync(path.join(repoRoot, "unrelated.txt"), "advance\n", "utf8");
    const tipRevision = commitAll(repoRoot, "advance base");
    assert.notEqual(planSourceRevision, tipRevision);

    const authority = loadAuthorizedRerunBaseAuthority({
      LEWO_REPOSITORY_KEY: REPO_KEY,
      LEWO_REPOSITORY_ROOT: repoRoot,
      LEWO_COMMIT_TARGET_REF: "refs/heads/main",
    });
    const executionBaseRevision = resolveTrustedBaseRevision({
      authority,
      repositoryKey: REPO_KEY,
    });
    assert.equal(executionBaseRevision, tipRevision);
    assert.notEqual(executionBaseRevision, planSourceRevision);

    let captured: Record<string, unknown> | undefined;
    const client = {
      workflow: {
        start: async (_name: string, options: Record<string, unknown>) => {
          captured = options;
          return {
            workflowId: options.workflowId as string,
            firstExecutionRunId: "run-dev-1",
          };
        },
      },
    };

    const registry = new ConfigRepositoryRegistry({
      repositoryKey: REPO_KEY,
      repositoryRoot: repoRoot,
    });
    const expectedPlan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision,
        sourcePlanLocator: PLAN_LOCATOR,
        verificationAuthority: ORDINARY_CHECKS_VERIFICATION_AUTHORITY,
      },
      registry,
    );

    const response = await startDevelopmentRunWorkflow(
      client as never,
      { address: "127.0.0.1:7233", namespace: NAMESPACE },
      {
        repositoryKey: REPO_KEY,
        planSourceRevision,
        sourcePlanLocator: PLAN_LOCATOR,
        ...POLICY,
      },
      {
        loadBaseAuthority: () => authority,
        createCorrelationId: () => FIXED_CORRELATION,
        proveRuntimeFreshness: proveTestRuntimeFreshness,
      },
    );

    assert.equal(
      response.workflowId,
      buildDevelopmentRunWorkflowId(REPO_KEY, expectedPlan.planDigest),
    );
    assert.equal(response.planSourceRevision, planSourceRevision);
    assert.equal(response.executionBaseRevision, tipRevision);
    assert.notEqual(response.planSourceRevision, response.executionBaseRevision);

    assert.equal(captured?.workflowIdConflictPolicy, "FAIL");
    assert.equal(captured?.workflowIdReusePolicy, "REJECT_DUPLICATE");
    const args = captured?.args as unknown[];
    const input = args?.[0] as {
      runTaskRequestCorrelationId: string;
      executionBaseRevision: string;
      plan: { planSourceRevision: string };
    };
    assert.equal(input.runTaskRequestCorrelationId, FIXED_CORRELATION);
    assert.equal(input.executionBaseRevision, tipRevision);
    assert.equal(input.plan.planSourceRevision, planSourceRevision);
    // Trusted start input never carries caller taskKey/completed/etc.
    assert.equal("taskKey" in input, false);
    assert.equal("completed" in input, false);
  });
});

// ---------------------------------------------------------------------------
// E — deterministic eligible selection
// ---------------------------------------------------------------------------

describe("TA016 E — deterministic eligible selection", () => {
  it("selects t001 only for completed: [] (T001 ordinal 0, T002 ordinal 1, T003 depends T001)", () => {
    const { revision, registry } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );

    const selection = selectEligibleTask({ plan, completed: [] });
    assert.equal(selection.kind, "eligible");
    if (selection.kind !== "eligible") return;
    assert.equal(selection.task.taskKey, "t001");
    assert.equal(selection.task.ordinal, 0);
  });

  it("never returns none_eligible for a well-formed acyclic plan with roots and completed: []", () => {
    const { revision, registry } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const selection = selectEligibleTask({ plan, completed: [] });
    assert.notEqual(selection.kind, "none_eligible");
  });
});

// ---------------------------------------------------------------------------
// F — definition proof / TrustedTaskExecutionAuthority
// ---------------------------------------------------------------------------

describe("TA016 F — trusted task execution authority + definition proof", () => {
  it("buildTrustedTaskExecutionAuthority drops canonicalUtf8 / full definition body", () => {
    const { revision, registry, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const resolved = resolveTrustedTaskDefinition(plan, "t001", {
      resolveRepositoryRoot: resolveRoot,
    });
    assert.match(resolved.canonicalUtf8, /FROZEN_SENTINEL_TA016/);

    const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });
    assert.equal(authority.schemaVersion, TASK_EXECUTION_AUTHORITY_SCHEMA_VERSION);
    assert.equal(authority.taskKey, "t001");
    assert.equal(authority.definitionDigest, resolved.definitionDigest);
    assert.equal(authority.planDigest, plan.planDigest);
    assert.equal("canonicalUtf8" in authority, false);
    assert.equal("instruction" in authority, false);
    assert.equal("canonical" in authority, false);
    assert.equal(
      JSON.stringify(authority).includes("FROZEN_SENTINEL_TA016"),
      false,
    );
  });

  it("resolveExactTaskDefinitionFromAuthority proves the frozen definition from Git", () => {
    const { revision, registry, resolveRoot, repoRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const resolved = resolveTrustedTaskDefinition(plan, "t001", {
      resolveRepositoryRoot: resolveRoot,
    });
    const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });

    // Mutate working-tree tasks.md after bind — authority must still resolve A.
    writePlan(
      repoRoot,
      SAMPLE_PLAN.replace("FROZEN_SENTINEL_TA016", "MUTATED_SENTINEL_TA016"),
    );

    const proved = resolveExactTaskDefinitionFromAuthority(authority, {
      resolveRepositoryRoot: resolveRoot,
    });
    assert.equal(proved.taskKey, "t001");
    assert.equal(proved.definitionDigest, resolved.definitionDigest);
    assert.match(proved.canonical.instruction, /FROZEN_SENTINEL_TA016/);
    assert.doesNotMatch(proved.canonical.instruction, /MUTATED_SENTINEL_TA016/);
    assert.doesNotMatch(
      fs.readFileSync(path.join(repoRoot, PLAN_LOCATOR), "utf8"),
      /FROZEN_SENTINEL_TA016/,
    );
  });

  it("resolveExactTaskDefinitionFromAuthority fails closed on definitionDigest mismatch", () => {
    const { revision, registry, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const resolved = resolveTrustedTaskDefinition(plan, "t001", {
      resolveRepositoryRoot: resolveRoot,
    });
    const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });
    const corrupted: TrustedTaskExecutionAuthority = {
      ...authority,
      definitionDigest: brandTaskDefinitionDigest(
        `sha256:${"9".repeat(64)}`,
      ),
    };

    assert.throws(
      () =>
        resolveExactTaskDefinitionFromAuthority(corrupted, {
          resolveRepositoryRoot: resolveRoot,
        }),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "definition_digest_mismatch",
    );
  });

  it("proveTrustedTaskDefinition Activity requires the exact DevelopmentRunWorkflow parent context", async () => {
    const { revision, registry } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const activities = createPlanActivities(registry);
    const expectedWorkflowId = buildDevelopmentRunWorkflowId(
      REPO_KEY,
      plan.planDigest,
    );

    const okEnv = new MockActivityEnvironment({
      namespace: NAMESPACE,
      workflowExecution: {
        workflowId: expectedWorkflowId,
        runId: "run-observational-only",
      },
    });
    const authority = (await okEnv.run(activities.proveTrustedTaskDefinition, {
      plan,
      taskKey: "t001",
    })) as TrustedTaskExecutionAuthority;
    assert.equal(authority.taskKey, "t001");
    assert.equal("canonicalUtf8" in authority, false);

    // Wrong scheduling Workflow identity (forged campaign parent) fails closed.
    const wrongEnv = new MockActivityEnvironment({
      namespace: NAMESPACE,
      workflowExecution: {
        workflowId: `lewo:v1:${REPO_KEY}:t001`,
        runId: "run-observational-only",
      },
    });
    await assert.rejects(() =>
      wrongEnv.run(activities.proveTrustedTaskDefinition, {
        plan,
        taskKey: "t001",
      }),
    );
  });
});

// ---------------------------------------------------------------------------
// G — event history body exclusion
// ---------------------------------------------------------------------------

describe("TA016 G — event history body exclusion", () => {
  it("decoded compact TrustedTaskExecutionAuthority has an exact field set with no instruction body", () => {
    const { revision, registry, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const resolved = resolveTrustedTaskDefinition(plan, "t001", {
      resolveRepositoryRoot: resolveRoot,
    });
    const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });

    // Round-trip through JSON (as it would cross an Activity/Workflow boundary).
    const roundTripped = decodeTrustedTaskExecutionAuthority(
      JSON.parse(JSON.stringify(authority)),
    );
    assert.deepEqual(Object.keys(roundTripped).sort(), [
      "definitionDigest",
      "planDigest",
      "planSourceRevision",
      "schemaVersion",
      "sourcePlanLocator",
      "sourceRepositoryKey",
      "taskKey",
    ]);
    assert.equal(
      JSON.stringify(roundTripped).includes("FROZEN_SENTINEL_TA016"),
      false,
    );
  });

  it("buildExecutorInstruction frozen section carries the sentinel but the compact authority JSON does not", () => {
    const { revision, registry, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const resolved = resolveTrustedTaskDefinition(plan, "t001", {
      resolveRepositoryRoot: resolveRoot,
    });
    const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });

    const instruction = buildExecutorInstruction(baseExecutorInput("t001"), {
      taskDefinitionAuthority: authority,
      frozenDefinitionCanonicalUtf8: resolved.canonicalUtf8,
    });

    assert.match(instruction, /FROZEN_SENTINEL_TA016/);
    // Provider/process instruction carries the frozen body. Compact authority
    // (Workflow/Activity payload) must never contain it.
    assert.doesNotMatch(JSON.stringify(authority), /FROZEN_SENTINEL_TA016/);
  });
});

// ---------------------------------------------------------------------------
// H — campaign-authorized RunTask boundary (pure functions)
// ---------------------------------------------------------------------------

describe("TA016 H — campaign-authorized RunTask boundary (pure)", () => {
  function makeAuthority(): {
    plan: TrustedPlanSnapshot;
    revision: string;
    authority: TrustedTaskExecutionAuthority;
  } {
    const { revision, registry, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const resolved = resolveTrustedTaskDefinition(plan, "t001", {
      resolveRepositoryRoot: resolveRoot,
    });
    const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });
    return { plan, revision, authority };
  }

  it("decodeRunTaskInput rejects taskDefinitionAuthority even when structurally valid", () => {
    const { revision, authority } = makeAuthority();
    assert.throws(
      () =>
        decodeRunTaskInput({
          repositoryKey: REPO_KEY,
          taskKey: "t001",
          baseRevision: revision,
          requestCorrelationId: FIXED_CORRELATION,
          ...POLICY,
          taskDefinitionAuthority: authority,
        }),
      (error: unknown) =>
        error instanceof DecodeError &&
        error.message.includes("taskDefinitionAuthority is forbidden"),
    );
  });

  it("decodeRunTaskWorkflowInput accepts a structurally valid campaign authority", () => {
    const { revision, authority } = makeAuthority();
    const decoded = decodeRunTaskWorkflowInput({
      repositoryKey: REPO_KEY,
      taskKey: "t001",
      baseRevision: revision,
      requestCorrelationId: FIXED_CORRELATION,
      ...POLICY,
      taskDefinitionAuthority: authority,
    });
    assert.deepEqual(decoded.taskDefinitionAuthority, authority);
  });

  it("expected campaign parent workflowId is derived only from authority repositoryKey + planDigest", () => {
    const { plan, authority } = makeAuthority();
    const expectedParentId = buildDevelopmentRunWorkflowId(
      authority.sourceRepositoryKey,
      authority.planDigest,
    );
    assert.equal(
      expectedParentId,
      buildDevelopmentRunWorkflowId(REPO_KEY, plan.planDigest),
    );

    // A forged authority claiming a foreign repositoryKey computes a
    // different expected parent id — this is the basis for the Temporal
    // parent-workflowId proof performed inside RunTaskWorkflow
    // (assertCampaignTaskDefinitionAuthority is not exported; the full
    // live-parent proof is covered by
    // ta016-development-run.integration.test.ts).
    const forged: TrustedTaskExecutionAuthority = {
      ...authority,
      sourceRepositoryKey: "other-repo",
    };
    const forgedParentId = buildDevelopmentRunWorkflowId(
      forged.sourceRepositoryKey,
      forged.planDigest,
    );
    assert.notEqual(forgedParentId, expectedParentId);
  });
});

// ---------------------------------------------------------------------------
// I / J — executor frozen definition + legacy byte-compat + ActivityInputDigest
// ---------------------------------------------------------------------------

function baseExecutorInput(taskKey: string): RunExecutorInput {
  const workspaceRef: WorkspaceRef = {
    __brand: "WorkspaceRef" as const,
    id: "ws1." + "a".repeat(64),
  };
  return {
    workspaceRef,
    executionScopeKey: brandExecutionScopeKey("A".repeat(52)),
    taskKey,
    requestCorrelationId: FIXED_CORRELATION,
    logicalImplementationAttempt: 0,
    renderAttempt: 0,
    agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
  };
}

describe("TA016 I — executor instruction legacy byte-compat + frozen section", () => {
  it("buildExecutorInstruction without authority is byte-compatible with the legacy base prompt", () => {
    const input = baseExecutorInput("t001");
    const instruction = buildExecutorInstruction(input);
    assert.doesNotMatch(instruction, /TRUSTED FROZEN TASK DEFINITION/);
    assert.doesNotMatch(instruction, /FROZEN_SENTINEL_TA016/);

    const firstLines = instruction.split("\n").slice(0, 6).join("\n");
    assert.equal(
      firstLines,
      [
        "You are the coding-agent executor for one authorized repository task.",
        "",
        `Assigned taskKey: ${input.taskKey}`,
        `Agent policy version: ${input.agentPolicyVersion}`,
        `Logical implementation attempt: ${input.logicalImplementationAttempt}`,
        `Executor render attempt: ${input.renderAttempt}`,
      ].join("\n"),
    );
  });

  it("buildExecutorInstruction with frozen options includes the sentinel and the TRUSTED FROZEN section", () => {
    const { revision, registry, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const resolved = resolveTrustedTaskDefinition(plan, "t001", {
      resolveRepositoryRoot: resolveRoot,
    });
    const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });

    const instruction = buildExecutorInstruction(baseExecutorInput("t001"), {
      taskDefinitionAuthority: authority,
      frozenDefinitionCanonicalUtf8: resolved.canonicalUtf8,
    });

    assert.match(instruction, /=== TRUSTED FROZEN TASK DEFINITION ===/);
    assert.match(instruction, /=== END TRUSTED FROZEN TASK DEFINITION ===/);
    assert.match(instruction, /FROZEN_SENTINEL_TA016/);
    assert.match(
      instruction,
      new RegExp(`Plan digest: ${authority.planDigest}`),
    );
    assert.match(
      instruction,
      /A mutable\/current tasks\.md entry with the same taskKey MUST NOT replace or/,
    );
  });
});

describe("TA016 J — RunExecutorInput canonicalization / ActivityInputDigest", () => {
  it("canonicalizeRunExecutorInput without authority matches the pre-TA016 schema field set only", () => {
    const input = baseExecutorInput("t001");
    const canonical = canonicalizeRunExecutorInput(input);
    const parsed = JSON.parse(canonical) as Record<string, unknown>;
    assert.deepEqual(Object.keys(parsed).sort(), [
      "agentPolicyVersion",
      "executionScopeKey",
      "logicalImplementationAttempt",
      "renderAttempt",
      "requestCorrelationId",
      "schemaVersion",
      "taskKey",
      "workspaceRef",
    ]);
    assert.equal("taskDefinitionAuthority" in parsed, false);
  });

  it("canonicalizeRunExecutorInput with authority includes taskDefinitionAuthority and changes the digest", () => {
    const { revision, registry, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const resolved = resolveTrustedTaskDefinition(plan, "t001", {
      resolveRepositoryRoot: resolveRoot,
    });
    const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });

    const withoutAuthority = baseExecutorInput("t001");
    const withAuthority: RunExecutorInput = {
      ...withoutAuthority,
      taskDefinitionAuthority: authority,
    };

    const canonicalWith = canonicalizeRunExecutorInput(withAuthority);
    const parsedWith = JSON.parse(canonicalWith) as Record<string, unknown>;
    assert.ok("taskDefinitionAuthority" in parsedWith);
    const embeddedAuthority = parsedWith.taskDefinitionAuthority as Record<
      string,
      unknown
    >;
    assert.equal(embeddedAuthority.taskKey, "t001");
    assert.equal("canonicalUtf8" in embeddedAuthority, false);
    assert.equal(
      canonicalWith.includes("FROZEN_SENTINEL_TA016"),
      false,
    );

    const digestWithout = digestRunExecutorInput(withoutAuthority);
    const digestWith = digestRunExecutorInput(withAuthority);
    assert.notEqual(digestWithout, digestWith);
  });
});

// ---------------------------------------------------------------------------
// decodeDevelopmentRunInput caller-authority rejection
// ---------------------------------------------------------------------------

describe("TA016 — decodeDevelopmentRunInput caller-authority rejection", () => {
  it("accepts the closed DevelopmentRunInput field set", () => {
    const { revision, registry } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const decoded = decodeDevelopmentRunInput({
      plan,
      executionBaseRevision: revision,
      runTaskRequestCorrelationId: FIXED_CORRELATION,
      ...POLICY,
    });
    assert.equal(decoded.plan.planDigest, plan.planDigest);
    assert.equal(decoded.executionBaseRevision, revision);
  });

  const BANNED_DEVELOPMENT_RUN_INPUT_FIELDS = [
    "planId",
    "taskKey",
    "completed",
    "targetRef",
    "commitMessage",
    "acceptedRevision",
    "baseRevision",
    "requestCorrelationId",
    "maxCorrectionAttempts",
    "maxExecutorRenderAttempts",
    "maxReviewRenderAttempts",
    "executionScopeKey",
  ] as const;

  for (const field of BANNED_DEVELOPMENT_RUN_INPUT_FIELDS) {
    it(`rejects caller-supplied ${field}`, () => {
      const { revision, registry } = makePlanRepo(SAMPLE_PLAN);
      const plan = bindTrustedPlanWithRegistry(
        {
          repositoryKey: REPO_KEY,
          planSourceRevision: revision,
          sourcePlanLocator: PLAN_LOCATOR,
        },
        registry,
      );
      assert.throws(
        () =>
          decodeDevelopmentRunInput({
            plan,
            executionBaseRevision: revision,
            runTaskRequestCorrelationId: FIXED_CORRELATION,
            ...POLICY,
            [field]: "attacker-value",
          }),
        (error: unknown) => error instanceof DecodeError,
      );
    });
  }
});

// ---------------------------------------------------------------------------
// decodeDevelopmentRunResult terminal shapes
// ---------------------------------------------------------------------------

describe("TA016 — decodeDevelopmentRunResult terminal shapes", () => {
  it("decodes ready_for_explicit_commit with a valid nested ReadyForCommitResult", () => {
    const { revision, registry } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const fixture = prepareReadyForCommitFixture();

    const decoded = decodeDevelopmentRunResult({
      schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
      outcome: "ready_for_explicit_commit",
      planDigest: plan.planDigest,
      sourceRepositoryKey: plan.sourceRepositoryKey,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
      executionBaseRevision: plan.planSourceRevision,
      taskKey: "t001",
      definitionDigest: plan.tasks[0]!.definitionDigest,
      sourceRunTaskWorkflowId: `lewo:v1:${REPO_KEY}:t001`,
      sourceRunTaskFirstExecutionRunId: "run-1",
      readyForCommit: fixture.readyForCommit,
    });

    assert.equal(decoded.outcome, "ready_for_explicit_commit");
    if (decoded.outcome !== "ready_for_explicit_commit") return;
    assert.equal(decoded.taskKey, "t001");
    assert.equal(decoded.readyForCommit.outcome, "ready_for_commit");
    assert.equal(
      decoded.readyForCommit.acceptedRevision,
      fixture.readyForCommit.acceptedRevision,
    );
  });

  it("decodes a supervisor-kind failed result and rejects an unknown supervisorFailureKind", () => {
    const { revision, registry } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const base = {
      schemaVersion: DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION,
      outcome: "failed" as const,
      kind: "supervisor" as const,
      planDigest: plan.planDigest,
      sourceRepositoryKey: plan.sourceRepositoryKey,
      planSourceRevision: plan.planSourceRevision,
      sourcePlanLocator: plan.sourcePlanLocator,
      executionBaseRevision: plan.planSourceRevision,
      workflowFailureCode: "orchestration_invariant_failed" as const,
    };

    const decoded = decodeDevelopmentRunResult({
      ...base,
      supervisorFailureKind: "no_eligible_task",
    });
    assert.equal(decoded.outcome, "failed");
    if (decoded.outcome !== "failed" || decoded.kind !== "supervisor") return;
    assert.equal(decoded.supervisorFailureKind, "no_eligible_task");
    assert.equal("taskKey" in decoded, false);

    assert.throws(
      () =>
        decodeDevelopmentRunResult({
          ...base,
          supervisorFailureKind: "not_a_real_kind",
        }),
      (error: unknown) => error instanceof DecodeError,
    );
  });
});

// ---------------------------------------------------------------------------
// Campaign start id policies
// ---------------------------------------------------------------------------

describe("TA016 — campaign start id policies", () => {
  it("uses FAIL conflict + REJECT_DUPLICATE reuse on ordinary campaign start", () => {
    assert.deepEqual(DEVELOPMENT_RUN_START_ID_POLICIES, {
      workflowIdConflictPolicy: "FAIL",
      workflowIdReusePolicy: "REJECT_DUPLICATE",
    });
  });
});

// ---------------------------------------------------------------------------
// Terminal result pure builders
// ---------------------------------------------------------------------------

describe("TA016 — terminal result pure builders", () => {
  it("buildReadyForExplicitCommitResult composes identity + readyForCommit unchanged", () => {
    const fixture = prepareReadyForCommitFixture();
    const identity: DevelopmentRunAuthorityIdentity = {
      planDigest: brandTaskPlanDigest(`sha256:${"a".repeat(64)}`),
      sourceRepositoryKey: REPO_KEY,
      planSourceRevision: "a".repeat(40),
      sourcePlanLocator: PLAN_LOCATOR,
      executionBaseRevision: "b".repeat(40),
      taskKey: "t001",
      definitionDigest: brandTaskDefinitionDigest(`sha256:${"c".repeat(64)}`),
      sourceRunTaskWorkflowId: `lewo:v1:${REPO_KEY}:t001`,
      sourceRunTaskFirstExecutionRunId: "run-1",
    };

    const result = buildReadyForExplicitCommitResult({
      identity,
      readyForCommit: fixture.readyForCommit,
    });
    assert.equal(result.schemaVersion, DEVELOPMENT_RUN_RESULT_SCHEMA_VERSION);
    assert.equal(result.outcome, "ready_for_explicit_commit");
    assert.equal(result.taskKey, "t001");
    assert.equal(result.readyForCommit, fixture.readyForCommit);
  });

  it("buildDevelopmentRunSupervisorFailedResult omits absent optional identity fields", () => {
    const result = buildDevelopmentRunSupervisorFailedResult({
      planDigest: brandTaskPlanDigest(`sha256:${"a".repeat(64)}`),
      sourceRepositoryKey: REPO_KEY,
      planSourceRevision: "a".repeat(40),
      sourcePlanLocator: PLAN_LOCATOR,
      executionBaseRevision: "b".repeat(40),
      supervisorFailureKind: "no_eligible_task",
    });
    assert.equal(result.outcome, "failed");
    assert.equal(result.kind, "supervisor");
    assert.equal(result.workflowFailureCode, "orchestration_invariant_failed");
    assert.equal("taskKey" in result, false);
    assert.equal("definitionDigest" in result, false);
    assert.equal("sourceRunTaskWorkflowId" in result, false);
    assert.equal("sourceRunTaskFirstExecutionRunId" in result, false);
  });

  it("buildDevelopmentRunSupervisorFailedResult includes optional identity fields when provided", () => {
    const result = buildDevelopmentRunSupervisorFailedResult({
      planDigest: brandTaskPlanDigest(`sha256:${"a".repeat(64)}`),
      sourceRepositoryKey: REPO_KEY,
      planSourceRevision: "a".repeat(40),
      sourcePlanLocator: PLAN_LOCATOR,
      executionBaseRevision: "b".repeat(40),
      supervisorFailureKind: "definition_proof_failed",
      taskKey: "t001",
      definitionDigest: brandTaskDefinitionDigest(`sha256:${"c".repeat(64)}`),
      sourceRunTaskWorkflowId: `lewo:v1:${REPO_KEY}:t001`,
      sourceRunTaskFirstExecutionRunId: "run-1",
    });
    assert.equal(result.taskKey, "t001");
    assert.equal(result.sourceRunTaskWorkflowId, `lewo:v1:${REPO_KEY}:t001`);
    assert.equal(result.sourceRunTaskFirstExecutionRunId, "run-1");
  });

  it("L/M/N — blocked/cancelled/failed child terminals map to campaign outcomes", () => {
    const identity: DevelopmentRunAuthorityIdentity = {
      planDigest: brandTaskPlanDigest(`sha256:${"a".repeat(64)}`),
      sourceRepositoryKey: REPO_KEY,
      planSourceRevision: "a".repeat(40),
      sourcePlanLocator: PLAN_LOCATOR,
      executionBaseRevision: "b".repeat(40),
      taskKey: "t001",
      definitionDigest: brandTaskDefinitionDigest(`sha256:${"c".repeat(64)}`),
      sourceRunTaskWorkflowId: `lewo:v1:${REPO_KEY}:t001`,
      sourceRunTaskFirstExecutionRunId: "run-1",
    };
    const scope = brandExecutionScopeKey("A".repeat(52));
    const terminalId = {
      executionScopeKey: scope,
      taskKey: "t001",
      requestCorrelationId: FIXED_CORRELATION,
      correctionAttempts: 1,
    };

    const blockedChild = buildCorrectionLimitBlockedResult(terminalId);
    const blocked = buildDevelopmentRunBlockedResult({
      identity,
      runTaskResult: blockedChild,
    });
    assert.equal(blocked.outcome, "blocked");
    assert.equal(blocked.runTaskResult.kind, "correction_limit");
    assert.equal(decodeDevelopmentRunResult(blocked).outcome, "blocked");

    const cancelledChild = buildCancelledResult(terminalId);
    const cancelled = buildDevelopmentRunCancelledResult({
      identity,
      runTaskResult: cancelledChild,
    });
    assert.equal(cancelled.outcome, "cancelled");
    assert.equal(decodeDevelopmentRunResult(cancelled).outcome, "cancelled");

    const failedChild = buildFailedResult(
      terminalId,
      "orchestration_invariant_failed",
    );
    const failed = buildDevelopmentRunTaskFailedResult({
      identity,
      runTaskResult: failedChild,
    });
    assert.equal(failed.outcome, "failed");
    assert.equal(failed.kind, "run_task");
    const decodedFailed = decodeDevelopmentRunResult(failed);
    assert.equal(decodedFailed.outcome, "failed");
    if (decodedFailed.outcome === "failed") {
      assert.equal(decodedFailed.kind, "run_task");
    }
  });
});

// ---------------------------------------------------------------------------
// I — correction retains frozen definition; P — child identity derive check
// ---------------------------------------------------------------------------

describe("TA016 I — correction inherits frozen definition", () => {
  it("buildCorrectionInstruction retains FROZEN sentinel and rejects MUTATED substitution", () => {
    const { revision, registry, resolveRoot, repoRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const resolved = resolveTrustedTaskDefinition(plan, "t001", {
      resolveRepositoryRoot: resolveRoot,
    });
    const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });

    writePlan(
      repoRoot,
      SAMPLE_PLAN.replace("FROZEN_SENTINEL_TA016", "MUTATED_SENTINEL_TA016"),
    );
    const proved = resolveExactTaskDefinitionFromAuthority(authority, {
      resolveRepositoryRoot: resolveRoot,
    });

    const correction: RunCorrectionInput = {
      workspaceRef: {
        __brand: "WorkspaceRef" as const,
        id: "ws1." + "a".repeat(64),
      },
      executionScopeKey: brandExecutionScopeKey("A".repeat(52)),
      taskKey: "t001",
      requestCorrelationId: FIXED_CORRELATION,
      logicalImplementationAttempt: 1,
      renderAttempt: 0,
      agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      trigger: {
        kind: "validation_failed",
        validationResult: binding("art-val", "dd"),
        priorDraft: binding("art-draft", "ee"),
      },
      taskDefinitionAuthority: authority,
    };

    const instruction = buildCorrectionInstruction({
      correction,
      evidenceTexts: { primary: "validation evidence", secondary: "draft" },
      frozenDefinition: { canonicalUtf8: proved.canonicalUtf8 },
    });
    assert.match(instruction, /FROZEN_SENTINEL_TA016/);
    assert.doesNotMatch(instruction, /MUTATED_SENTINEL_TA016/);
    assert.match(instruction, /TRUSTED FROZEN TASK DEFINITION/);
    assert.match(instruction, /CORRECTION MODE/);
  });
});

describe("TA016 P — child identity expected ExecutionScopeKey", () => {
  it("deriveExecutionScopeKey from namespace + child workflowId + correlation is deterministic", () => {
    const workflowId = `lewo:v1:${REPO_KEY}:t001`;
    const a = deriveExecutionScopeKey({
      namespace: NAMESPACE,
      workflowId,
      requestCorrelationId: FIXED_CORRELATION,
    });
    const b = deriveExecutionScopeKey({
      namespace: NAMESPACE,
      workflowId,
      requestCorrelationId: FIXED_CORRELATION,
    });
    assert.equal(a, b);
    const mismatched = deriveExecutionScopeKey({
      namespace: NAMESPACE,
      workflowId,
      requestCorrelationId: "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
    });
    assert.notEqual(a, mismatched);
  });
});

// ---------------------------------------------------------------------------
// BLOCKER B — plan Activity failures are non-retryable ApplicationFailures
// ---------------------------------------------------------------------------

describe("TA016 plan Activity non-retryable boundary", () => {
  function isNonRetryableInvariant(error: unknown): boolean {
    if (error instanceof ApplicationFailure) {
      return (
        error.nonRetryable === true &&
        error.type === "orchestration_invariant_failed"
      );
    }
    if (error instanceof Error && "cause" in error) {
      return isNonRetryableInvariant(
        (error as { cause?: unknown }).cause,
      );
    }
    return false;
  }

  it("planDigest integrity failure → ApplicationFailure nonRetryable orchestration_invariant_failed", async () => {
    const { revision, registry } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const corrupted = {
      ...plan,
      tasks: plan.tasks.map((t) =>
        t.taskKey === "t001"
          ? {
              ...t,
              definitionDigest: brandTaskDefinitionDigest(
                `sha256:${"9".repeat(64)}`,
              ),
            }
          : t,
      ),
    };
    const activities = createPlanActivities(registry);
    const env = new MockActivityEnvironment({
      namespace: NAMESPACE,
      workflowExecution: {
        workflowId: buildDevelopmentRunWorkflowId(REPO_KEY, plan.planDigest),
        runId: "run-observational-only",
      },
    });

    await assert.rejects(
      () =>
        env.run(activities.proveTrustedTaskDefinition, {
          plan: corrupted,
          taskKey: "t001",
        }),
      isNonRetryableInvariant,
    );
  });

  it("unknown taskKey → non-retryable orchestration_invariant_failed", async () => {
    const { revision, registry } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const activities = createPlanActivities(registry);
    const expectedWorkflowId = buildDevelopmentRunWorkflowId(
      REPO_KEY,
      plan.planDigest,
    );
    const env = new MockActivityEnvironment({
      namespace: NAMESPACE,
      workflowExecution: {
        workflowId: expectedWorkflowId,
        runId: "run-observational-only",
      },
    });

    await assert.rejects(
      () =>
        env.run(activities.proveTrustedTaskDefinition, {
          plan,
          taskKey: "t999",
        }),
      isNonRetryableInvariant,
    );
  });
});
