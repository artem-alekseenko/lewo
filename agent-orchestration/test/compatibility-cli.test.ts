import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { bindTrustedPlan } from "../src/plan/bind.js";
import { computePlanDigest, digestTaskDefinitionV1 } from "../src/plan/canonicalize.js";
import { verifyNewSpeckitPlan } from "../src/plan/compatibility.js";
import { parseSpeckitTasksMarkdown } from "../src/plan/parse-speckit.js";
import { ORDINARY_CHECKS_VERIFICATION_AUTHORITY as verificationAuthority } from "../src/plan/verification-authority.js";

const valid = "## Phase 1: Demo\n- [ ] T001 Test (depends: none) (validation: web-typecheck)\n";
const file = "tasks.md";
function sandbox() {
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "compatibility-"));
  const git = (...args: string[]) => execFileSync("git", ["-c", "core.hooksPath=/dev/null",
    "-c", "user.name=Fixture", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false",
    ...args], { cwd, encoding: "utf8", timeout: 5000 }).trim();
  git("init", "-q");
  const write = (text: string | Buffer) => fs.writeFileSync(path.join(cwd, file), text);
  write(valid);
  return { cwd, git, write };
}

test("frozen Git identity survives working tree drift and a new gate result", t => {
  const { cwd, git, write } = sandbox();
  t.after(() => fs.rmSync(cwd, { recursive: true, force: true }));
  const gate = () => verifyNewSpeckitPlan(fs.readFileSync(path.join(cwd, file)), file);
  const first = gate();
  assert.equal(first.status, "PASS");
  assert.equal(first.executionAuthorized, false);
  git("add", file);
  git("commit", "-qm", "test(plan): freeze synthetic fixture (SK-MIG-08)");
  const bind = (planSourceRevision: string) => bindTrustedPlan({
    repositoryKey: "lewo", sourcePlanLocator: file, planSourceRevision, verificationAuthority,
  }, { resolveRepositoryRoot: () => cwd });
  const revision = git("rev-parse", "HEAD");
  assert.equal(git("show", revision + ":" + file), valid.trim());
  const frozen = bind(revision);
  const original = structuredClone(frozen);
  assert.equal(frozen.planDigest, computePlanDigest(frozen));
  assert.equal(frozen.tasks[0]!.definitionDigest, digestTaskDefinitionV1(parseSpeckitTasksMarkdown(valid).tasks[0]!.canonical));
  write(valid.replace("Test", "Changed"));
  assert.notEqual(gate().sha256, first.sha256);
  assert.deepEqual(bind(revision), original);
  assert.deepEqual(frozen, original);
  write(valid.replace("[ ]", "[X]"));
  git("commit", "-qam", "test(plan): check synthetic row (SK-MIG-08)");
  const second = bind(git("rev-parse", "HEAD"));
  assert.deepEqual(second.tasks, frozen.tasks);
  assert.notEqual(second.planDigest, frozen.planDigest);
  assert.equal(computePlanDigest({ ...second, planSourceRevision: revision }), frozen.planDigest);
  assert.deepEqual(bind(revision), original);
});

test("CLI is bounded, deterministic and read-only with process and network spies", { timeout: 60000 }, t => {
  const { cwd, git, write } = sandbox();
  t.after(() => fs.rmSync(cwd, { recursive: true, force: true }));
  const root = path.resolve(__dirname, "../../..");
  const local = (name: string) => path.join(cwd, name);
  const launcher = "scripts/speckit-check-plan";
  for (const name of [launcher, launcher + ".cjs", "agent-orchestration/src", "agent-orchestration/.nvmrc"]) {
    fs.cpSync(path.join(root, name), local(name), { recursive: true });
  }
  fs.symlinkSync(path.join(root, "agent-orchestration/node_modules"), local("agent-orchestration/node_modules"));
  fs.mkdirSync(local(".specify"));
  fs.writeFileSync(local(".specify/feature.json"), "{}");
  git("add", file, ".specify/feature.json");
  const state = () => [file, ".specify/feature.json", ".git/index", ".git/config"].map(
    name => fs.readFileSync(local(name)).toString("hex")).concat(fs.readdirSync(cwd, {recursive:true, encoding:"utf8"}).sort());
  fs.writeFileSync(local("spy.cjs"), `
    const deny = () => process.exit(97);
    const cp = require("node:child_process");
    for (const key of Object.keys(cp)) if (/^(spawn|exec|fork)/.test(key)) cp[key] = deny;
    require("node:net").Socket.prototype.connect = deny;
    global.fetch = deny;
    require("node:module").syncBuiltinESMExports();
    require("node:module").registerHooks({resolve(name, ctx, next) {
      if (name.startsWith("@temporalio/")) deny();
      return next(name, ctx);
    }});
  `);
  function run(code: number, args: string[], env = {}) {
    const r = spawnSync(local(launcher), [...args, "--json"], { cwd, encoding: "utf8", timeout: 5000,
      env: { ...process.env, NODE_OPTIONS: "--require=./spy.cjs", ...env } });
    assert.equal(r.status, code, r.stderr + r.stdout);
    assert.equal(r.stderr, "");
    const value = JSON.parse(r.stdout);
    assert.equal(value.status, ["PASS", "FAIL", "ERROR"][code]);
    return r.stdout;
  }
  const before = state();
  const ok = run(0, [file]);
  assert.equal(run(0, [file]), ok);
  assert.deepEqual(state(), before);
  write(valid.replace("none", "T002") + valid.split("\n")[1]!.replace("T001", "T002"));
  assert.match(run(0, [file]), /forward_same_phase_dependency/);
  write(valid.replace("web-typecheck", "unknown"));
  assert.match(run(1, [file]), /unsupported task validation/);
  write(Buffer.of(255));
  run(1, [file]);
  write(Buffer.alloc(2097153));
  run(1, [file]);
  fs.symlinkSync(os.tmpdir(), local("outside"));
  fs.symlinkSync(local(file), local("link"));
  execFileSync("mkfifo", [local("fifo")], {timeout: 5000});
  for (const args of [[], ["--bad"], [file,"--bad"], ["missing.md"], ["../tasks.md"],
    [local(file)], ["outside/tasks.md"], ["link"], ["fifo"], ["scripts"]]) run(2, args);
  run(2, [file], { PATH: "/nonexistent" });
  fs.renameSync(local("agent-orchestration/src"), local("missing-src"));
  run(2, [file]);
});
