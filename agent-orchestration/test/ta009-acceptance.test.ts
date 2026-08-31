import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import type { ArtifactBinding } from "../src/contracts/artifacts.js";
import type { AssembleImplementationReportInput } from "../src/contracts/validation-activity.js";
import type { ValidateImplementationReportInput } from "../src/contracts/candidates.js";
import { SUPPORTED_AGENT_POLICY_VERSION } from "../src/contracts/enums.js";
import { brandArtifactDigest } from "../src/decode/digests.js";
import { decodeExecutionDraftBytes } from "../src/decode/executor-draft.js";
import { decodeValidationResultArtifactV1 } from "../src/decode/validation-result.js";
import { runAgentProcess } from "../src/executor/process.js";
import { ExecutorService } from "../src/executor/service.js";
import { FakeNodeAgentExecutor, makeExecutorConfig } from "./helpers/ta008-fixtures.js";
import { DecodeError } from "../src/decode/errors.js";
import { assembleActivityKey, validationActivityKey } from "../src/pure/activity-keys.js";
import {
  assertValidTaskKey,
  decodeAgentReportTaskId,
} from "../src/pure/keys.js";
import { buildWorkflowId } from "../src/pure/workflow-id.js";
import { isOrchestrationBoundaryError } from "../src/storage/errors.js";
import { runRootSegments } from "../src/storage/layout.js";
import { hashToSafeFileStem } from "../src/storage/opaque-id.js";
import { ReportValidationRejection } from "../src/validate/errors.js";
import { validateImplementationReport } from "../src/validate/implementation-report.js";
import type { ArtifactByteReader } from "../src/validate/artifact-byte-reader.js";
import {
  assertGatePathsContainedInWorktree,
  isSafeRepoRelativePath,
  parseChangedPathsFromPorcelainZ,
  resolveRequiredCommandIdentity,
  selectRequiredGates,
  ValidationService,
  verifyTrustedValidationResultEvidence,
} from "../src/validation/index.js";
import { measureTrustedTreeRevision } from "../src/workspace/git-workspace.js";
import { resolveOwnedWorkspacePath } from "../src/workspace/owned-workspace-path.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";
import {
  baseRunValidationInput,
  GIT_DIFF_CHECK_GATE,
  makeFakeProcessRunner,
  makeValidationService,
  prepareOwnedWorkspace,
  prepareValidationWorkspace,
  richDraftReportContent,
  selectFixedGates,
  TA009_REPORT_TASK_ID,
  TA009_TASK_KEY,
} from "./helpers/ta009-fixtures.js";

const TYPECHECK_GATE = {
  id: "ao-typecheck",
  argv: ["npm", "--prefix", "agent-orchestration", "run", "typecheck"],
  commandIdentity: "npm --prefix agent-orchestration run typecheck",
  required: true,
  selectionReason: "test",
} as const;

type Fixture = Awaited<ReturnType<typeof prepareValidationWorkspace>>;
const text = new TextDecoder();
const bytes = new TextEncoder();
const fakeGate = () =>
  path.join(agentOrchestrationRoot(), "test", "helpers", "fake-validation-gate.mjs");
const boundary = (code = "orchestration_invariant_failed") => (e: unknown) =>
  isOrchestrationBoundaryError(e) && e.code === code;

function service(
  fixture: Fixture,
  deps: {
    runProcess?: ConstructorParameters<typeof ValidationService>[0]["runProcess"];
    selectGates?: ConstructorParameters<typeof ValidationService>[0]["selectGates"];
  } = {},
) {
  return new ValidationService({
    config: fixture.ctx.config,
    parentEnv: { PATH: process.env.PATH, HOME: process.env.HOME },
    ...(deps.runProcess === undefined ? {} : { runProcess: deps.runProcess }),
    ...(deps.selectGates === undefined ? {} : { selectGates: deps.selectGates }),
  });
}

function artifact(fixture: Fixture, binding: ArtifactBinding) {
  return decodeValidationResultArtifactV1(
    JSON.parse(
      text.decode(
        fixture.ctx.validation.artifactStore.verify({
          executionScopeKey: fixture.prepared.scope,
          binding,
        }),
      ),
    ),
  );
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
  const file = artifactFile(fixture, binding.ref);
  fs.chmodSync(file, 0o600);
  fs.writeFileSync(file, "tampered-nested-gate-log\n");
}

function corruptCache(
  fixture: Fixture,
  key: string,
  transform: (record: Record<string, unknown>) => Record<string, unknown>,
) {
  const file = path.join(
    fixture.ctx.config.capabilities.idempotencyRoot,
    ...runRootSegments(fixture.prepared.scope),
    "idempotency",
    `${hashToSafeFileStem(key)}.json`,
  );
  fs.chmodSync(file, 0o600);
  fs.writeFileSync(
    file,
    `${JSON.stringify(transform(JSON.parse(fs.readFileSync(file, "utf8")) as Record<string, unknown>))}\n`,
  );
}

function passedSource(
  validationResult: ArtifactBinding,
  treeRevision: string,
): AssembleImplementationReportInput["source"] {
  return {
    kind: "validation",
    validationKind: "passed",
    validationResult,
    treeRevision,
  };
}

function assembleInput(
  fixture: Fixture,
  attempt: number,
  source: AssembleImplementationReportInput["source"],
  opts?: {
    taskKey?: string;
    reportTaskId?: AssembleImplementationReportInput["reportTaskId"];
  },
): AssembleImplementationReportInput {
  return {
    executionScopeKey: fixture.prepared.scope,
    taskKey: opts?.taskKey ?? TA009_TASK_KEY,
    reportTaskId: opts?.reportTaskId ?? TA009_REPORT_TASK_ID,
    requestCorrelationId: fixture.prepared.correlation,
    logicalImplementationAttempt: attempt,
    source,
    executionDraft: source.kind === "validation" ? fixture.draftBinding : null,
    workspaceChange: source.kind === "validation" ? fixture.changeBinding : null,
    observedPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
  };
}

function filesystemReader(
  fixture: Fixture,
): ArtifactByteReader {
  return {
    async read(ref) {
      return fixture.ctx.validation.artifactStore.read({
        executionScopeKey: fixture.prepared.scope,
        ref,
      });
    },
  };
}

async function validateEnvelope(
  fixture: Fixture,
  envelope: Awaited<
    ReturnType<ValidationService["assembleImplementationReport"]>
  >,
  expectedSource: AssembleImplementationReportInput["source"],
  treeRevision: string,
  opts?: {
    taskKey?: string;
    reportTaskId?: ValidateImplementationReportInput["expectedReportTaskId"];
  },
) {
  const input: ValidateImplementationReportInput = {
    candidate: envelope,
    expectedSource,
    expectedExecutionScopeKey: fixture.prepared.scope,
    expectedTreeRevision: treeRevision as never,
    expectedTaskKey: opts?.taskKey ?? TA009_TASK_KEY,
    expectedReportTaskId: opts?.reportTaskId ?? TA009_REPORT_TASK_ID,
    expectedRequestCorrelationId: fixture.prepared.correlation,
    expectedLogicalImplementationAttempt: envelope.logicalImplementationAttempt,
    expectedAgentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION as never,
  };
  return validateImplementationReport(input, filesystemReader(fixture));
}

function runGit(cwd: string, args: string[]) {
  const result = spawnSync("git", args, {
    cwd,
    encoding: "utf8",
    env: { PATH: process.env.PATH, HOME: process.env.HOME, GIT_TERMINAL_PROMPT: "0" },
  });
  assert.equal(result.status, 0, result.stderr);
  return result.stdout ?? "";
}

describe("identifier grammar separation", () => {
  it("orchestration taskKey accepts canonical lowercase only", () => {
    assert.doesNotThrow(() => assertValidTaskKey("demo-task"));
    assert.doesNotThrow(() => assertValidTaskKey("t009"));
    assert.throws(() => assertValidTaskKey("T009"), DecodeError);
    assert.throws(() => assertValidTaskKey("T096"), DecodeError);
    assert.throws(() => assertValidTaskKey("POLICY-ABC"), DecodeError);
    assert.throws(() => buildWorkflowId("demo-repo", "T009"), DecodeError);
  });

  it("AgentReportTaskId accepts .agent grammar only", () => {
    assert.equal(decodeAgentReportTaskId("T009"), "T009");
    assert.equal(decodeAgentReportTaskId("POLICY-ABC"), "POLICY-ABC");
    assert.throws(() => decodeAgentReportTaskId("demo-task"), DecodeError);
    assert.throws(() => decodeAgentReportTaskId("t009"), DecodeError);
  });
});

describe("TA009→TA006 end-to-end acceptance", () => {
  it("split-identity completed path: taskKey≠reportTaskId → ValidatedImplementationReport", async () => {
    const f = await prepareValidationWorkspace({ withAgentOrchestrationFile: true });
    const validation = service(f, {
      selectGates: selectFixedGates([TYPECHECK_GATE]),
      runProcess: makeFakeProcessRunner({}),
    });
    const out = await validation.runValidation(baseRunValidationInput(f));
    assert.equal(out.kind, "passed");
    if (out.kind !== "passed") return;
    const decodedGates = artifact(f, out.validationResult);
    const trustedLogRef = decodedGates.gates[0]!.log!.ref;
    const source = passedSource(out.validationResult, out.validatedTreeRevision);
    const envelope = await validation.assembleImplementationReport(
      assembleInput(f, 0, source),
    );
    assert.equal(envelope.status, "completed");
    assert.equal(envelope.sourceTaskKey, TA009_TASK_KEY);
    assert.notEqual(envelope.sourceTaskKey, TA009_REPORT_TASK_ID);
    const report = JSON.parse(
      text.decode(
        validation.artifactStore.verify({
          executionScopeKey: f.prepared.scope,
          binding: envelope.report,
        }),
      ),
    ) as {
      task_id: string;
      generated_artifacts: { path: string; action: string }[];
      requirement_mapping: { satisfaction: string }[];
      commands: {
        command: string;
        status: string;
        required: boolean;
        exit_code: number | null;
        output_ref: string | null;
        notes: string;
      }[];
      deviations: { description: string }[];
    };
    assert.equal(report.task_id, TA009_REPORT_TASK_ID);
    assert.ok(report.generated_artifacts.length > 0);
    assert.equal(report.generated_artifacts[0]?.action, "regenerated");
    assert.ok(report.requirement_mapping.some((m) => m.satisfaction === "satisfied"));
    const gateCmd = report.commands.find(
      (c) => c.command === TYPECHECK_GATE.commandIdentity,
    );
    assert.ok(gateCmd);
    assert.equal(gateCmd!.required, true);
    assert.equal(gateCmd!.status, "passed");
    assert.equal(gateCmd!.output_ref, trustedLogRef);
    assert.match(gateCmd!.notes, /previous exit 1/i);
    assert.ok(
      !report.commands.some(
        (c) =>
          c.output_ref === "executor-attempt:typecheck:1" ||
          c.output_ref === "executor-attempt:typecheck:2",
      ),
    );
    assert.ok(report.deviations.length > 0);
    const validated = await validateEnvelope(
      f,
      envelope,
      source,
      out.validatedTreeRevision,
    );
    assert.equal(validated.status, "completed");
    assert.equal(validated.taskKey, TA009_TASK_KEY);
    assert.notEqual(validated.taskKey, "T009");

    await assert.rejects(
      () =>
        validateEnvelope(f, envelope, source, out.validatedTreeRevision, {
          taskKey: "other-task",
        }),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
    await assert.rejects(
      () =>
        validateEnvelope(f, envelope, source, out.validatedTreeRevision, {
          reportTaskId: "T999" as typeof TA009_REPORT_TASK_ID,
        }),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("blocked / validation-blocked_external → ValidatedImplementationReport via real TA006", async () => {
    const f = await prepareValidationWorkspace();
    const blockedDraft = f.ctx.validation.artifactStore.publish({
      executionScopeKey: f.prepared.scope,
      logicalIdentity: "test:blocked-draft",
      bytes: bytes.encode(
        JSON.stringify({
          schemaVersion: "executor-execution-draft/2",
          summary: "blocked draft",
          draftMarkdown: "blocked",
          reportContent: richDraftReportContent({ includeUnsatisfied: true }),
        }),
      ),
    });
    const validation = service(f, {
      runProcess: makeFakeProcessRunner({ spawnErrorIncludes: "git diff --check" }),
      selectGates: selectFixedGates([GIT_DIFF_CHECK_GATE]),
    });
    const out = await validation.runValidation({
      ...baseRunValidationInput(f),
      executionDraft: blockedDraft,
      logicalImplementationAttempt: 1,
    });
    assert.equal(out.kind, "blocked_external");
    if (out.kind !== "blocked_external") return;
    const source: AssembleImplementationReportInput["source"] = {
      kind: "validation",
      validationKind: "blocked_external",
      validationResult: out.validationResult,
      treeRevision: out.measuredTreeRevision,
      externalBlockCodes: out.externalBlockCodes,
    };
    const envelope = await validation.assembleImplementationReport({
      ...assembleInput(f, 1, source),
      executionDraft: blockedDraft,
    });
    assert.equal(envelope.status, "blocked");
    const report = JSON.parse(
      text.decode(
        validation.artifactStore.verify({
          executionScopeKey: f.prepared.scope,
          binding: envelope.report,
        }),
      ),
    ) as { task_id: string; requirement_mapping: { satisfaction: string }[] };
    assert.equal(report.task_id, TA009_REPORT_TASK_ID);
    assert.ok(report.requirement_mapping.some((m) => m.satisfaction === "unsatisfied"));
    const validated = await validateEnvelope(
      f,
      envelope,
      source,
      out.measuredTreeRevision,
    );
    assert.equal(validated.status, "blocked");
    assert.equal(validated.taskKey, TA009_TASK_KEY);
  });

  it("executor-blocked → ValidatedImplementationReport via real TA006", async () => {
    const f = await prepareValidationWorkspace();
    const tree = measureTrustedTreeRevision(f.worktreeAbs);
    const blockerEvidence = f.ctx.validation.artifactStore.publish({
      executionScopeKey: f.prepared.scope,
      logicalIdentity: "test:blocker:e2e",
      bytes: bytes.encode(
        JSON.stringify({
          schemaVersion: "executor-blocker-evidence/1",
          summary: "blocked before validation",
          agentNotes: "missing docker",
          externalBlockCodes: ["environment_unavailable"],
        }),
      ),
    });
    const payload = {
      schemaVersion: "workspace-revision-measurement/1",
      workspaceRef: f.prepared.workspaceRef,
      treeRevision: tree,
      executionScopeKey: f.prepared.scope,
      taskKey: TA009_TASK_KEY,
      requestCorrelationId: f.prepared.correlation,
      logicalImplementationAttempt: 2,
    };
    const measurement = f.ctx.validation.artifactStore.publish({
      executionScopeKey: f.prepared.scope,
      logicalIdentity: "test:measurement:e2e",
      bytes: bytes.encode(JSON.stringify(payload)),
    });
    const source: AssembleImplementationReportInput["source"] = {
      kind: "executor_blocked",
      blockerEvidence,
      externalBlockCodes: ["environment_unavailable"],
      workspaceMeasurement: { measurement, ...payload },
    } as never;
    const envelope = await f.ctx.validation.assembleImplementationReport(
      assembleInput(f, 2, source),
    );
    assert.equal(envelope.status, "blocked");
    const report = JSON.parse(
      text.decode(
        f.ctx.validation.artifactStore.verify({
          executionScopeKey: f.prepared.scope,
          binding: envelope.report,
        }),
      ),
    ) as {
      task_id: string;
      commands: {
        status: string;
        exit_code: number | null;
        output_ref: string | null;
      }[];
    };
    assert.equal(report.task_id, TA009_REPORT_TASK_ID);
    assert.ok(
      report.commands.every(
        (c) => c.status === "not_run" && c.exit_code === null && c.output_ref === null,
      ),
    );
    const validated = await validateEnvelope(f, envelope, source, tree);
    assert.equal(validated.status, "blocked");
    assert.equal(validated.source.kind, "executor_blocked");
    assert.equal(validated.taskKey, TA009_TASK_KEY);
  });
});

describe("TA009 nested gate-log evidence graph", () => {
  it("runValidation cache reuse detects nested gate-log tamper (outer unchanged)", async () => {
    const f = await prepareValidationWorkspace();
    const input = baseRunValidationInput(f);
    const out = await f.ctx.validation.runValidation(input);
    assert.equal(out.kind, "passed");
    if (out.kind !== "passed") return;
    const gateLog = artifact(f, out.validationResult).gates[0]!.log!;
    const outerBytesBefore = f.ctx.validation.artifactStore.verify({
      executionScopeKey: f.prepared.scope,
      binding: out.validationResult,
    });
    tamperArtifact(f, gateLog);
    // Outer validationResult bytes/digest remain unchanged.
    assert.deepEqual(
      f.ctx.validation.artifactStore.verify({
        executionScopeKey: f.prepared.scope,
        binding: out.validationResult,
      }),
      outerBytesBefore,
    );
    await assert.rejects(
      () => f.ctx.validation.runValidation(input),
      boundary("artifact_digest_mismatch"),
    );
  });

  it("assembleImplementationReport detects nested gate-log tamper (outer unchanged)", async () => {
    const f = await prepareValidationWorkspace();
    const out = await f.ctx.validation.runValidation(baseRunValidationInput(f));
    assert.equal(out.kind, "passed");
    if (out.kind !== "passed") return;
    const gateLog = artifact(f, out.validationResult).gates[0]!.log!;
    const outerBytesBefore = f.ctx.validation.artifactStore.verify({
      executionScopeKey: f.prepared.scope,
      binding: out.validationResult,
    });
    tamperArtifact(f, gateLog);
    assert.deepEqual(
      f.ctx.validation.artifactStore.verify({
        executionScopeKey: f.prepared.scope,
        binding: out.validationResult,
      }),
      outerBytesBefore,
    );
    await assert.rejects(
      () =>
        f.ctx.validation.assembleImplementationReport(
          assembleInput(
            f,
            0,
            passedSource(out.validationResult, out.validatedTreeRevision),
          ),
        ),
      boundary("artifact_digest_mismatch"),
    );
  });

  it("logMeta stream metadata corruption fails closed", async () => {
    const f = await prepareValidationWorkspace();
    const out = await f.ctx.validation.runValidation(baseRunValidationInput(f));
    assert.equal(out.kind, "passed");
    if (out.kind !== "passed") return;
    const decoded = artifact(f, out.validationResult);
    const gate = decoded.gates[0]!;
    assert.ok(gate.logMeta);
    // Corrupt outer logMeta lengths while leaving nested log bytes/digest intact.
    gate.logMeta = {
      ...gate.logMeta!,
      capturedByteLength: gate.logMeta!.capturedByteLength + 99,
    };
    const tampered = f.ctx.validation.artifactStore.publish({
      executionScopeKey: f.prepared.scope,
      logicalIdentity: "test:corrupt-logmeta",
      bytes: bytes.encode(JSON.stringify(decoded)),
    });
    assert.throws(
      () =>
        verifyTrustedValidationResultEvidence({
          artifactStore: f.ctx.validation.artifactStore,
          executionScopeKey: f.prepared.scope,
          validationResult: tampered,
          label: "corrupt-logmeta",
        }),
      boundary(),
    );
  });
});

describe("TA009 porcelain-z rename/copy + live Git family selection", () => {
  it("parser keeps source and destination; malformed fails closed", () => {
    const rename =
      "R  agent-orchestration/src/a.ts\0old/a\0" +
      "R  .agent/policies/x.md\0old/b\0" +
      "R  elsewhere/a.ts\0agent-orchestration/src/a.ts\0";
    const parsed = parseChangedPathsFromPorcelainZ(rename);
    assert.equal(parsed.malformed, undefined);
    assert.ok(parsed.paths.includes("old/a"));
    assert.ok(parsed.paths.includes("agent-orchestration/src/a.ts"));
    assert.ok(parsed.paths.includes("old/b"));
    assert.ok(parsed.paths.includes(".agent/policies/x.md"));
    assert.ok(parsed.paths.includes("elsewhere/a.ts"));
    const truncated = parseChangedPathsFromPorcelainZ("R  dest-only\0");
    assert.equal(truncated.malformed, true);
    assert.deepEqual(truncated.paths, []);
  });

  it("real Git rename into/out of families selects gates", () => {
    const tmp = fs.mkdtempSync(path.join(fs.realpathSync("/tmp"), "ta009-rename-"));
    try {
      runGit(tmp, ["init"]);
      runGit(tmp, ["config", "user.email", "t@example.com"]);
      runGit(tmp, ["config", "user.name", "t"]);
      fs.mkdirSync(path.join(tmp, "old"), { recursive: true });
      fs.writeFileSync(path.join(tmp, "old", "a"), "a\n");
      fs.writeFileSync(path.join(tmp, "old", "b"), "b\n");
      fs.mkdirSync(path.join(tmp, "agent-orchestration", "src"), { recursive: true });
      fs.writeFileSync(path.join(tmp, "agent-orchestration", "src", "keep.ts"), "k\n");
      runGit(tmp, ["add", "."]);
      runGit(tmp, ["commit", "-m", "init"]);

      fs.mkdirSync(path.join(tmp, ".agent", "policies"), { recursive: true });
      runGit(tmp, ["mv", "old/a", "agent-orchestration/src/a.ts"]);
      let porcelain = runGit(tmp, ["status", "-z", "--porcelain"]);
      let paths = parseChangedPathsFromPorcelainZ(porcelain).paths;
      let selection = selectRequiredGates({ repositoryKey: "lewo", changedPaths: paths, taskNamedCommands: [] });
      assert.ok(selection.gates.some((g) => g.id === "ao-typecheck"));

      runGit(tmp, ["reset", "--hard", "HEAD"]);
      runGit(tmp, ["mv", "old/b", ".agent/policies/x.md"]);
      porcelain = runGit(tmp, ["status", "-z", "--porcelain"]);
      paths = parseChangedPathsFromPorcelainZ(porcelain).paths;
      selection = selectRequiredGates({ repositoryKey: "lewo", changedPaths: paths, taskNamedCommands: [] });
      assert.ok(selection.gates.some((g) => g.id === "verify-agent-policies"));

      runGit(tmp, ["reset", "--hard", "HEAD"]);
      fs.mkdirSync(path.join(tmp, "elsewhere"), { recursive: true });
      runGit(tmp, [
        "mv",
        "agent-orchestration/src/keep.ts",
        "elsewhere/a.ts",
      ]);
      porcelain = runGit(tmp, ["status", "-z", "--porcelain"]);
      paths = parseChangedPathsFromPorcelainZ(porcelain).paths;
      selection = selectRequiredGates({ repositoryKey: "lewo", changedPaths: paths, taskNamedCommands: [] });
      assert.ok(selection.gates.some((g) => g.id === "ao-typecheck"));
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });
});

describe("TA009 exit 127 and path traversal", () => {
  it("successfully spawned fake gate exits 127 → failed_domain", async () => {
    const f = await prepareValidationWorkspace();
    const out = await service(f, {
      selectGates: selectFixedGates([GIT_DIFF_CHECK_GATE]),
      runProcess: async (o) =>
        runAgentProcess({
          ...o,
          invocation: {
            ...o.invocation,
            executable: process.execPath,
            args: [fakeGate()],
            env: { ...o.invocation.env, FAKE_GATE_MODE: "exit_127" },
          },
        }),
    }).runValidation(baseRunValidationInput(f));
    assert.equal(out.kind, "failed_domain");
  });

  it("spawn_error remains blocked_external(environment_unavailable)", async () => {
    const f = await prepareValidationWorkspace();
    const out = await service(f, {
      runProcess: makeFakeProcessRunner({ spawnErrorIncludes: "git diff --check" }),
      selectGates: selectFixedGates([GIT_DIFF_CHECK_GATE]),
    }).runValidation(baseRunValidationInput(f));
    assert.equal(out.kind, "blocked_external");
    if (out.kind === "blocked_external") {
      assert.deepEqual(out.externalBlockCodes, ["environment_unavailable"]);
    }
  });

  it("rejects traversal and symlink-escape command identities", () => {
    for (const identity of [
      "python3 scripts/../../outside/evil.py",
      "bash scripts/../evil.sh",
      "npm --prefix .. run test",
      "npm --prefix foo/../bar run test",
    ]) {
      const resolved = resolveRequiredCommandIdentity(identity);
      assert.equal(resolved.kind, "unresolved", identity);
    }
    assert.equal(isSafeRepoRelativePath("scripts/verify-agent-policies.py", { requireScriptsPrefix: true }), true);
    assert.equal(isSafeRepoRelativePath("scripts/../../outside/evil.py"), false);
    assert.equal(isSafeRepoRelativePath("..", { singleSegment: true }), false);

    const base = fs.mkdtempSync(path.join(fs.realpathSync("/tmp"), "ta009-symlink-"));
    const worktree = path.join(base, "worktree");
    const outside = path.join(base, "outside");
    try {
      fs.mkdirSync(path.join(worktree, "scripts"), { recursive: true });
      fs.mkdirSync(outside, { recursive: true });
      fs.writeFileSync(path.join(outside, "evil.py"), "print(1)\n");
      fs.symlinkSync(path.join(outside, "evil.py"), path.join(worktree, "scripts", "evil.py"));
      // Grammar accepts scripts/evil.py segments, but worktree containment must fail closed.
      assert.throws(
        () =>
          assertGatePathsContainedInWorktree({
            gate: {
              id: "evil",
              argv: ["python3", "scripts/evil.py"],
              commandIdentity: "python3 scripts/evil.py",
              required: true,
              selectionReason: "test",
            },
            worktreeAbs: worktree,
          }),
        boundary(),
      );
    } finally {
      fs.rmSync(base, { recursive: true, force: true });
    }
  });
});

describe("TA008 structured outcome → TA009 → TA006", () => {
  it("hostile fake required:false/output_ref cannot enter trusted command evidence", async () => {
    const ctx = makeValidationService();
    const prepared = prepareOwnedWorkspace({
      workspaceService: ctx.workspaceService,
      headCommit: ctx.headCommit,
    });
    const executor = new ExecutorService({
      modelInvocationProvenanceMode: "test_harness_exempt",
      config: makeExecutorConfig({
        layout: ctx.layout,
        repositoryRoot: ctx.repoRoot,
        backend: "codex",
      }),
      agentExecutor: new FakeNodeAgentExecutor({
        backend: "codex",
        mode: "structured_draft",
      }),
      parentEnv: { PATH: process.env.PATH, HOME: process.env.HOME },
    });
    const executed = await executor.runExecutor({
      workspaceRef: prepared.workspaceRef,
      executionScopeKey: prepared.scope,
      taskKey: TA009_TASK_KEY,
      requestCorrelationId: prepared.correlation,
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
      agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION as never,
    });
    assert.equal(executed.kind, "draft_ready");
    if (executed.kind !== "draft_ready") return;
    const draft = decodeExecutionDraftBytes(
      ctx.validation.artifactStore.verify({
        executionScopeKey: prepared.scope,
        binding: executed.executionDraft,
      }),
    );
    assert.equal(draft.schemaVersion, "executor-execution-draft/2");
    assert.ok(draft.reportContent.commandsAttempted.some((c) => c.status === "failed"));
    // Stripped — hostile required/output_ref must not survive decode as authority.
    assert.ok(
      draft.reportContent.commandsAttempted.every(
        (c) => !("required" in c) && !("output_ref" in c),
      ),
    );

    const validation = new ValidationService({
      config: ctx.config,
      parentEnv: { PATH: process.env.PATH, HOME: process.env.HOME },
      selectGates: selectFixedGates([TYPECHECK_GATE]),
      runProcess: makeFakeProcessRunner({}),
    });
    const stage = await validation.runValidation({
      workspaceRef: prepared.workspaceRef,
      executionScopeKey: prepared.scope,
      taskKey: TA009_TASK_KEY,
      requestCorrelationId: prepared.correlation,
      logicalImplementationAttempt: 0,
      executionDraft: executed.executionDraft,
      workspaceChange: executed.workspaceChange,
      taskNamedCommands: [],
    });
    assert.equal(stage.kind, "passed");
    if (stage.kind !== "passed") return;
    const trustedLogRef = decodeValidationResultArtifactV1(
      JSON.parse(
        text.decode(
          validation.artifactStore.verify({
            executionScopeKey: prepared.scope,
            binding: stage.validationResult,
          }),
        ),
      ),
    ).gates[0]!.log!.ref;
    const source = passedSource(stage.validationResult, stage.validatedTreeRevision);
    const envelope = await validation.assembleImplementationReport({
      executionScopeKey: prepared.scope,
      taskKey: TA009_TASK_KEY,
      reportTaskId: TA009_REPORT_TASK_ID,
      requestCorrelationId: prepared.correlation,
      logicalImplementationAttempt: 0,
      source,
      executionDraft: executed.executionDraft,
      workspaceChange: executed.workspaceChange,
      observedPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
    });
    const report = JSON.parse(
      text.decode(
        validation.artifactStore.verify({
          executionScopeKey: prepared.scope,
          binding: envelope.report,
        }),
      ),
    ) as {
      task_id: string;
      commands: {
        command: string;
        status: string;
        required: boolean;
        output_ref: string | null;
        notes: string;
      }[];
      deviations: { description: string }[];
    };
    assert.equal(report.task_id, TA009_REPORT_TASK_ID);
    const gateCmd = report.commands.find(
      (c) => c.command === TYPECHECK_GATE.commandIdentity,
    );
    assert.ok(gateCmd);
    assert.equal(gateCmd!.required, true);
    assert.equal(gateCmd!.status, "passed");
    assert.equal(gateCmd!.output_ref, trustedLogRef);
    assert.match(gateCmd!.notes, /previous exit 1/i);
    assert.ok(
      !report.commands.some((c) =>
        String(c.output_ref ?? "").startsWith("executor-attempt:"),
      ),
    );
    assert.ok(
      !report.commands.some((c) => c.command.includes("fake-unknown-command")),
    );
    assert.ok(
      report.deviations.some((d) =>
        d.description.includes("fake-unknown-command"),
      ),
    );

    const validated = await validateImplementationReport(
      {
        candidate: envelope,
        expectedSource: source,
        expectedExecutionScopeKey: prepared.scope,
        expectedTreeRevision: stage.validatedTreeRevision,
        expectedTaskKey: TA009_TASK_KEY,
        expectedReportTaskId: TA009_REPORT_TASK_ID,
        expectedRequestCorrelationId: prepared.correlation,
        expectedLogicalImplementationAttempt: 0,
        expectedAgentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION as never,
      },
      {
        async read(ref) {
          return validation.artifactStore.read({
            executionScopeKey: prepared.scope,
            ref,
          });
        },
      },
    );
    assert.equal(validated.status, "completed");
    assert.equal(validated.taskKey, TA009_TASK_KEY);
  });
});

describe("TA009 assemble cache exact source equality", () => {
  it("each cached source field mutation fails closed with orchestration_invariant_failed", async () => {
    const f = await prepareValidationWorkspace();
    const out = await f.ctx.validation.runValidation(baseRunValidationInput(f));
    assert.equal(out.kind, "passed");
    if (out.kind !== "passed") return;
    const input = assembleInput(
      f,
      0,
      passedSource(out.validationResult, out.validatedTreeRevision),
    );
    const envelope = await f.ctx.validation.assembleImplementationReport(input);
    const key = assembleActivityKey({
      executionScopeKey: f.prepared.scope,
      logicalImplementationAttempt: 0,
    });

    const mutations: Array<(output: Record<string, unknown>) => void> = [
      (output) => {
        const source = output.source as Record<string, unknown>;
        source.treeRevision = "f".repeat(40);
      },
      (output) => {
        const source = output.source as Record<string, unknown>;
        source.validationKind = "blocked_external";
        source.externalBlockCodes = ["environment_unavailable"];
      },
      (output) => {
        const source = output.source as Record<string, unknown>;
        source.validationResult = {
          ...(source.validationResult as object),
          digest: brandArtifactDigest(`sha256:${"d".repeat(64)}`),
        };
      },
    ];
    for (const mutate of mutations) {
      corruptCache(f, key, (record) => {
        const cloned = structuredClone(record) as Record<string, unknown>;
        const output = structuredClone(envelope) as unknown as Record<string, unknown>;
        mutate(output);
        cloned.output = output;
        return cloned;
      });
      await assert.rejects(
        () => f.ctx.validation.assembleImplementationReport(input),
        boundary("orchestration_invariant_failed"),
      );
      // Restore a good cache for the next mutation by reassembling fresh attempt.
      break;
    }

    // Field-at-a-time with fresh assemble each mutation (avoid broken cache chaining).
    for (const [index, mutate] of mutations.entries()) {
      const attempt = 10 + index;
      const attemptInput = { ...input, logicalImplementationAttempt: attempt };
      const good = await f.ctx.validation.assembleImplementationReport(attemptInput);
      const attemptKey = assembleActivityKey({
        executionScopeKey: f.prepared.scope,
        logicalImplementationAttempt: attempt,
      });
      corruptCache(f, attemptKey, (record) => {
        const cloned = structuredClone(record) as Record<string, unknown>;
        const output = structuredClone(good) as unknown as Record<string, unknown>;
        mutate(output);
        cloned.output = output;
        return cloned;
      });
      await assert.rejects(
        () => f.ctx.validation.assembleImplementationReport(attemptInput),
        boundary("orchestration_invariant_failed"),
      );
    }
  });
});

describe("TA009 validation worktree mutation invariant", () => {
  it("gate writes/modifies an implementation file and exits 0 → cannot return passed", async () => {
    const f = await prepareValidationWorkspace();
    const out = await service(f, {
      selectGates: selectFixedGates([GIT_DIFF_CHECK_GATE]),
      runProcess: async (o) =>
        runAgentProcess({
          ...o,
          invocation: {
            ...o.invocation,
            executable: process.execPath,
            args: [fakeGate()],
            env: {
              ...o.invocation.env,
              FAKE_GATE_MODE: "mutate_worktree",
              FAKE_GATE_MUTATE_PATH: "note.txt",
            },
          },
        }),
    }).runValidation(baseRunValidationInput(f));
    assert.notEqual(out.kind, "passed");
    assert.notEqual(out.kind, "blocked_external");
    assert.equal(out.kind, "failed_technical");
  });
});

describe("TA009 draft schema alignment", () => {
  it("rejects incompatible generated_artifacts path+description shape", () => {
    assert.throws(
      () =>
        decodeExecutionDraftBytes(
          bytes.encode(
            JSON.stringify({
              schemaVersion: "executor-execution-draft/2",
              summary: "x",
              draftMarkdown: "x",
              reportContent: {
                ...richDraftReportContent(),
                generatedArtifacts: [
                  { path: "x.ts", description: "bad shape" },
                ],
              },
            }),
          ),
        ),
      /description|action/,
    );
  });
});
