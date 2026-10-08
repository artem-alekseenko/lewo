import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { afterEach, it } from "node:test";
import { bindTrustedPlan } from "../src/plan/bind.js";
import { resolveTrustedTaskDefinition } from "../src/plan/resolve.js";
import { buildTrustedTaskExecutionAuthority } from "../src/plan/execution-authority.js";
import { synchronizeTrustedTaskCompletionTracking } from "../src/workspace/completion-tracking.js";
import { decodePrepareWorkspaceInput, decodeMeasureWorkspaceRevisionInput } from "../src/decode/workspace-activity.js";
import { digestPrepareWorkspaceInput, digestMeasureWorkspaceRevisionInput } from "../src/canonical/activity-input.js";
import { WorkspaceService } from "../src/workspace/service.js";
import { ConfigRepositoryRegistry } from "../src/workspace/repository-registry.js";
import { makeDevCapabilityLayout, workspaceCapabilitiesFromLayout } from "./helpers/ta013-capabilities.js";

const roots: string[] = [];
afterEach(() => { for (const root of roots.splice(0)) fs.rmSync(root, { recursive: true, force: true }); });
const locator = "specs/004-registration-account-policy/tasks.md";
const baseline = "specs/004-registration-account-policy/development-baseline.json";
const legacy = "specs/001-language-profile-onboarding/tasks.md";
const emptyBaseline = JSON.stringify({ schemaVersion: "development-completion-baseline/1", completedSourceTaskIds: [] });

function fixture() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-feature-tracking-"));
  roots.push(root);
  const write = (file: string, body: string) => {
    fs.mkdirSync(path.dirname(path.join(root, file)), { recursive: true });
    fs.writeFileSync(path.join(root, file), body);
  };
  const read = (file: string) => fs.readFileSync(path.join(root, file), "utf8");
  write(locator, "# Feature 004\n## Phase 1: Setup\n- [ ] T001 First (depends: none)\n- [ ] T002 Second (depends: T001)\n");
  write(baseline, emptyBaseline);
  write(legacy, "# Immutable legacy sentinel\n- [x] T001 Old task\n");
  const git = (...args: string[]) => execFileSync("git", args, { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();
  git("init"); git("add", ".");
  git("-c", "user.name=Test", "-c", "user.email=test@example.invalid", "-c", "core.hooksPath=/dev/null", "commit", "-m", "fixture");
  const deps = { resolveRepositoryRoot: () => root };
  const plan = bindTrustedPlan({ repositoryKey: "lewo", planSourceRevision: git("rev-parse", "HEAD"), sourcePlanLocator: locator }, deps);
  const authority = buildTrustedTaskExecutionAuthority({ plan, resolved: resolveTrustedTaskDefinition(plan, "t001", deps) });
  const input = { repositoryKey: "lewo", repositoryRoot: root, worktreeAbs: root, taskKey: "t001", taskDefinitionAuthority: authority };
  return { root, write, read, authority, input };
}

it("projects only Git-bound feature 004 despite overlapping legacy T001; exact retry is idempotent", () => {
  const f = fixture(); const old = f.read(legacy);
  synchronizeTrustedTaskCompletionTracking(f.input);
  const once = [f.read(locator), f.read(baseline)];
  synchronizeTrustedTaskCompletionTracking(f.input);
  assert.deepEqual([f.read(locator), f.read(baseline)], once);
  assert.match(f.read(locator), /\[x\] T001/);
  assert.match(f.read(locator), /\[ \] T002/);
  assert.deepEqual(JSON.parse(f.read(baseline)).completedSourceTaskIds, ["T001"]);
  assert.equal(f.read(legacy), old);
});

it("repairs either half of interrupted feature-local projection", () => {
  const f = fixture();
  f.write(locator, f.read(locator).replace("[ ] T001", "[X] T001"));
  synchronizeTrustedTaskCompletionTracking(f.input);
  f.write(locator, f.read(locator).replace("[x] T001", "[ ] T001"));
  synchronizeTrustedTaskCompletionTracking(f.input);
  assert.match(f.read(locator), /\[x\] T001/);
  assert.deepEqual(JSON.parse(f.read(baseline)).completedSourceTaskIds, ["T001"]);
});

it("fails closed on wrong task, wrong repository, invalid proof or altered frozen definitions", () => {
  const f = fixture(); const before = f.read(locator);
  assert.throws(() => synchronizeTrustedTaskCompletionTracking({ ...f.input, taskKey: "t002" }), /identity mismatch/);
  assert.throws(() => synchronizeTrustedTaskCompletionTracking({ ...f.input, taskDefinitionAuthority: { ...f.authority, sourceRepositoryKey: "other" } }), /identity mismatch/);
  assert.throws(() => synchronizeTrustedTaskCompletionTracking({ ...f.input, taskDefinitionAuthority: { ...f.authority, definitionDigest: `sha256:${"0".repeat(64)}` as typeof f.authority.definitionDigest } }));
  assert.equal(f.read(locator), before);
  f.write(locator, before.replace("First", "Injected"));
  assert.throws(() => synchronizeTrustedTaskCompletionTracking(f.input), /frozen plan/);
  assert.equal(f.read(baseline), emptyBaseline);
});

it("rejects neighboring checkbox disagreement and unknown baseline tasks before writes", () => {
  const f = fixture();
  f.write(locator, f.read(locator).replace("[ ] T002", "[x] T002"));
  assert.throws(() => synchronizeTrustedTaskCompletionTracking(f.input), /disagree/);
  f.write(baseline, JSON.stringify({ schemaVersion: "development-completion-baseline/1", completedSourceTaskIds: ["T332"] }));
  assert.throws(() => synchronizeTrustedTaskCompletionTracking(f.input), /absent from feature/);
  assert.match(f.read(locator), /\[ \] T001/);
});

it("rejects symlink redirection to feature 001 without touching its bytes", () => {
  const f = fixture(); const old = f.read(legacy);
  fs.unlinkSync(path.join(f.root, locator));
  fs.symlinkSync(path.join(f.root, legacy), path.join(f.root, locator));
  assert.throws(() => synchronizeTrustedTaskCompletionTracking(f.input), /symlinks/);
  assert.equal(f.read(legacy), old);
});

it("activity decoders bind authority and include it in prepare/measure cache identity", () => {
  const f = fixture();
  const raw = {
    repositoryKey: "lewo", baseRevision: f.authority.planSourceRevision,
    executionScopeKey: "A".repeat(52), taskKey: "t001",
    requestCorrelationId: "12345678-1234-4234-8234-123456789abc",
  };
  const old = decodePrepareWorkspaceInput(raw);
  const scoped = decodePrepareWorkspaceInput({ ...raw, taskDefinitionAuthority: f.authority });
  assert.notEqual(digestPrepareWorkspaceInput(old), digestPrepareWorkspaceInput(scoped));
  assert.throws(() => decodePrepareWorkspaceInput({ ...raw, taskDefinitionAuthority: null }));
  assert.throws(() => decodePrepareWorkspaceInput({ ...raw, taskDefinitionAuthority: { ...f.authority, taskKey: "t002" } }));
  const measure = { workspaceRef: { id: "workspace-1" }, executionScopeKey: raw.executionScopeKey, taskKey: raw.taskKey, requestCorrelationId: raw.requestCorrelationId, logicalImplementationAttempt: 0 };
  const a = decodeMeasureWorkspaceRevisionInput(measure);
  const b = decodeMeasureWorkspaceRevisionInput({ ...measure, taskDefinitionAuthority: f.authority });
  assert.notEqual(digestMeasureWorkspaceRevisionInput(a), digestMeasureWorkspaceRevisionInput(b));
});

it("WorkspaceService passes feature authority through real prepare, cached retry and measurement", () => {
  const f = fixture();
  const layout = makeDevCapabilityLayout("lewo-feature-workspace-");
  roots.push(layout.baseRoot);
  const service = new WorkspaceService({
    capabilities: workspaceCapabilitiesFromLayout(layout, { repositoryKey: "lewo", repositoryRoot: f.root }),
    repositoryRegistry: new ConfigRepositoryRegistry({ repositoryKey: "lewo", repositoryRoot: f.root }),
  });
  const input = decodePrepareWorkspaceInput({
    repositoryKey: "lewo", baseRevision: f.authority.planSourceRevision,
    executionScopeKey: "A".repeat(52), taskKey: "t001",
    requestCorrelationId: "12345678-1234-4234-8234-123456789abc", taskDefinitionAuthority: f.authority,
  });
  const ref = service.prepareWorkspace(input);
  assert.deepEqual(service.prepareWorkspace(input), ref);
  const entries = execFileSync("git", ["worktree", "list", "--porcelain"], { cwd: f.root, encoding: "utf8" });
  const worktree = [...entries.matchAll(/^worktree (.+)$/gm)].map(m => m[1]!).find(p => p !== f.root)!;
  assert.ok(worktree);
  const tasks = path.join(worktree, locator);
  assert.match(fs.readFileSync(tasks, "utf8"), /\[x\] T001/);
  assert.match(f.read(locator), /\[ \] T001/, "primary checkout is not a task worktree");
  fs.writeFileSync(tasks, fs.readFileSync(tasks, "utf8").replace("[x] T001", "[ ] T001"));
  const measurement = service.measureWorkspaceRevision(decodeMeasureWorkspaceRevisionInput({
    workspaceRef: ref, executionScopeKey: input.executionScopeKey, taskKey: input.taskKey,
    requestCorrelationId: input.requestCorrelationId, logicalImplementationAttempt: 0,
    taskDefinitionAuthority: f.authority,
  }));
  assert.ok(measurement.treeRevision);
  assert.match(fs.readFileSync(tasks, "utf8"), /\[x\] T001/);
  assert.equal(fs.readFileSync(path.join(worktree, legacy), "utf8"), f.read(legacy));
});
