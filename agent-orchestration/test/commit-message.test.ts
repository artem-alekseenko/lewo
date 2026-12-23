import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { test } from "node:test";
import { readCommitMetadata } from "../src/commit/git-commit.js";
import { lintCommitMessage } from "../src/commit/lint-message.js";
import { brandTaskPlanDigest } from "../src/decode/digests.js";
import { bindTrustedPlan } from "../src/plan/bind.js";
import { buildTrustedTaskExecutionAuthority } from "../src/plan/execution-authority.js";
import { resolveTrustedTaskDefinition } from "../src/plan/resolve.js";
import { campaignCommitHeader } from "../src/pure/commit-message.js";
import {
  commitAcceptedRevisionInput,
  gitRevParse,
  makeCommitService,
  prepareReadyForCommitFixture,
  TA012_REPO_KEY,
  TA012_TARGET_REF,
} from "./helpers/ta012-fixtures.js";

test("commitlint accepts conventional commits and rejects misplaced or ambiguous task IDs", () => {
  for (const message of [
    "feat(auth): add authentication (PROJ-123)",
    "feat(auth)!: change token format (PROJ-123)",
    "fix(auth): close expired sessions (LEWO-006-T028) (#123)",
    "docs(git): document commit messages",
    "chore(agent): save unaccepted task snapshot (LEWO-006-T028)",
    "Merge branch 'main' into 006-isolated-test-stand",
  ]) {
    assert.doesNotThrow(() => lintCommitMessage(message), message);
  }
  for (const message of [
    "chore(agent): apply t028",
    "feat: add authentication (PROJ-123)",
    "plan(auth): add authentication (PROJ-123)",
    "feat(Auth_API): add authentication (PROJ-123)",
    "feat(auth): add authentication (T028)",
    "feat(auth): add authentication (lewo-006-t028)",
    "feat(auth): add authentication PROJ-123",
    "feat(auth): add (PROJ-123) authentication",
    "feat(auth): add authentication. (PROJ-123)",
    "feat(auth): add authentication (PROJ-123) (PROJ-124)",
    `feat(auth): ${"a".repeat(100)} (PROJ-123)`,
  ]) {
    assert.throws(() => lintCommitMessage(message), /commitlint rejected/, message);
  }
});

test("repeated task numbers get distinct commit IDs and long titles fit the header limit", () => {
  const task = {
    taskKey: "t028",
    planDigest: brandTaskPlanDigest(`sha256:${"ab".repeat(32)}`),
    sourcePlanLocator: "specs/006-isolated-test-stand/tasks.md",
    instruction: `Fix cache misses in web/src/service-worker/sw.ts ${"when assets are requested ".repeat(8)}`,
  };
  const header = campaignCommitHeader(task);
  assert.match(header, /^fix\(service-worker\): fix cache misses in sw\.ts.* \(LEWO-006-T028\)$/);
  assert.ok(header.length <= 100);
  assert.doesNotThrow(() => lintCommitMessage(header));
  assert.match(campaignCommitHeader({ ...task, sourcePlanLocator: "specs/007-demo/tasks.md" }), /\(LEWO-007-T028\)$/);
  assert.match(campaignCommitHeader({ ...task, sourcePlanLocator: "tasks.md" }), /\(LEWO-PLAN-ABABABABABAB-T028\)$/);
});

test("campaign header drops story labels and parenthesized references", () => {
  const header = campaignCommitHeader({
    taskKey: "t004",
    planDigest: `sha256:${"ab".repeat(32)}`,
    sourcePlanLocator: "specs/020-lexical-frequency/tasks.md",
    instruction:
      "[US1] Change backend/crates/knowledge/src/domain/normalization.rs to `lexeme-normalization/2` (FR-001). Tests cover marks. (depends: none) (validation: cargo-clippy)",
  });
  assert.equal(
    header,
    "chore(knowledge): change normalization.rs to lexeme-normalization/2 (LEWO-020-T004)",
  );
  assert.doesNotThrow(() => lintCommitMessage(header));
});

test("commit worker uses the frozen task, preserves trailers and reuses the same commit on retry", () => {
  const locator = "specs/006-isolated-test-stand/tasks.md";
  const taskKey = "t012";
  const prepared = prepareReadyForCommitFixture({
    frozenPlan: {
      locator,
      taskKey,
      contents: "# Tasks\n\n## Phase 1: Fix caches\n\n- [ ] T012 Fix asset loading in web/src/service-worker/sw.ts (depends: none)\n",
    },
  });
  const deps = { resolveRepositoryRoot: () => prepared.repoRoot };
  const plan = bindTrustedPlan({
    repositoryKey: TA012_REPO_KEY,
    planSourceRevision: prepared.baseRevision,
    sourcePlanLocator: locator,
  }, deps);
  const resolved = resolveTrustedTaskDefinition(plan, taskKey, deps);
  const taskDefinitionAuthority = buildTrustedTaskExecutionAuthority({ plan, resolved });
  fs.writeFileSync(path.join(prepared.repoRoot, locator), "Uncommitted draft with a different title\n");
  const input = {
    ...commitAcceptedRevisionInput(prepared),
    commitMessageFormat: "conventional/1" as const,
    taskDefinitionAuthority,
  };
  const result = makeCommitService(prepared.config).commitAcceptedRevision(input);
  assert.equal(result.outcome, "committed");
  const commit = readCommitMetadata(prepared.repoRoot, result.commitRevision);
  assert.match(commit.message, /^fix\(service-worker\): fix asset loading in sw\.ts \(LEWO-006-T012\)\n/);
  assert.ok(commit.message.includes(`\nLEWO-Accepted-Tree: ${prepared.acceptedRevision}\n`));
  const retry = makeCommitService(prepared.config).commitAcceptedRevision(input);
  assert.equal(retry.outcome, "committed");
  assert.equal(retry.commitRevision, result.commitRevision);
});

test("commit worker rejects a malformed new message before moving the target ref", () => {
  const prepared = prepareReadyForCommitFixture();
  const service = makeCommitService(prepared.config, {
    rewriteTrustedCommitMessage: () => "chore(agent): apply t028\n",
  });

  const result = service.commitAcceptedRevision({
    ...commitAcceptedRevisionInput(prepared),
    commitMessageFormat: "conventional/1",
  });
  assert.equal(result.outcome, "failed");
  assert.equal(result.commitFailureCode, "commit_failed_technical");
  assert.equal(gitRevParse(prepared.repoRoot, TA012_TARGET_REF), prepared.baseRevision);
});
