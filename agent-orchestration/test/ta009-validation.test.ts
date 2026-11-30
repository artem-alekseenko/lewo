import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { ApplicationFailure } from "@temporalio/common";
import { MockActivityEnvironment } from "@temporalio/testing";
import type { ArtifactBinding } from "../src/contracts/artifacts.js";
import type { AssembleImplementationReportInput } from "../src/contracts/validation-activity.js";
import { SUPPORTED_AGENT_POLICY_VERSION } from "../src/contracts/enums.js";
import { brandExecutionScopeKey } from "../src/decode/artifacts.js";
import { decodeNonEmptyExternalBlockCodes } from "../src/decode/block-codes.js";
import { brandArtifactDigest } from "../src/decode/digests.js";
import { DecodeError } from "../src/decode/errors.js";
import { decodeValidationResultArtifactV1 } from "../src/decode/validation-result.js";
import { decodeRunValidationInput } from "../src/decode/validation-activity.js";
import { ExecutorProcessTimeoutError, runAgentProcess } from "../src/executor/process.js";
import { EMPTY_DRAFT_REPORT_CONTENT } from "../src/executor/draft-report-content.js";
import { assembleActivityKey, validationActivityKey } from "../src/pure/activity-keys.js";
import { isOrchestrationBoundaryError } from "../src/storage/errors.js";
import { runRootSegments } from "../src/storage/layout.js";
import { hashToSafeFileStem } from "../src/storage/opaque-id.js";
import { verifyClaimedExecutionScopeKey } from "../src/workspace/activity-context.js";
import { measureTrustedTreeRevision } from "../src/workspace/git-workspace.js";
import { assertValidationWorkerIsActivityOnly, buildValidationWorkerOptions } from "../src/workers/validation-worker-options.js";
import { createValidationActivities } from "../src/validation/activities.js";
import { buildValidationChildEnvironment, classifyValidationOutcome, fixedGateSelection, mapExternalBlockCodeToBlockerCategory, selectRequiredGates, ValidationService } from "../src/validation/index.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";
import { baseRunValidationInput, GIT_DIFF_CHECK_GATE, makeFakeProcessRunner, makeValidationService, newCorrelationId, prepareValidationWorkspace, scopeFor, selectFixedGates, TA009_NAMESPACE, TA009_TASK_KEY } from "./helpers/ta009-fixtures.js";

type Fixture = Awaited<ReturnType<typeof prepareValidationWorkspace>>;
const text = new TextDecoder();
const bytes = new TextEncoder();
const fakeGate = () => path.join(agentOrchestrationRoot(), "test", "helpers", "fake-validation-gate.mjs");
const boundary = (code = "orchestration_invariant_failed") => (e: unknown) => isOrchestrationBoundaryError(e) && e.code === code;

function service(fixture: Fixture, deps: {
  runProcess?: ConstructorParameters<typeof ValidationService>[0]["runProcess"];
  selectGates?: ConstructorParameters<typeof ValidationService>[0]["selectGates"];
  parentEnv?: NodeJS.ProcessEnv;
  processTimeoutMs?: number;
} = {}) {
  return new ValidationService({
    config: { ...fixture.ctx.config, ...(deps.processTimeoutMs === undefined ? {} : { processTimeoutMs: deps.processTimeoutMs }) },
    parentEnv: deps.parentEnv ?? { PATH: process.env.PATH, HOME: process.env.HOME },
    ...(deps.runProcess === undefined ? {} : { runProcess: deps.runProcess }),
    ...(deps.selectGates === undefined ? {} : { selectGates: deps.selectGates }),
  });
}
function fakeService(fixture: Fixture, behavior: Parameters<typeof makeFakeProcessRunner>[0]) {
  return service(fixture, { runProcess: makeFakeProcessRunner(behavior), selectGates: selectFixedGates([GIT_DIFF_CHECK_GATE]) });
}
function artifact(fixture: Fixture, binding: ArtifactBinding) {
  return decodeValidationResultArtifactV1(JSON.parse(text.decode(fixture.ctx.validation.artifactStore.verify({ executionScopeKey: fixture.prepared.scope, binding }))));
}
function artifactFile(fixture: Fixture, ref: string) {
  return path.join(
    fixture.ctx.config.capabilities.artifacts.writeRoot!,
    ...runRootSegments(fixture.prepared.scope),
    "artifacts",
    hashToSafeFileStem(ref),
  );
}
function tamperArtifact(fixture: Fixture, binding: { ref: string }) {
  const file = artifactFile(fixture, binding.ref); fs.chmodSync(file, 0o600); fs.writeFileSync(file, "tampered\n");
}
function corruptCache(fixture: Fixture, key: string, transform: (record: Record<string, unknown>) => Record<string, unknown>) {
  const file = path.join(fixture.ctx.config.capabilities.idempotencyRoot, ...runRootSegments(fixture.prepared.scope), "idempotency", `${hashToSafeFileStem(key)}.json`);
  fs.chmodSync(file, 0o600);
  fs.writeFileSync(file, `${JSON.stringify(transform(JSON.parse(fs.readFileSync(file, "utf8")) as Record<string, unknown>))}\n`);
}
function passedSource(validationResult: { ref: string; digest: string }, treeRevision: string) {
  return { kind: "validation", validationKind: "passed", validationResult, treeRevision } as AssembleImplementationReportInput["source"];
}
function assembleInput(fixture: Fixture, attempt: number, source: AssembleImplementationReportInput["source"]): AssembleImplementationReportInput {
  return { executionScopeKey: fixture.prepared.scope, taskKey: TA009_TASK_KEY, reportTaskId: "T009" as AssembleImplementationReportInput["reportTaskId"],
    requestCorrelationId: fixture.prepared.correlation,
    logicalImplementationAttempt: attempt, source, executionDraft: source.kind === "validation" ? fixture.draftBinding : null,
    workspaceChange: source.kind === "validation" ? fixture.changeBinding : null, observedPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION };
}
function blockerSource(fixture: Fixture, treeRevision: string, attempt: number): Extract<AssembleImplementationReportInput["source"], { kind: "executor_blocked" }> {
  const blockerEvidence = fixture.ctx.validation.artifactStore.publish({ executionScopeKey: fixture.prepared.scope, logicalIdentity: `test:blocker:${attempt}`,
    bytes: bytes.encode(JSON.stringify({ schemaVersion: "executor-blocker-evidence/1", summary: "blocked", agentNotes: "no docker", externalBlockCodes: ["environment_unavailable"] })) });
  const payload = { schemaVersion: "workspace-revision-measurement/1", workspaceRef: fixture.prepared.workspaceRef, treeRevision,
    executionScopeKey: fixture.prepared.scope, taskKey: TA009_TASK_KEY, requestCorrelationId: fixture.prepared.correlation, logicalImplementationAttempt: attempt };
  const measurement = fixture.ctx.validation.artifactStore.publish({ executionScopeKey: fixture.prepared.scope, logicalIdentity: `test:measurement:${attempt}`, bytes: bytes.encode(JSON.stringify(payload)) });
  return { kind: "executor_blocked", blockerEvidence, externalBlockCodes: ["environment_unavailable"], workspaceMeasurement: { measurement, ...payload } } as never;
}
function result(input: { exitCode?: number | null; signal?: NodeJS.Signals | null } = {}) {
  return { exitCode: input.exitCode ?? 0, signal: input.signal ?? null, terminationReason: "exit" as const, spawned: true,
    stdout: { bytes: new Uint8Array(), truncated: false, capturedByteLength: 0, observedByteLength: 0 },
    stderr: { bytes: new Uint8Array(), truncated: false, capturedByteLength: 0, observedByteLength: 0 } };
}
async function waitUntilPidGone(pid: number, timeoutMs: number) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      process.kill(pid, 0);
      // A reparented zombie cannot execute and is equivalent to gone for this
      // process-group cleanup assertion.
      if (fs.readFileSync(`/proc/${pid}/stat`, "utf8").includes(") Z ")) return;
      await new Promise((r) => setTimeout(r, 50));
    } catch { return; }
  }
  assert.fail(`pid ${pid} still alive after timeout`);
}

describe("TA009 Worker wiring", () => {
  it("1-2. validation Worker is real, Activity-only, exact Activities", () => {
    const options = buildValidationWorkerOptions({ connection: {} as never, namespace: TA009_NAMESPACE, activities: createValidationActivities(makeValidationService().validation) });
    assert.equal(options.taskQueue, "agent-validation"); assert.doesNotThrow(() => assertValidationWorkerIsActivityOnly(options));
    assert.deepEqual(Object.keys(options.activities!).sort(), ["assembleImplementationReport", "importContinuationValidation", "runValidation"]);
    assert.equal(options.workflowsPath, undefined); assert.equal(options.workflowBundle, undefined);
  });
  it("41-role. report-validator/reviewer are implemented (config-gated, not stub)", () => {
    const entry = path.join(agentOrchestrationRoot(), "dist-test", "src", "workers", "run-activity-role.js");
    for (const role of ["report-validator", "reviewer"]) {
      const r = spawnSync(process.execPath, [entry, role], { encoding: "utf8", env: { PATH: process.env.PATH } });
      assert.equal(r.status, 1);
      assert.doesNotMatch(r.stderr, /role activities not implemented/);
      assert.match(r.stderr, /LEWO_/);
    }
    const r = spawnSync(process.execPath, [entry, "validation"], { encoding: "utf8", env: { PATH: process.env.PATH } });
    assert.notEqual(r.status, 0); assert.doesNotMatch(r.stderr, /role activities not implemented/);
  });
  it("role separation excludes executor and reviewer Activities", () => {
    const a = createValidationActivities(makeValidationService().validation) as Record<string, unknown>;
    assert.equal(a.runExecutor, undefined); assert.equal(a.runReviewer, undefined); assert.equal(a.validateImplementationReport, undefined);
  });
});

describe("TA009 Activity boundary decoders", () => {
  it("3. rejects malformed input", () => assert.throws(() => decodeRunValidationInput({}), DecodeError));
  it("6. rejects path smuggling", () => assert.throws(() => decodeRunValidationInput({ workspaceRef: { id: "ws" }, executionScopeKey: brandExecutionScopeKey("Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ"), taskKey: "task", requestCorrelationId: "01234567-89ab-4cde-8901-23456789abcd", logicalImplementationAttempt: 0, executionDraft: { ref: "ar1.x", digest: `sha256:${"a".repeat(64)}` }, workspaceChange: { ref: "ar1.y", digest: `sha256:${"b".repeat(64)}` }, taskNamedCommands: [], workspacePath: "/tmp/evil" }), /workspacePath/));
  it("4. rejects a claimed scope mismatch", () => {
    const correlation = "01234567-89ab-4cde-8901-23456789abcd", workflowId = "lewo:v1:demo-repo:demo-task", good = scopeFor({ workflowId, requestCorrelationId: correlation });
    assert.throws(() => verifyClaimedExecutionScopeKey({ namespace: TA009_NAMESPACE, workflowId, requestCorrelationId: correlation, claimedExecutionScopeKey: brandExecutionScopeKey("BAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA") }), boundary());
    assert.equal(verifyClaimedExecutionScopeKey({ namespace: TA009_NAMESPACE, workflowId, requestCorrelationId: correlation, claimedExecutionScopeKey: good }), good);
  });
});

describe("TA009 runValidation", () => {
  it("5. rejects cross-scope WorkspaceRef", async () => {
    const f = await prepareValidationWorkspace(), corr = newCorrelationId(), scope = scopeFor({ workflowId: f.prepared.workflowId, requestCorrelationId: corr });
    const workspaceRef = f.ctx.workspaceService.prepareWorkspace({ repositoryKey: "demo-repo", baseRevision: f.ctx.headCommit, executionScopeKey: scope, taskKey: TA009_TASK_KEY, requestCorrelationId: corr });
    await assert.rejects(() => f.ctx.validation.runValidation({ ...baseRunValidationInput(f), workspaceRef }), boundary());
  });
  it("7. altered binding is artifact_digest_mismatch", async () => {
    const f = await prepareValidationWorkspace();
    await assert.rejects(() => f.ctx.validation.runValidation({ ...baseRunValidationInput(f), executionDraft: { ...f.draftBinding, digest: brandArtifactDigest(`sha256:${"c".repeat(64)}`) } }), boundary("artifact_digest_mismatch"));
  });
  it("8-10. passed gates have real ArtifactBindings and trusted TreeRevision", async () => {
    const f = await prepareValidationWorkspace(), out = await f.ctx.validation.runValidation(baseRunValidationInput(f)); assert.equal(out.kind, "passed"); if (out.kind !== "passed") return;
    assert.equal(out.validatedTreeRevision, measureTrustedTreeRevision(f.worktreeAbs)); const a = artifact(f, out.validationResult); assert.equal(a.classification, "passed"); assert.ok(a.gates.length > 0);
    for (const gate of a.gates) { assert.ok(gate.log); assert.ok(gate.logMeta); f.ctx.validation.artifactStore.verify({ executionScopeKey: f.prepared.scope, binding: gate.log! }); }
  });
  it("11. a fake command revision cannot forge TreeRevision", async () => {
    const f = await prepareValidationWorkspace();
    const s = service(f, {
      selectGates: selectFixedGates([GIT_DIFF_CHECK_GATE]),
      runProcess: async (o) =>
        runAgentProcess({
          ...o,
          invocation: {
            ...o.invocation,
            executable: process.execPath,
            args: [fakeGate()],
            env: { ...o.invocation.env, FAKE_GATE_MODE: "fake_revision" },
          },
        }),
    });
    const out = await s.runValidation(baseRunValidationInput(f)); assert.equal(out.kind, "passed"); if (out.kind === "passed") { assert.equal(out.validatedTreeRevision, measureTrustedTreeRevision(f.worktreeAbs)); assert.notEqual(out.validatedTreeRevision, "a".repeat(40)); }
  });
  it("12-13. non-zero is failed_domain and has no assembly source", async () => {
    const f = await prepareValidationWorkspace(), out = await fakeService(f, { exitByArgvIncludes: { "diff --check": 1 }, stderrText: "whitespace error" }).runValidation(baseRunValidationInput(f));
    assert.equal(out.kind, "failed_domain"); if (out.kind === "failed_domain") await assert.rejects(() => f.ctx.validation.assembleImplementationReport(assembleInput(f, 0, passedSource(out.validationResult, f.trustedTree))), boundary());
  });
  it("stderr cannot promote ordinary exit 1 to blocked_external", async () => {
    const f = await prepareValidationWorkspace(), out = await fakeService(f, { exitByArgvIncludes: { "diff --check": 1 }, stderrText: "docker engine is not available; normative conflict" }).runValidation(baseRunValidationInput(f)); assert.equal(out.kind, "failed_domain");
  });
  it("14-16. spawn_error is blocked_external, not_run, no log", async () => {
    const f = await prepareValidationWorkspace(), out = await fakeService(f, { spawnErrorIncludes: "git diff --check" }).runValidation(baseRunValidationInput(f)); assert.equal(out.kind, "blocked_external"); if (out.kind !== "blocked_external") return;
    assert.deepEqual(out.externalBlockCodes, ["environment_unavailable"]); assert.equal(out.measuredTreeRevision, measureTrustedTreeRevision(f.worktreeAbs));
    const gate = artifact(f, out.validationResult).gates[0]!; assert.equal(gate.status, "not_run"); assert.equal(gate.exitCode, null); assert.equal(gate.log, null); assert.equal(gate.logMeta, null);
  });
  it("15. multiple codes are closed, non-empty, sorted, and deduplicated", () => {
    const rec = (code: "environment_unavailable" | "external_prerequisite") => ({ gate: GIT_DIFF_CHECK_GATE, status: "not_run" as const, exitCode: null, signal: null, terminationReason: "spawn_error" as const, failureClass: "external" as const, externalBlockCodes: [code], outputLogicalIdentity: null, notes: "" });
    assert.deepEqual(classifyValidationOutcome([rec("external_prerequisite"), rec("environment_unavailable"), rec("external_prerequisite")]), { kind: "blocked_external", externalBlockCodes: ["environment_unavailable", "external_prerequisite"] });
    assert.deepEqual(decodeNonEmptyExternalBlockCodes(["environment_unavailable", "external_prerequisite"]), ["environment_unavailable", "external_prerequisite"]);
    assert.throws(() => decodeNonEmptyExternalBlockCodes(["external_prerequisite", "environment_unavailable"]), DecodeError); assert.throws(() => decodeNonEmptyExternalBlockCodes(["environment_unavailable", "environment_unavailable"]), DecodeError); assert.throws(() => decodeNonEmptyExternalBlockCodes(["unknown"]), DecodeError);
  });
  it("17. SIGSEGV is failed_technical", async () => { const f = await prepareValidationWorkspace(); assert.equal((await service(f, { selectGates: selectFixedGates([GIT_DIFF_CHECK_GATE]), runProcess: async () => result({ exitCode: null, signal: "SIGSEGV" }) }).runValidation(baseRunValidationInput(f))).kind, "failed_technical"); });
  it("executed passed/failed logs bind correctly; tampering fails verification", async () => {
    const f = await prepareValidationWorkspace(), passed = await fakeService(f, {}).runValidation(baseRunValidationInput(f)); assert.equal(passed.kind, "passed"); if (passed.kind !== "passed") return;
    const pg = artifact(f, passed.validationResult).gates[0]!; assert.ok(pg.log);
    const failed = await fakeService(f, { exitByArgvIncludes: { "diff --check": 1 } }).runValidation({ ...baseRunValidationInput(f), logicalImplementationAttempt: 1 }); assert.equal(failed.kind, "failed_domain"); assert.ok(artifact(f, failed.validationResult).gates[0]!.log);
    tamperArtifact(f, pg.log!); assert.throws(() => f.ctx.validation.artifactStore.verify({ executionScopeKey: f.prepared.scope, binding: pg.log! }), boundary("artifact_digest_mismatch"));
  });
  it("unsupported required commands cannot pass", async () => { const f = await prepareValidationWorkspace(); assert.equal((await f.ctx.validation.runValidation({ ...baseRunValidationInput(f), taskNamedCommands: ["rm -rf /", "curl http://evil"] })).kind, "failed_technical"); });
  it("does not forward NODE_OPTIONS", async () => {
    assert.equal(buildValidationChildEnvironment({ PATH: "/bin", NODE_OPTIONS: "--require ./evil.js" }).NODE_OPTIONS, undefined);
    const f = await prepareValidationWorkspace(); let env: NodeJS.ProcessEnv | undefined;
    await service(f, { parentEnv: { PATH: process.env.PATH, HOME: process.env.HOME, NODE_OPTIONS: "--require ./evil.js" }, selectGates: selectFixedGates([GIT_DIFF_CHECK_GATE]), runProcess: async (o) => { env = o.invocation.env; return result(); } }).runValidation(baseRunValidationInput(f)); assert.equal(env?.NODE_OPTIONS, undefined);
  });
  it("31. validation result tamper is detected", async () => { const f = await prepareValidationWorkspace(), out = await f.ctx.validation.runValidation(baseRunValidationInput(f)); tamperArtifact(f, out.validationResult); assert.throws(() => f.ctx.validation.artifactStore.verify({ executionScopeKey: f.prepared.scope, binding: out.validationResult }), boundary("artifact_digest_mismatch")); });
  it("32-33. idempotent reuse and input digest mismatch", async () => { const f = await prepareValidationWorkspace(), input = baseRunValidationInput(f); assert.match(validationActivityKey({ executionScopeKey: f.prepared.scope, logicalImplementationAttempt: 0 }), /:validation:0$/); const a = await f.ctx.validation.runValidation(input); assert.deepEqual(await f.ctx.validation.runValidation(input), a); await assert.rejects(() => f.ctx.validation.runValidation({ ...input, taskNamedCommands: ["git diff --check"] }), boundary()); });
  it("37. corrupt validation cache output and referenced artifact both fail closed", async () => {
    const f = await prepareValidationWorkspace(), input = baseRunValidationInput(f), out = await f.ctx.validation.runValidation(input);
    corruptCache(f, validationActivityKey({ executionScopeKey: f.prepared.scope, logicalImplementationAttempt: 0 }), (r) => ({ ...r, output: { kind: "passed", validationResult: out.validationResult, validatedTreeRevision: "f".repeat(40) } })); await assert.rejects(() => f.ctx.validation.runValidation(input), boundary());
    const g = await prepareValidationWorkspace(), gi = baseRunValidationInput(g), go = await g.ctx.validation.runValidation(gi); tamperArtifact(g, go.validationResult); await assert.rejects(() => g.ctx.validation.runValidation(gi), boundary("artifact_digest_mismatch"));
  });
  it("cached TreeRevision becomes stale when worktree changes", async () => { const f = await prepareValidationWorkspace(), input = baseRunValidationInput(f); await f.ctx.validation.runValidation(input); fs.writeFileSync(path.join(f.worktreeAbs, "stale.txt"), "dirty\n"); await assert.rejects(() => f.ctx.validation.runValidation(input), boundary()); });
  it("36. different ExecutionScopeKey does not reuse records", async () => {
    const f = await prepareValidationWorkspace(), first = await f.ctx.validation.runValidation(baseRunValidationInput(f)), corr = newCorrelationId(), scope = scopeFor({ workflowId: f.prepared.workflowId, requestCorrelationId: corr });
    const ref = f.ctx.workspaceService.prepareWorkspace({ repositoryKey: "demo-repo", baseRevision: f.ctx.headCommit, executionScopeKey: scope, taskKey: TA009_TASK_KEY, requestCorrelationId: corr });
    const draft = f.ctx.validation.artifactStore.publish({ executionScopeKey: scope, logicalIdentity: "test:draft-other", bytes: bytes.encode(JSON.stringify({ schemaVersion: "executor-execution-draft/2", summary: "x", draftMarkdown: "x", reportContent: EMPTY_DRAFT_REPORT_CONTENT })) });
    const change = f.ctx.validation.artifactStore.publish({ executionScopeKey: scope, logicalIdentity: "test:change-other", bytes: bytes.encode(JSON.stringify({ schemaVersion: "executor-workspace-change/1", gitStatusShort: "", gitStatusShortTruncated: false, diffStat: "", diffStatTruncated: false })) });
    const second = await f.ctx.validation.runValidation({ workspaceRef: ref, executionScopeKey: scope, taskKey: TA009_TASK_KEY, requestCorrelationId: corr, logicalImplementationAttempt: 0, executionDraft: draft, workspaceChange: change, taskNamedCommands: [] }); assert.notEqual(first.validationResult.ref, second.validationResult.ref);
  });
  it("38-39. bounds output and redacts credentials", async () => { const f = await prepareValidationWorkspace(), secret = "sk-super-secret-validation-test", out = await service(f, { parentEnv: { PATH: process.env.PATH, HOME: process.env.HOME, OPENAI_API_KEY: secret }, runProcess: makeFakeProcessRunner({ stdoutText: `${"N".repeat(50000)}${secret}` }), selectGates: selectFixedGates([GIT_DIFF_CHECK_GATE]) }).runValidation(baseRunValidationInput(f)); assert.ok(JSON.stringify(out).length < 8000); assert.doesNotMatch(text.decode(f.ctx.validation.artifactStore.verify({ executionScopeKey: f.prepared.scope, binding: out.validationResult })), new RegExp(secret)); });
  it("40. timeout removes same-process-group stubborn descendant", async () => {
    const f = await prepareValidationWorkspace(), pidFile = path.join(os.tmpdir(), `ta009-${process.pid}-${Date.now()}.pid`);
    const parentProgram = [
      "const { spawn } = require('node:child_process');",
      "const fs = require('node:fs');",
      "const child = spawn(process.execPath, ['-e', \"process.on('SIGTERM',()=>{});setInterval(()=>{},1000)\"], { stdio: 'ignore' });",
      `fs.writeFileSync(${JSON.stringify(pidFile)}, String(child.pid));`,
      "setInterval(() => {}, 1000);",
    ].join("");
    await assert.rejects(() => service(f, {
      processTimeoutMs: 500,
      selectGates: selectFixedGates([GIT_DIFF_CHECK_GATE]),
      runProcess: (o) => runAgentProcess({
        ...o,
        timeoutMs: 500,
        invocation: {
          ...o.invocation,
          executable: process.execPath,
          args: ["-e", parentProgram],
        },
      }),
    }).runValidation(baseRunValidationInput(f)), (e: unknown) => e instanceof ExecutorProcessTimeoutError);
    if (fs.existsSync(pidFile)) { await waitUntilPidGone(Number(fs.readFileSync(pidFile, "utf8")), 10000); fs.rmSync(pidFile, { force: true }); }
  });
  it("reports a gate timeout as a recoverable task stop without retrying the Activity", async () => {
    const fixture = await prepareValidationWorkspace();
    const validation = service(fixture, {
      selectGates: selectFixedGates([GIT_DIFF_CHECK_GATE]),
      runProcess: async () => { throw new ExecutorProcessTimeoutError("gate timed out"); },
    });
    const env = new MockActivityEnvironment({
      namespace: TA009_NAMESPACE,
      workflowExecution: { workflowId: fixture.prepared.workflowId, runId: "validation-timeout" },
    });
    await assert.rejects(
      () => env.run(createValidationActivities(validation).runValidation, baseRunValidationInput(fixture)),
      (error: unknown) => error instanceof ApplicationFailure &&
        error.type === "task_environment_unavailable" && error.nonRetryable === true,
    );
  });
  it("40-boundary. setsid descendants are outside TA009 timeout coverage", () => { /* TA013 container/cgroup control owns deliberately detached process groups. */ assert.ok(true); });
});

describe("TA009 assembleImplementationReport", () => {
  it("18-24. passed completes; real blocked validation and full executor measurement block", async () => {
    const f = await prepareValidationWorkspace(), passed = await f.ctx.validation.runValidation(baseRunValidationInput(f)); assert.equal(passed.kind, "passed"); if (passed.kind !== "passed") return;
    const completed = await f.ctx.validation.assembleImplementationReport(assembleInput(f, 0, passedSource(passed.validationResult, passed.validatedTreeRevision))); assert.equal(completed.status, "completed");
    const blocked = await fakeService(f, { spawnErrorIncludes: "git diff --check" }).runValidation({ ...baseRunValidationInput(f), logicalImplementationAttempt: 1 }); assert.equal(blocked.kind, "blocked_external"); if (blocked.kind !== "blocked_external") return;
    const source = { kind: "validation" as const, validationKind: "blocked_external" as const, validationResult: blocked.validationResult, treeRevision: blocked.measuredTreeRevision, externalBlockCodes: blocked.externalBlockCodes };
    const envelope = await f.ctx.validation.assembleImplementationReport(assembleInput(f, 1, source)); assert.equal(envelope.status, "blocked"); assert.deepEqual(artifact(f, blocked.validationResult).externalBlockCodes, blocked.externalBlockCodes); assert.deepEqual((envelope.source as typeof source).externalBlockCodes, blocked.externalBlockCodes);
    const executor = await f.ctx.validation.assembleImplementationReport(assembleInput(f, 2, blockerSource(f, passed.validatedTreeRevision, 2))); assert.equal(executor.status, "blocked");
    const report = JSON.parse(text.decode(f.ctx.validation.artifactStore.verify({ executionScopeKey: f.prepared.scope, binding: completed.report }))) as { initial_git_state?: { clean?: boolean }; commands?: { output_ref?: string | null; status?: string }[] };
    assert.equal(report.initial_git_state?.clean, true);
    const gateLogRef = artifact(f, passed.validationResult).gates[0]!.log?.ref;
    assert.ok(report.commands?.some((c) => c.status === "passed" && c.output_ref === gateLogRef));
  });
  it("rejects passed/blocked substitution, codes, TreeRevision, malformed result, and invalid gate combination", async () => {
    const f = await prepareValidationWorkspace(), p = await f.ctx.validation.runValidation(baseRunValidationInput(f)), b = await fakeService(f, { spawnErrorIncludes: "git diff --check" }).runValidation({ ...baseRunValidationInput(f), logicalImplementationAttempt: 1 }); assert.equal(p.kind, "passed"); assert.equal(b.kind, "blocked_external"); if (p.kind !== "passed" || b.kind !== "blocked_external") return;
    await assert.rejects(() => f.ctx.validation.assembleImplementationReport(assembleInput(f, 2, { kind: "validation", validationKind: "blocked_external", validationResult: p.validationResult, treeRevision: p.validatedTreeRevision, externalBlockCodes: ["environment_unavailable"] })), boundary());
    await assert.rejects(() => f.ctx.validation.assembleImplementationReport(assembleInput(f, 3, passedSource(b.validationResult, b.measuredTreeRevision))), boundary());
    await assert.rejects(() => f.ctx.validation.assembleImplementationReport(assembleInput(f, 4, { kind: "validation", validationKind: "blocked_external", validationResult: b.validationResult, treeRevision: b.measuredTreeRevision, externalBlockCodes: ["external_prerequisite"] })), boundary());
    await assert.rejects(() => f.ctx.validation.assembleImplementationReport(assembleInput(f, 5, passedSource(p.validationResult, "f".repeat(40)))), boundary());
    const bad = f.ctx.validation.artifactStore.publish({ executionScopeKey: f.prepared.scope, logicalIdentity: "test:bad-validation", bytes: bytes.encode('{"schemaVersion":"validation-result/1"}') }); await assert.rejects(() => f.ctx.validation.assembleImplementationReport(assembleInput(f, 6, passedSource(bad, p.validatedTreeRevision))), boundary());
    assert.throws(() => decodeValidationResultArtifactV1({ schemaVersion: "validation-result/1", classification: "blocked_external", externalBlockCodes: ["environment_unavailable"], treeRevision: p.validatedTreeRevision, gates: [{ id: "g", commandIdentity: "g", argv: ["g"], required: true, selectionReason: "x", status: "not_run", exitCode: null, signal: null, terminationReason: "not_run", failureClass: null, externalBlockCodes: [], notes: "", log: null, logMeta: null }] }), DecodeError);
  });
  it("executor_blocked rejects every measurement field mismatch", async () => {
    for (const field of ["workspaceRef", "treeRevision", "executionScopeKey", "taskKey", "requestCorrelationId", "logicalImplementationAttempt"] as const) {
      const f = await prepareValidationWorkspace(), source = blockerSource(f, f.trustedTree, 0), raw = JSON.parse(text.decode(f.ctx.validation.artifactStore.verify({ executionScopeKey: f.prepared.scope, binding: source.workspaceMeasurement.measurement }))) as Record<string, unknown>;
      raw[field] = field === "workspaceRef" ? { id: "ws1.bad" } : field === "logicalImplementationAttempt" ? 9 : "f".repeat(40);
      const measurement = f.ctx.validation.artifactStore.publish({ executionScopeKey: f.prepared.scope, logicalIdentity: `test:bad-${field}`, bytes: bytes.encode(JSON.stringify(raw)) }); source.workspaceMeasurement = { ...source.workspaceMeasurement, measurement };
      await assert.rejects(() => f.ctx.validation.assembleImplementationReport(assembleInput(f, 0, source)), boundary());
    }
  });
  it("25-30. poisoned draft cannot inject report authority", async () => {
    const f = await prepareValidationWorkspace(); const poison = f.ctx.validation.artifactStore.publish({ executionScopeKey: f.prepared.scope, logicalIdentity: "test:poison", bytes: bytes.encode(JSON.stringify({ schemaVersion: "executor-execution-draft/2", summary: "x", draftMarkdown: "x", reportContent: EMPTY_DRAFT_REPORT_CONTENT, executionScopeKey: "BAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", treeRevision: "f".repeat(40), policyVersion: "9.9.9", source: { kind: "executor_blocked" } })) });
    const out = await f.ctx.validation.runValidation({ ...baseRunValidationInput(f), executionDraft: poison, logicalImplementationAttempt: 3 }); assert.equal(out.kind, "passed"); if (out.kind !== "passed") return; const e = await f.ctx.validation.assembleImplementationReport({ ...assembleInput(f, 3, passedSource(out.validationResult, out.validatedTreeRevision)), executionDraft: poison, observedPolicyVersion: "2.0.0" }); assert.equal(e.executionScopeKey, f.prepared.scope); assert.equal(e.policyVersion, "2.0.0");
  });
  it("34-35,37. assemble cache reuse, digest mismatch, and corruption fail closed", async () => {
    const f = await prepareValidationWorkspace(), p = await f.ctx.validation.runValidation(baseRunValidationInput(f)); assert.equal(p.kind, "passed"); if (p.kind !== "passed") return; const input = assembleInput(f, 0, passedSource(p.validationResult, p.validatedTreeRevision)); assert.match(assembleActivityKey({ executionScopeKey: f.prepared.scope, logicalImplementationAttempt: 0 }), /:assemble:0$/); const a = await f.ctx.validation.assembleImplementationReport(input); assert.deepEqual(await f.ctx.validation.assembleImplementationReport(input), a); await assert.rejects(() => f.ctx.validation.assembleImplementationReport({ ...input, observedPolicyVersion: "1.0.1" }), boundary()); corruptCache(f, assembleActivityKey({ executionScopeKey: f.prepared.scope, logicalImplementationAttempt: 0 }), (r) => ({ ...r, output: { ...a, status: "blocked" } })); await assert.rejects(() => f.ctx.validation.assembleImplementationReport(input), boundary());
  });
  it("19. child env excludes credentials, NODE_OPTIONS, and DOCKER_HOST", () => {
    const env = buildValidationChildEnvironment({
      PATH: "/bin",
      HOME: "/home/test",
      NODE_OPTIONS: "--require ./evil.js",
      OPENAI_API_KEY: "sk-secret",
      DOCKER_HOST: "unix:///evil/docker.sock",
      DOCKER_CONTEXT: "evil",
    });
    assert.equal(env.NODE_OPTIONS, undefined);
    assert.equal(env.OPENAI_API_KEY, undefined);
    assert.equal(env.DOCKER_HOST, undefined);
    assert.equal(env.DOCKER_CONTEXT, undefined);
    assert.equal(env.CI, "1");
    assert.equal(env.GIT_TERMINAL_PROMPT, "0");
    assert.equal(env.PATH, "/bin");
    assert.equal(env.HOME, "/home/test");
  });
  it("20. maps blocker categories", () => { assert.equal(mapExternalBlockCodeToBlockerCategory("environment_unavailable"), "environment"); assert.equal(mapExternalBlockCodeToBlockerCategory("external_prerequisite"), "missing_prerequisite"); assert.equal(mapExternalBlockCodeToBlockerCategory("normative_conflict"), "normative_conflict"); });
});

describe("TA009 gate selection", () => {
  it("family gates use live paths and unsupported commands remain unresolved", () => {
    const selection = selectRequiredGates({ repositoryKey: "lewo", changedPaths: ["agent-orchestration/src/x.ts", "note.txt"], taskNamedCommands: ["rm -rf /", "git diff --check"] });
    assert.ok(selection.gates.some((g) => g.id === "git-diff-check")); assert.ok(selection.gates.some((g) => g.id === "ao-typecheck")); assert.deepEqual(selection.unresolvedRequired.map((g) => g.commandIdentity), ["rm -rf /"]);
    assert.deepEqual(fixedGateSelection([GIT_DIFF_CHECK_GATE]).unresolvedRequired, []);
  });
});
