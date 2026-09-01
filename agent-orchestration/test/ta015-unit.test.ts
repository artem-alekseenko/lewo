/**
 * TA015 focused unit coverage — Trusted Task Plan Authority.
 */

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import {
  PLAN_BOUNDS,
  PLAN_MAX_COMPACT_MANIFEST_BYTES,
  PLAN_MAX_DEPENDS_PER_TASK,
  PLAN_MAX_INSTRUCTION_BYTES,
  PLAN_MAX_LOCATOR_BYTES,
  PLAN_MAX_LOCATOR_SEGMENT_CHARS,
  PLAN_MAX_SOURCE_FILE_BYTES,
  PLAN_MAX_PHASE_KEY_LENGTH,
  PLAN_MAX_PHASE_NUMBER,
  PLAN_MAX_TASK_COUNT,
  PLAN_MAX_TASK_KEY_LENGTH,
  inspectTrustedPhaseKey,
  TASK_DEFINITION_SCHEMA_VERSION,
  TASK_PLAN_SCHEMA_VERSION,
  assertTrustedPlanSnapshotIntegrity,
  assertValidSourcePlanLocator,
  bindTrustedPlan,
  canonicalizeTaskDefinitionV1,
  canonicalizeTrustedPlanSnapshotBody,
  computePlanDigest,
  digestTaskDefinitionV1,
  digestTrustedPlanSnapshotBody,
  isPlanAuthorityError,
  mapSpeckitTaskIdToTaskKey,
  parseSpeckitTasksMarkdown,
  readPlanBlobAtRevision,
  resolveTrustedTaskDefinition,
  selectEligibleTask,
  TRUSTED_PLAN_GIT_ENV,
  type TrustedPlanSnapshot,
  type TrustedPlanTask,
} from "../src/plan/index.js";
import { ConfigRepositoryRegistry } from "../src/workspace/repository-registry.js";
import { brandTaskDefinitionDigest } from "../src/decode/digests.js";
import { KEY_MAX_LENGTH } from "../src/pure/keys.js";
import { ensureTestPhaseHeading } from "./helpers/speckit-phase-fixture.js";

const REPO_KEY = "ta015-demo";
const PLAN_LOCATOR = "specs/demo/tasks.md";
const TEST_PHASE_HEADING = "## Phase 1: Setup";

/** TA015 parse helper: insert a phase heading without placing it before `# Tasks`. */
function parseMd(markdown: string) {
  return parseSpeckitTasksMarkdown(ensureTestPhaseHeading(markdown));
}

/** Speckit digit count for max KEY_PATTERN length: `t` + digits ≤ 64. */
const MAX_SPECKIT_DIGITS = KEY_MAX_LENGTH - 1;

function runGit(cwd: string, args: string[]): string {
  const result = spawnSync("git", args, { cwd, encoding: "utf8" });
  if (result.status !== 0) {
    throw new Error(
      `git ${args.join(" ")} failed: ${result.stderr || result.stdout}`,
    );
  }
  return (result.stdout ?? "").trim();
}

function withPhase(markdown: string): string {
  return ensureTestPhaseHeading(markdown);
}

function writePlan(repoRoot: string, content: string | Buffer): void {
  const abs = path.join(repoRoot, PLAN_LOCATOR);
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  fs.writeFileSync(abs, content);
}

function commitAll(repoRoot: string, message: string): string {
  runGit(repoRoot, ["add", "-A"]);
  runGit(repoRoot, ["commit", "-m", message]);
  return runGit(repoRoot, ["rev-parse", "HEAD"]);
}

function makePlanRepo(initialPlan: string | Buffer): {
  repoRoot: string;
  revision: string;
  registry: ConfigRepositoryRegistry;
  resolveRoot: (key: string) => string;
} {
  const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta015-"));
  runGit(repoRoot, ["init"]);
  runGit(repoRoot, ["config", "user.email", "ta015@example.test"]);
  runGit(repoRoot, ["config", "user.name", "TA015"]);
  runGit(repoRoot, ["checkout", "-b", "main"]);
  writePlan(
    repoRoot,
    typeof initialPlan === "string" ? withPhase(initialPlan) : initialPlan,
  );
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

function withRecomputedPlanDigest(
  plan: TrustedPlanSnapshot,
  tasks: readonly TrustedPlanTask[],
): TrustedPlanSnapshot {
  const planDigest = computePlanDigest({
    sourceRepositoryKey: plan.sourceRepositoryKey,
    planSourceRevision: plan.planSourceRevision,
    sourcePlanLocator: plan.sourcePlanLocator,
    tasks,
  });
  return { ...plan, planDigest, tasks };
}

/** Build a locator of exactly `byteLength` UTF-8 ASCII bytes within segment caps. */
function locatorOfExactBytes(byteLength: number): string {
  assert.ok(byteLength >= 1);
  const segs: string[] = [];
  let remaining = byteLength;
  while (remaining > 0) {
    if (segs.length > 0) {
      remaining -= 1; // slash
    }
    const take = Math.min(PLAN_MAX_LOCATOR_SEGMENT_CHARS, remaining);
    assert.ok(take >= 1, "cannot construct locator under segment constraints");
    segs.push("a".repeat(take));
    remaining -= take;
  }
  const out = segs.join("/");
  assert.equal(Buffer.byteLength(out, "utf8"), byteLength);
  return out;
}

const SAMPLE_PLAN = `# Tasks

## Phase 1: Setup

- [ ] T001 Create skeleton (refs: plan) (depends: none)
- [ ] T002 [P] Add module (refs: plan) (depends: T001)
- [ ] T003 [US1] Wire entrypoint (refs: ADR-0001) (depends: T001, T002)
`;

describe("TA015 A — valid bind", () => {
  it("binds exact Git revision to TrustedPlanSnapshot with digests and order", () => {
    const { revision, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );

    assert.equal(plan.sourceRepositoryKey, REPO_KEY);
    assert.equal(plan.planSourceRevision, revision);
    assert.equal(plan.sourcePlanLocator, PLAN_LOCATOR);
    assert.match(plan.planDigest, /^sha256:[0-9a-f]{64}$/);
    assert.equal(plan.tasks.length, 3);
    assert.deepEqual(
      plan.tasks.map((t) => t.taskKey),
      ["t001", "t002", "t003"],
    );
    assert.deepEqual(plan.tasks[0]!.dependsOn, []);
    assert.deepEqual(plan.tasks[1]!.dependsOn, ["t001"]);
    assert.deepEqual(plan.tasks[2]!.dependsOn, ["t001", "t002"]);
    assert.equal(plan.tasks[0]!.ordinal, 0);
    assert.equal(plan.tasks[1]!.ordinal, 1);
    assert.equal(plan.tasks[2]!.ordinal, 2);
    for (const task of plan.tasks) {
      assert.match(task.definitionDigest, /^sha256:[0-9a-f]{64}$/);
    }
    // Compact snapshot has no full task bodies / planId.
    assert.equal("planId" in plan, false);
    assert.equal(
      JSON.stringify(plan).includes("Create skeleton"),
      false,
    );
    assert.doesNotThrow(() => assertTrustedPlanSnapshotIntegrity(plan));
  });
});

describe("TA015 B — repeat determinism", () => {
  it("binds the same revision twice with byte-identical snapshot", () => {
    const { revision, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const req = {
      repositoryKey: REPO_KEY,
      planSourceRevision: revision,
      sourcePlanLocator: PLAN_LOCATOR,
    };
    const a = bindTrustedPlan(req, { resolveRepositoryRoot: resolveRoot });
    const b = bindTrustedPlan(req, { resolveRepositoryRoot: resolveRoot });
    assert.equal(JSON.stringify(a), JSON.stringify(b));
    assert.equal(a.planDigest, b.planDigest);
  });
});

describe("TA015 C — working-tree drift", () => {
  it("resolution still reads bound revision after working-tree mutation", () => {
    const { repoRoot, revision, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );

    // Mutate working tree (uncommitted) — must not affect resolve.
    writePlan(
      repoRoot,
      SAMPLE_PLAN.replace(
        "Create skeleton",
        "Create attacker skeleton",
      ),
    );

    const resolved = resolveTrustedTaskDefinition(plan, "t001", {
      resolveRepositoryRoot: resolveRoot,
    });
    assert.equal(resolved.definitionDigest, plan.tasks[0]!.definitionDigest);
    assert.match(resolved.canonical.instruction, /Create skeleton/);
    assert.doesNotMatch(
      resolved.canonical.instruction,
      /Create attacker skeleton/,
    );
  });
});

describe("TA015 D — definition modification in another commit", () => {
  it("changes definitionDigest and planDigest when authoritative text changes", () => {
    const { repoRoot, revision, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const planA = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );

    writePlan(
      repoRoot,
      SAMPLE_PLAN.replace("Create skeleton", "Create skeleton v2"),
    );
    const revisionB = commitAll(repoRoot, "change t001");
    const planB = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revisionB,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );

    assert.notEqual(
      planA.tasks[0]!.definitionDigest,
      planB.tasks[0]!.definitionDigest,
    );
    assert.notEqual(planA.planDigest, planB.planDigest);
    // Unchanged later tasks keep digests when only T001 text changed.
    assert.equal(
      planA.tasks[1]!.definitionDigest,
      planB.tasks[1]!.definitionDigest,
    );
  });
});

describe("TA015 E — checkbox semantics", () => {
  it("checkbox state is non-authoritative; content change is authoritative", () => {
    const unchecked = `- [ ] T100 Implement feature (refs: plan) (depends: none)\n`;
    const checked = `- [x] T100 Implement feature (refs: plan) (depends: none)\n`;
    const changed = `- [ ] T100 Implement feature differently (refs: plan) (depends: none)\n`;

    const a = parseMd(unchecked).tasks[0]!;
    const b = parseMd(checked).tasks[0]!;
    const c = parseMd(changed).tasks[0]!;

    assert.equal(
      digestTaskDefinitionV1(a.canonical),
      digestTaskDefinitionV1(b.canonical),
    );
    assert.equal(
      canonicalizeTaskDefinitionV1(a.canonical),
      canonicalizeTaskDefinitionV1(b.canonical),
    );
    assert.notEqual(
      digestTaskDefinitionV1(a.canonical),
      digestTaskDefinitionV1(c.canonical),
    );
    assert.equal(a.canonical.schemaVersion, TASK_DEFINITION_SCHEMA_VERSION);
  });
});

describe("TA015 F — duplicate / malformed / ambiguous", () => {
  it("fails closed on duplicate taskKey", () => {
    assert.throws(
      () =>
        parseMd(`
- [ ] T001 One (depends: none)
- [ ] T001 Two (depends: none)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "duplicate_task_key",
    );
  });

  it("fails closed on malformed Speckit task id mapping", () => {
    assert.throws(
      () => mapSpeckitTaskIdToTaskKey("POLICY-ABC"),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "malformed_task_key",
    );
    assert.throws(
      () => mapSpeckitTaskIdToTaskKey("t001"),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "malformed_task_key",
    );
  });

  it("fails closed on valid + malformed T12 (cannot silently skip)", () => {
    assert.throws(
      () =>
        parseMd(`
- [ ] T001 Valid task (depends: none)
- [ ] T12 Broken task id (depends: none)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "malformed_task_key",
    );
  });

  it("fails closed on valid + malformed TABC (cannot silently skip)", () => {
    assert.throws(
      () =>
        parseMd(`
- [ ] T001 Valid task (depends: none)
- [ ] TABC Broken task id (depends: none)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "malformed_task_key",
    );
  });

  it("fails closed on valid + lowercase t001-looking task", () => {
    assert.throws(
      () =>
        parseMd(`
- [ ] T001 Valid task (depends: none)
- [ ] t001 lowercase id (depends: none)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "malformed_task_key",
    );
  });

  it("fails closed on valid + malformed T01A", () => {
    assert.throws(
      () =>
        parseMd(`
- [ ] T001 Valid task (depends: none)
- [ ] T01A mixed id (depends: none)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "malformed_task_key",
    );
  });

  it("fails closed on valid + punctuation malformed T-001 / T_001", () => {
    assert.throws(
      () =>
        parseMd(`
- [ ] T001 Valid task (depends: none)
- [ ] T-001 punctuated id (depends: none)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "malformed_task_key",
    );
    assert.throws(
      () =>
        parseMd(`
- [ ] T001 Valid task (depends: none)
- [ ] T_001 underscored id (depends: none)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "malformed_task_key",
    );
  });

  it("fails closed on digit-led malformed suffixes (T001a / T12foo / T001@)", () => {
    for (const bad of [
      "- [ ] T001a Broken task (depends: none)",
      "- [ ] T12foo Broken task (depends: none)",
      "- [ ] T001@ Broken task (depends: none)",
    ]) {
      assert.throws(
        () =>
          parseMd(
            `- [ ] T100 Valid peer (depends: none)\n${bad}\n`,
          ),
        (err: unknown) =>
          isPlanAuthorityError(err) && err.code === "malformed_task_key",
        `expected fail closed (not silent skip) for ${bad}`,
      );
    }
  });

  it("valid T100 + malformed T001a fails whole parse (does not return only T100)", () => {
    assert.throws(
      () =>
        parseMd(`
- [ ] T100 Keep (depends: none)
- [ ] T001a Broken task (depends: none)
`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "malformed_task_key",
    );
  });

  it("ignores ordinary non-Speckit checklist rows including T-words", () => {
    const parsed = parseMd(`
- [ ] Buy milk
- [ ] Test deployment
- [ ] Testing locally
- [ ] Tomorrow deploy
- [ ] Write documentation
- [ ] T001 Real task (depends: none)
- [x] Write docs for release
`);
    assert.equal(parsed.tasks.length, 1);
    assert.equal(parsed.tasks[0]!.taskKey, "t001");
  });

  it("fails closed on ambiguous Speckit syntax (missing depends)", () => {
    assert.throws(
      () =>
        parseMd(
          `- [ ] T001 Missing depends marker entirely\n`,
        ),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "ambiguous_task_syntax",
    );
  });

  it("fails closed on task line prefix with broken markers", () => {
    assert.throws(
      () =>
        parseMd(
          `- [ ] T001 [US1] [P] wrong marker order (depends: none)\n`,
        ),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "ambiguous_task_syntax",
    );
  });
});

describe("TA015 G — locator + Git source security", () => {
  it("rejects absolute, traversal, empty, and invalid locators", () => {
    const bad = [
      "",
      "/etc/passwd",
      "C:/Windows",
      "../secrets",
      "specs/../tasks.md",
      "specs//tasks.md",
      "./tasks.md",
      "tasks.md/",
      "tasks:md",
      "tasks\\md",
      "a".repeat(PLAN_MAX_LOCATOR_BYTES + 1),
    ];
    for (const locator of bad) {
      assert.throws(
        () => assertValidSourcePlanLocator(locator),
        (err: unknown) => isPlanAuthorityError(err),
        `expected reject: ${JSON.stringify(locator).slice(0, 40)}`,
      );
    }
  });

  it("rejects missing blob and wrong object type at bind", () => {
    const { repoRoot, revision, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    assert.throws(
      () =>
        bindTrustedPlan(
          {
            repositoryKey: REPO_KEY,
            planSourceRevision: revision,
            sourcePlanLocator: "specs/demo/missing.md",
          },
          { resolveRepositoryRoot: resolveRoot },
        ),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_blob_missing",
    );

    fs.mkdirSync(path.join(repoRoot, "specs/demo/subdir"), { recursive: true });
    fs.writeFileSync(
      path.join(repoRoot, "specs/demo/subdir/nested.md"),
      "- [ ] T001 x (depends: none)\n",
      "utf8",
    );
    const rev2 = commitAll(repoRoot, "add dir");
    assert.throws(
      () =>
        bindTrustedPlan(
          {
            repositoryKey: REPO_KEY,
            planSourceRevision: rev2,
            sourcePlanLocator: "specs/demo/subdir",
          },
          { resolveRepositoryRoot: resolveRoot },
        ),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_object_not_blob",
    );
  });
});

describe("TA015 H — snapshot / digest corruption", () => {
  it("fails closed with definition_digest_mismatch when digest disagrees with Git", () => {
    const { revision, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );

    const corruptedTasks: TrustedPlanTask[] = plan.tasks.map((t, i) =>
      i === 0
        ? {
            ...t,
            definitionDigest: brandTaskDefinitionDigest(
              "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            ),
          }
        : t,
    );
    // Recompute planDigest so integrity gate passes and definition proof runs.
    const corrupted = withRecomputedPlanDigest(plan, corruptedTasks);

    assert.throws(
      () =>
        resolveTrustedTaskDefinition(corrupted, "t001", {
          resolveRepositoryRoot: resolveRoot,
        }),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "definition_digest_mismatch",
    );
  });

  it("fails closed with plan_digest_mismatch when compact body drifts from planDigest", () => {
    const { revision, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );

    const corruptedTasks: TrustedPlanTask[] = plan.tasks.map((t, i) =>
      i === 1 ? { ...t, dependsOn: [] } : t,
    );
    const corrupted: TrustedPlanSnapshot = {
      ...plan,
      tasks: corruptedTasks,
      // keep original planDigest
    };

    assert.throws(
      () => assertTrustedPlanSnapshotIntegrity(corrupted),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_digest_mismatch",
    );
    assert.throws(
      () =>
        resolveTrustedTaskDefinition(corrupted, "t002", {
          resolveRepositoryRoot: resolveRoot,
        }),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_digest_mismatch",
    );
    assert.throws(
      () => selectEligibleTask({ plan: corrupted, completed: [] }),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_digest_mismatch",
    );
  });

  it("rejects corrupted dependsOn (stale planDigest) before eligibility uses it", () => {
    const { revision, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );

    const corruptedTasks: TrustedPlanTask[] = plan.tasks.map((t, i) =>
      i === 2
        ? { ...t, dependsOn: [] /* was t001,t002; definitionDigest unchanged */ }
        : t,
    );
    const corrupted: TrustedPlanSnapshot = { ...plan, tasks: corruptedTasks };

    assert.throws(
      () => selectEligibleTask({ plan: corrupted, completed: [] }),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_digest_mismatch",
    );

    // Self-consistent forgery still fails exact Git row proof on resolve.
    const forged = withRecomputedPlanDigest(plan, corruptedTasks);
    assert.throws(
      () =>
        resolveTrustedTaskDefinition(forged, "t003", {
          resolveRepositoryRoot: resolveRoot,
        }),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "definition_digest_mismatch",
    );
  });

  it("rejects corrupted ordinal (stale planDigest) so ordering cannot be altered", () => {
    const { revision, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );

    const corruptedTasks: TrustedPlanTask[] = plan.tasks.map((t) =>
      t.taskKey === "t001"
        ? { ...t, ordinal: 99 }
        : t.taskKey === "t002"
          ? { ...t, ordinal: 0 }
          : t,
    );
    const corrupted: TrustedPlanSnapshot = { ...plan, tasks: corruptedTasks };

    assert.throws(
      () => selectEligibleTask({ plan: corrupted, completed: [] }),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_digest_mismatch",
    );

    const forged = withRecomputedPlanDigest(plan, corruptedTasks);
    assert.throws(
      () =>
        resolveTrustedTaskDefinition(forged, "t001", {
          resolveRepositoryRoot: resolveRoot,
        }),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "definition_digest_mismatch",
    );
  });
});

describe("TA015 I — eligibility", () => {
  it("selects by depends + ordinal; skips completed; rejects malformed completions", () => {
    const { revision, resolveRoot } = makePlanRepo(SAMPLE_PLAN);
    const plan = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );

    const first = selectEligibleTask({ plan, completed: [] });
    assert.equal(first.kind, "eligible");
    if (first.kind !== "eligible") return;
    assert.equal(first.task.taskKey, "t001");

    const afterFirst = selectEligibleTask({
      plan,
      completed: [
        {
          taskKey: "t001",
          definitionDigest: plan.tasks[0]!.definitionDigest,
        },
      ],
    });
    assert.equal(afterFirst.kind, "eligible");
    if (afterFirst.kind !== "eligible") return;
    assert.equal(afterFirst.task.taskKey, "t002");

    const afterTwo = selectEligibleTask({
      plan,
      completed: [
        {
          taskKey: "t001",
          definitionDigest: plan.tasks[0]!.definitionDigest,
        },
        {
          taskKey: "t002",
          definitionDigest: plan.tasks[1]!.definitionDigest,
        },
      ],
    });
    assert.equal(afterTwo.kind, "eligible");
    if (afterTwo.kind !== "eligible") return;
    assert.equal(afterTwo.task.taskKey, "t003");

    const done = selectEligibleTask({
      plan,
      completed: plan.tasks.map((t) => ({
        taskKey: t.taskKey,
        definitionDigest: t.definitionDigest,
      })),
    });
    assert.equal(done.kind, "none_eligible");

    assert.throws(
      () =>
        selectEligibleTask({
          plan,
          completed: [
            {
              taskKey: "t999",
              definitionDigest: plan.tasks[0]!.definitionDigest,
            },
          ],
        }),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "eligibility_input_invalid",
    );

    assert.throws(
      () =>
        selectEligibleTask({
          plan,
          completed: [
            {
              taskKey: "t001",
              definitionDigest: brandTaskDefinitionDigest(
                "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
              ),
            },
          ],
        }),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "eligibility_input_invalid",
    );
  });

  it("uses ordinal among otherwise equally free tasks", () => {
    const freePlan = `# Tasks
- [ ] T010 First free (depends: none)
- [ ] T011 Second free (depends: none)
`;
    const parsed = parseMd(freePlan);
    const tasks: TrustedPlanTask[] = parsed.tasks.map((t) => ({
      taskKey: t.taskKey,
      definitionDigest: digestTaskDefinitionV1(t.canonical),
      dependsOn: [...t.dependsOn],
      ordinal: t.ordinal,
    }));
    const { planDigest } = digestTrustedPlanSnapshotBody({
      sourceRepositoryKey: REPO_KEY,
      planSourceRevision: "a".repeat(40),
      sourcePlanLocator: PLAN_LOCATOR,
      tasks,
    });
    const plan: TrustedPlanSnapshot = {
      planDigest,
      sourceRepositoryKey: REPO_KEY,
      planSourceRevision: "a".repeat(40),
      sourcePlanLocator: PLAN_LOCATOR,
      tasks,
    };
    assert.ok(
      canonicalizeTrustedPlanSnapshotBody(plan).includes(
        TASK_PLAN_SCHEMA_VERSION,
      ),
    );

    const sel = selectEligibleTask({ plan, completed: [] });
    assert.equal(sel.kind, "eligible");
    if (sel.kind !== "eligible") return;
    assert.equal(sel.task.taskKey, "t010");
  });
});

describe("TA015 J — all configured bounds", () => {
  it("documents configured bounds", () => {
    assert.equal(PLAN_BOUNDS.maxTaskCount, PLAN_MAX_TASK_COUNT);
    assert.equal(PLAN_MAX_TASK_COUNT, 512);
    assert.equal(PLAN_MAX_DEPENDS_PER_TASK, 64);
    assert.equal(PLAN_MAX_COMPACT_MANIFEST_BYTES, 256 * 1024);
    assert.equal(PLAN_MAX_SOURCE_FILE_BYTES, 2 * 1024 * 1024);
    assert.equal(PLAN_MAX_LOCATOR_BYTES, 512);
    assert.equal(PLAN_MAX_INSTRUCTION_BYTES, 8 * 1024);
    assert.equal(PLAN_MAX_TASK_KEY_LENGTH, KEY_MAX_LENGTH);
    assert.equal(PLAN_MAX_LOCATOR_SEGMENT_CHARS, 128);
    assert.equal(PLAN_BOUNDS.maxPhaseNumber, 9999);
    assert.equal(PLAN_BOUNDS.maxPhaseKeyLength, KEY_MAX_LENGTH);
    assert.equal(PLAN_MAX_PHASE_NUMBER, 9999);
    assert.equal(PLAN_MAX_PHASE_KEY_LENGTH, KEY_MAX_LENGTH);
  });

  it("boundary-pass and boundary-fail for phase number (9999/10000)", () => {
    const atLimit = parseMd(
      `## Phase 9999: Max\n- [ ] T001 at bound (depends: none)\n`,
    );
    assert.equal(atLimit.tasks[0]!.phaseKey, "phase-9999");

    assert.throws(
      () =>
        parseMd(`## Phase 10000: Over\n- [ ] T001 over (depends: none)\n`),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "malformed_phase_identity",
    );
  });

  it("boundary-pass and boundary-fail for phaseKey length", () => {
    assert.equal(inspectTrustedPhaseKey("phase-9999"), "phase-9999");
    assert.equal(
      inspectTrustedPhaseKey("p".repeat(PLAN_MAX_PHASE_KEY_LENGTH)),
      null,
    );
    assert.equal(
      inspectTrustedPhaseKey("p".repeat(PLAN_MAX_PHASE_KEY_LENGTH + 1)),
      null,
    );
  });

  it("boundary-pass and boundary-fail for max depends per task (64/65)", () => {
    const ids = Array.from({ length: PLAN_MAX_DEPENDS_PER_TASK }, (_, i) => {
      const n = String(i + 1).padStart(3, "0");
      return `T${n}`;
    });
    const lines = [
      ...ids.map((id) => `- [ ] ${id} dep (depends: none)`),
      `- [ ] T900 over (depends: ${ids.join(", ")})`,
    ];
    const ok = parseMd(lines.join("\n") + "\n");
    assert.equal(ok.tasks.length, PLAN_MAX_DEPENDS_PER_TASK + 1);

    const tooManyIds = [
      ...ids,
      `T${String(PLAN_MAX_DEPENDS_PER_TASK + 1).padStart(3, "0")}`,
    ];
    const tooMany = [
      ...tooManyIds.map((id) => `- [ ] ${id} dep (depends: none)`),
      `- [ ] T900 over (depends: ${tooManyIds.join(", ")})`,
    ].join("\n");
    assert.throws(
      () => parseMd(tooMany + "\n"),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_bounds_exceeded",
    );
  });

  it("boundary-pass and boundary-fail for max task count (512/513)", () => {
    const atLimit = Array.from({ length: PLAN_MAX_TASK_COUNT }, (_, i) => {
      const n = String(i + 1).padStart(3, "0");
      return `- [ ] T${n} task (depends: none)`;
    }).join("\n");
    const ok = parseMd(atLimit + "\n");
    assert.equal(ok.tasks.length, PLAN_MAX_TASK_COUNT);

    const over = `${atLimit}\n- [ ] T999 overflow (depends: none)\n`;
    assert.throws(
      () => parseMd(over),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_bounds_exceeded",
    );
  });

  it("boundary-pass and boundary-fail for locator bytes (512/513) and segment (128/129)", () => {
    const atLimit = locatorOfExactBytes(PLAN_MAX_LOCATOR_BYTES);
    assert.doesNotThrow(() => assertValidSourcePlanLocator(atLimit));

    assert.throws(
      () => assertValidSourcePlanLocator(locatorOfExactBytes(PLAN_MAX_LOCATOR_BYTES + 1)),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_bounds_exceeded",
    );

    assert.doesNotThrow(() =>
      assertValidSourcePlanLocator("a".repeat(PLAN_MAX_LOCATOR_SEGMENT_CHARS)),
    );
    assert.throws(
      () =>
        assertValidSourcePlanLocator(
          "a".repeat(PLAN_MAX_LOCATOR_SEGMENT_CHARS + 1),
        ),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "invalid_plan_locator",
    );
  });

  it("boundary-pass and boundary-fail for instruction bytes (8192/8193)", () => {
    // Instruction includes the trailing `(depends: none)` marker text.
    const dependsSuffix = " (depends: none)";
    const suffixBytes = Buffer.byteLength(dependsSuffix, "utf8");
    const atLimitBody = "x".repeat(PLAN_MAX_INSTRUCTION_BYTES - suffixBytes);
    const atLimit = `- [ ] T001 ${atLimitBody}${dependsSuffix}\n`;
    const parsed = parseMd(atLimit);
    assert.equal(
      Buffer.byteLength(parsed.tasks[0]!.instruction, "utf8"),
      PLAN_MAX_INSTRUCTION_BYTES,
    );

    const overBody = "x".repeat(PLAN_MAX_INSTRUCTION_BYTES - suffixBytes + 1);
    assert.throws(
      () =>
        parseMd(
          `- [ ] T001 ${overBody}${dependsSuffix}\n`,
        ),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_bounds_exceeded",
    );
  });

  it("boundary-pass and boundary-fail for mapped Speckit taskKey length", () => {
    assert.equal(MAX_SPECKIT_DIGITS, 63);
    const maxId = `T${"1".repeat(MAX_SPECKIT_DIGITS)}`;
    const maxKey = mapSpeckitTaskIdToTaskKey(maxId);
    assert.equal(maxKey.length, KEY_MAX_LENGTH);
    assert.equal(maxKey, `t${"1".repeat(MAX_SPECKIT_DIGITS)}`);

    const ok = parseMd(
      `- [ ] ${maxId} max key (depends: none)\n`,
    );
    assert.equal(ok.tasks[0]!.taskKey, maxKey);

    const overId = `T${"1".repeat(MAX_SPECKIT_DIGITS + 1)}`;
    assert.throws(
      () =>
        parseMd(
          `- [ ] ${overId} over key (depends: none)\n`,
        ),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "malformed_task_key",
    );
  });

  it("boundary-pass and boundary-fail for Git source file bytes", () => {
    // Isolate the Git read seam: pad a valid one-task plan to exact size.
    const header = `${TEST_PHASE_HEADING}\n- [ ] T001 pad (depends: none)\n#`;
    const headerBytes = Buffer.byteLength(header, "utf8");
    const padAt = "p".repeat(PLAN_MAX_SOURCE_FILE_BYTES - headerBytes);
    const atLimitContent = `${header}${padAt}`;
    assert.equal(
      Buffer.byteLength(atLimitContent, "utf8"),
      PLAN_MAX_SOURCE_FILE_BYTES,
    );

    const { repoRoot, revision, resolveRoot } = makePlanRepo(atLimitContent);
    const allowed = readPlanBlobAtRevision({
      repositoryRoot: resolveRoot(REPO_KEY),
      planSourceRevision: revision as `${string}`,
      sourcePlanLocator: PLAN_LOCATOR,
    });
    assert.equal(
      Buffer.byteLength(allowed, "utf8"),
      PLAN_MAX_SOURCE_FILE_BYTES,
    );

    const overContent = `${atLimitContent}x`;
    assert.equal(
      Buffer.byteLength(overContent, "utf8"),
      PLAN_MAX_SOURCE_FILE_BYTES + 1,
    );
    writePlan(repoRoot, overContent);
    const overRev = commitAll(repoRoot, "oversize plan");
    assert.throws(
      () =>
        readPlanBlobAtRevision({
          repositoryRoot: resolveRoot(REPO_KEY),
          planSourceRevision: overRev as `${string}`,
          sourcePlanLocator: PLAN_LOCATOR,
        }),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_file_too_large",
    );
  });

  it("boundary-pass and boundary-fail for compact manifest bytes near 256 KiB", () => {
    const digest = brandTaskDefinitionDigest(
      "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    );

    // Grow a deterministic task list until just under the limit, then add one
    // more row to cross it. Avoid brittle exact-256KiB JSON digit coupling.
    const tasks: TrustedPlanTask[] = [];
    let lastPassBytes = 0;
    let lastPassCount = 0;

    for (let i = 0; i < PLAN_MAX_TASK_COUNT; i += 1) {
      tasks.push({
        taskKey: `t${String(i).padStart(3, "0")}`,
        definitionDigest: digest,
        dependsOn: [],
        ordinal: i,
      });
      const canonical = canonicalizeTrustedPlanSnapshotBody({
        sourceRepositoryKey: REPO_KEY,
        planSourceRevision: "a".repeat(40),
        sourcePlanLocator: PLAN_LOCATOR,
        tasks,
      });
      const bytes = Buffer.byteLength(canonical, "utf8");
      if (bytes <= PLAN_MAX_COMPACT_MANIFEST_BYTES) {
        lastPassBytes = bytes;
        lastPassCount = tasks.length;
        assert.doesNotThrow(() =>
          digestTrustedPlanSnapshotBody({
            sourceRepositoryKey: REPO_KEY,
            planSourceRevision: "a".repeat(40),
            sourcePlanLocator: PLAN_LOCATOR,
            tasks: [...tasks],
          }),
        );
      } else {
        assert.ok(
          lastPassCount > 0,
          "expected at least one compact fixture under the limit",
        );
        assert.ok(
          lastPassBytes <= PLAN_MAX_COMPACT_MANIFEST_BYTES,
          `pass fixture bytes ${lastPassBytes}`,
        );
        assert.ok(
          bytes > PLAN_MAX_COMPACT_MANIFEST_BYTES,
          `fail fixture bytes ${bytes}`,
        );
        assert.throws(
          () =>
            digestTrustedPlanSnapshotBody({
              sourceRepositoryKey: REPO_KEY,
              planSourceRevision: "a".repeat(40),
              sourcePlanLocator: PLAN_LOCATOR,
              tasks,
            }),
          (err: unknown) =>
            isPlanAuthorityError(err) && err.code === "plan_bounds_exceeded",
        );
        return;
      }
    }

    // If 512 empty-depends tasks stay under 256 KiB, force overflow with fat depends.
    const fatDepends = Array.from({ length: PLAN_MAX_DEPENDS_PER_TASK }, (_, i) =>
      `k${String(i).padStart(62, "0")}`,
    );
    const fatTasks: TrustedPlanTask[] = Array.from(
      { length: PLAN_MAX_TASK_COUNT },
      (_, i) => ({
        taskKey: `t${String(i).padStart(62, "0")}`,
        definitionDigest: digest,
        dependsOn: fatDepends,
        ordinal: i,
      }),
    );
    const fatBytes = Buffer.byteLength(
      canonicalizeTrustedPlanSnapshotBody({
        sourceRepositoryKey: REPO_KEY,
        planSourceRevision: "a".repeat(40),
        sourcePlanLocator: PLAN_LOCATOR,
        tasks: fatTasks,
      }),
      "utf8",
    );
    assert.ok(fatBytes > PLAN_MAX_COMPACT_MANIFEST_BYTES);
    assert.throws(
      () =>
        digestTrustedPlanSnapshotBody({
          sourceRepositoryKey: REPO_KEY,
          planSourceRevision: "a".repeat(40),
          sourcePlanLocator: PLAN_LOCATOR,
          tasks: fatTasks,
        }),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_bounds_exceeded",
    );
  });
});

describe("TA015 Git immutability regression (commit A vs working tree)", () => {
  it("keeps definition from commit A after working-tree attacker edit", () => {
    const planAContent = `- [ ] T123 implement A (refs: plan) (depends: none)\n`;
    const { repoRoot, revision, resolveRoot } = makePlanRepo(planAContent);
    const plan = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );
    const d1 = plan.tasks[0]!.definitionDigest;

    writePlan(
      repoRoot,
      `- [ ] T123 implement attacker/new behavior (refs: plan) (depends: none)\n`,
    );
    // Also advance branch tip — still must not change bound authority.
    commitAll(repoRoot, "attacker commit");

    const resolved = resolveTrustedTaskDefinition(plan, "t123", {
      resolveRepositoryRoot: resolveRoot,
    });
    assert.equal(resolved.definitionDigest, d1);
    assert.match(resolved.canonical.instruction, /implement A/);
    assert.doesNotMatch(
      resolved.canonical.instruction,
      /implement attacker/,
    );
  });
});

describe("TA015 invalid UTF-8 Git plan blob", () => {
  it("fails closed on malformed UTF-8 without normalizing", () => {
    // Deliberate invalid sequence: lone continuation byte 0x80.
    const invalid = Buffer.from([
      ...Buffer.from("- [ ] T001 x (depends: none)\n#", "utf8"),
      0x80,
    ]);
    const { revision, resolveRoot } = makePlanRepo(invalid);
    assert.throws(
      () =>
        bindTrustedPlan(
          {
            repositoryKey: REPO_KEY,
            planSourceRevision: revision,
            sourcePlanLocator: PLAN_LOCATOR,
          },
          { resolveRepositoryRoot: resolveRoot },
        ),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_invalid_utf8",
    );
  });
});

describe("TA015 K1 — replacement-ref immunity", () => {
  it("bind/read of commit A ignores git replace A→B", () => {
    const planA = `- [ ] T123 implement A (refs: plan) (depends: none)\n`;
    const planB = `- [ ] T123 implement B (refs: plan) (depends: none)\n`;
    const { repoRoot, revision: revisionA, resolveRoot } = makePlanRepo(planA);

    const boundA = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revisionA,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );
    const digestA = boundA.tasks[0]!.definitionDigest;

    writePlan(repoRoot, planB);
    const revisionB = commitAll(repoRoot, "plan B");
    assert.notEqual(revisionA, revisionB);

    // Without GIT_NO_REPLACE_OBJECTS, cat-file A:path would return B content.
    runGit(repoRoot, ["replace", revisionA, revisionB]);
    const replacedListing = runGit(repoRoot, ["replace", "-l"]);
    assert.match(replacedListing, new RegExp(revisionA));

    // Control: default git (no env hardening) sees replacement content.
    const defaultCat = spawnSync(
      "git",
      ["cat-file", "-p", `${revisionA}:${PLAN_LOCATOR}`],
      { cwd: repoRoot, encoding: "utf8", env: { ...process.env, LANG: "C" } },
    );
    assert.equal(defaultCat.status, 0);
    assert.match(String(defaultCat.stdout), /implement B/);

    const boundUnderReplace = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revisionA,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );
    assert.equal(boundUnderReplace.planDigest, boundA.planDigest);
    assert.equal(boundUnderReplace.tasks[0]!.definitionDigest, digestA);

    const resolved = resolveTrustedTaskDefinition(boundUnderReplace, "t123", {
      resolveRepositoryRoot: resolveRoot,
    });
    assert.equal(resolved.definitionDigest, digestA);
    assert.match(resolved.canonical.instruction, /implement A/);
    assert.doesNotMatch(resolved.canonical.instruction, /implement B/);
  });
});

describe("TA015 K2 — post-bind replacement-ref mutation immunity", () => {
  it("already-bound A snapshot is unchanged by later replace add/remove", () => {
    const planA = `- [ ] T123 implement A (refs: plan) (depends: none)\n`;
    const planB = `- [ ] T123 implement B (refs: plan) (depends: none)\n`;
    const { repoRoot, revision: revisionA, resolveRoot } = makePlanRepo(planA);
    const boundA = bindTrustedPlan(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision: revisionA,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: resolveRoot },
    );
    const digestA = boundA.tasks[0]!.definitionDigest;

    writePlan(repoRoot, planB);
    const revisionB = commitAll(repoRoot, "plan B");

    runGit(repoRoot, ["replace", revisionA, revisionB]);
    let resolved = resolveTrustedTaskDefinition(boundA, "t123", {
      resolveRepositoryRoot: resolveRoot,
    });
    assert.equal(resolved.definitionDigest, digestA);
    assert.match(resolved.canonical.instruction, /implement A/);

    runGit(repoRoot, ["replace", "-d", revisionA]);
    resolved = resolveTrustedTaskDefinition(boundA, "t123", {
      resolveRepositoryRoot: resolveRoot,
    });
    assert.equal(resolved.definitionDigest, digestA);
    assert.match(resolved.canonical.instruction, /implement A/);

    // Re-install with swapped intent (B→A) must still not affect bound A.
    runGit(repoRoot, ["replace", revisionB, revisionA]);
    resolved = resolveTrustedTaskDefinition(boundA, "t123", {
      resolveRepositoryRoot: resolveRoot,
    });
    assert.equal(resolved.definitionDigest, digestA);
    assert.match(resolved.canonical.instruction, /implement A/);
  });
});

describe("TA015 K3 — no lazy promisor fetch", () => {
  it("trusted env disables lazy fetch and replace objects", () => {
    assert.equal(TRUSTED_PLAN_GIT_ENV.GIT_NO_LAZY_FETCH, "1");
    assert.equal(TRUSTED_PLAN_GIT_ENV.GIT_NO_REPLACE_OBJECTS, "1");
    assert.equal(TRUSTED_PLAN_GIT_ENV.GIT_OPTIONAL_LOCKS, "0");
    assert.equal(TRUSTED_PLAN_GIT_ENV.GIT_TERMINAL_PROMPT, "0");
    assert.equal(TRUSTED_PLAN_GIT_ENV.GIT_CONFIG_NOSYSTEM, "1");
    assert.equal(TRUSTED_PLAN_GIT_ENV.GIT_CONFIG_GLOBAL, "/dev/null");
    assert.equal(TRUSTED_PLAN_GIT_ENV.GIT_CONFIG_SYSTEM, "/dev/null");
  });

  it("missing promised blob fails closed without recovering from local promisor remote", () => {
    /**
     * Local-only promisor fixture (no network):
     * - bare origin keeps the plan blob
     * - worktree deletes its loose blob and marks origin as promisor
     * - default git lazy-fetches; trusted seam must fail closed
     */
    function makeMissingPromisedBlobFixture(): {
      repoRoot: string;
      revision: string;
      resolveRoot: (key: string) => string;
      blobOid: string;
    } {
      const fixture = makePlanRepo(
        `- [ ] T123 implement promised (refs: plan) (depends: none)\n`,
      );
      runGit(fixture.repoRoot, ["config", "gc.auto", "0"]);
      const blobOid = runGit(fixture.repoRoot, [
        "rev-parse",
        `${fixture.revision}:${PLAN_LOCATOR}`,
      ]);
      const bareRoot = fs.mkdtempSync(
        path.join(os.tmpdir(), "lewo-ta015-bare-"),
      );
      runGit(fixture.repoRoot, ["clone", "--bare", fixture.repoRoot, bareRoot]);
      const blobPath = path.join(
        fixture.repoRoot,
        ".git",
        "objects",
        blobOid.slice(0, 2),
        blobOid.slice(2),
      );
      assert.ok(fs.existsSync(blobPath), "expected loose plan blob");
      fs.unlinkSync(blobPath);
      runGit(fixture.repoRoot, ["remote", "add", "origin", bareRoot]);
      runGit(fixture.repoRoot, ["config", "remote.origin.promisor", "true"]);
      runGit(fixture.repoRoot, [
        "config",
        "remote.origin.partialclonefilter",
        "blob:none",
      ]);
      return {
        repoRoot: fixture.repoRoot,
        revision: fixture.revision,
        resolveRoot: fixture.resolveRoot,
        blobOid,
      };
    }

    function blobPresentLocally(repoRoot: string, blobOid: string): boolean {
      const probe = spawnSync("git", ["cat-file", "-e", blobOid], {
        cwd: repoRoot,
        encoding: "utf8",
        env: {
          PATH: process.env.PATH,
          HOME: process.env.HOME,
          LANG: "C",
          LC_ALL: "C",
          GIT_TERMINAL_PROMPT: "0",
          GIT_NO_LAZY_FETCH: "1",
        },
      });
      return probe.status === 0;
    }

    const control = makeMissingPromisedBlobFixture();
    assert.equal(blobPresentLocally(control.repoRoot, control.blobOid), false);
    const lazyOk = spawnSync(
      "git",
      ["cat-file", "-p", `${control.revision}:${PLAN_LOCATOR}`],
      {
        cwd: control.repoRoot,
        encoding: "utf8",
        env: {
          PATH: process.env.PATH,
          HOME: process.env.HOME,
          LANG: "C",
          LC_ALL: "C",
          GIT_TERMINAL_PROMPT: "0",
        },
      },
    );
    assert.equal(lazyOk.status, 0, "control lazy fetch from local promisor");
    assert.match(String(lazyOk.stdout), /implement promised/);
    assert.equal(
      blobPresentLocally(control.repoRoot, control.blobOid),
      true,
      "control fetch materializes blob locally",
    );

    // Fresh missing-blob fixture for the trusted seam (do not reuse control).
    const underTest = makeMissingPromisedBlobFixture();
    assert.equal(
      blobPresentLocally(underTest.repoRoot, underTest.blobOid),
      false,
    );
    assert.throws(
      () =>
        bindTrustedPlan(
          {
            repositoryKey: REPO_KEY,
            planSourceRevision: underTest.revision,
            sourcePlanLocator: PLAN_LOCATOR,
          },
          { resolveRepositoryRoot: underTest.resolveRoot },
        ),
      (err: unknown) =>
        isPlanAuthorityError(err) && err.code === "plan_blob_missing",
    );
    assert.equal(
      blobPresentLocally(underTest.repoRoot, underTest.blobOid),
      false,
      "trusted bind must not materialize promised blob locally",
    );
  });
});

describe("TA015 K4 — ordinary T-word checklist vs malformed Speckit IDs", () => {
  it("ignores Test/Write checklists while malformed Speckit IDs fail closed", () => {
    const ignored = parseMd(`
- [ ] Test deployment
- [ ] Testing locally
- [ ] Tomorrow deploy
- [ ] Write documentation
- [ ] Buy milk
- [ ] T100 Keep (depends: none)
`);
    assert.equal(ignored.tasks.length, 1);
    assert.equal(ignored.tasks[0]!.taskKey, "t100");

    for (const bad of [
      "- [ ] T12 Broken (depends: none)",
      "- [ ] TABC Broken (depends: none)",
      "- [ ] t001 Broken (depends: none)",
      "- [ ] T01A Broken (depends: none)",
      "- [ ] T-001 Broken (depends: none)",
      "- [ ] T_001 Broken (depends: none)",
      "- [ ] T001a Broken (depends: none)",
      "- [ ] T12foo Broken (depends: none)",
      "- [ ] T001@ Broken (depends: none)",
    ]) {
      assert.throws(
        () =>
          parseMd(
            `- [ ] T100 Keep (depends: none)\n${bad}\n`,
          ),
        (err: unknown) =>
          isPlanAuthorityError(err) && err.code === "malformed_task_key",
        `expected fail closed for ${bad}`,
      );
    }
  });
});
