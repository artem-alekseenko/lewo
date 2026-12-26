import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { CancelledFailure } from "@temporalio/activity";
import { MockActivityEnvironment } from "@temporalio/testing";
import {
  canonicalizeRunExecutorInput,
  digestRunExecutorInput,
} from "../src/canonical/activity-input.js";
import { SUPPORTED_AGENT_POLICY_VERSION } from "../src/contracts/enums.js";
import type { RunExecutorInput } from "../src/contracts/executor.js";
import { decodeExecutionStageResult } from "../src/decode/stages.js";
import { loadExecutorRuntimeConfig } from "../src/executor/config.js";
import { createExecutorActivities } from "../src/executor/activities.js";
import { EMPTY_DRAFT_REPORT_CONTENT } from "../src/executor/draft-report-content.js";
import { ExecutorAttemptInterruptedError } from "../src/executor/attempt-journal.js";
import { buildExecutorInstruction } from "../src/executor/instruction.js";
import {
  assertReservedOutcomeAbsent,
  decodeAgentOutcome,
  executorOutcomeLeafName,
  listReservedOutcomeLeaves,
} from "../src/executor/outcome.js";
import { createAgentExecutor } from "../src/executor/providers/index.js";
import { buildChildEnvironment } from "../src/executor/providers/types.js";
import {
  ExecutorProcessTimeoutError,
  runAgentProcess,
} from "../src/executor/process.js";
import { ExecutorService } from "../src/executor/service.js";
import { readExecutorProviderProcessDiagnostic } from "../src/executor/process-failure-diagnostic.js";
import { DecodeError } from "../src/decode/errors.js";
import {
  decodeExecutionDraftBytes,
  decodeExecutorDraftReportContent,
} from "../src/decode/executor-draft.js";
import { executorActivityKey } from "../src/pure/activity-keys.js";
import { makeTempStorageRoot } from "../src/storage/atomic-file.js";
import { OrchestrationBoundaryError } from "../src/storage/errors.js";
import {
  assertExecutorWorkerIsActivityOnly,
  buildExecutorWorkerOptions,
} from "../src/workers/executor-worker-options.js";
import {
  assertOrchestrationWorkerIsWorkflowOnly,
  buildOrchestrationWorkerOptions,
} from "../src/workers/orchestration-worker-options.js";
import {
  assertWorkspaceWorkerIsActivityOnly,
  buildWorkspaceWorkerOptions,
} from "../src/workers/workspace-worker-options.js";
import { createPlanActivities } from "../src/plan/activities.js";
import { createWorkspaceActivities } from "../src/workspace/activities.js";
import {
  measureAndArchiveWorktreeTree,
  measureTrustedTreeRevision,
} from "../src/workspace/git-workspace.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";
import {
  FakeNodeAgentExecutor,
  makeExecutorConfig,
  makeExecutorService,
  newCorrelationId,
  prepareOwnedWorkspace,
  scopeFor,
  TA008_NAMESPACE,
  TA008_REPO_KEY,
  TA008_TASK_KEY,
} from "./helpers/ta008-fixtures.js";
import { makeGitRepo, makeWorkspaceService } from "./helpers/ta007-fixtures.js";
import { makeDevCapabilityLayout } from "./helpers/ta013-capabilities.js";
import { MODEL_PROCESS_MAX_TIMEOUT_MS } from "../src/pure/model-activity-timeouts.js";

function processAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

function readPidFile(filePath: string): number {
  const raw = fs.readFileSync(filePath, "utf8").trim();
  const pid = Number(raw);
  assert.ok(Number.isInteger(pid) && pid > 0, `invalid pid file ${filePath}`);
  return pid;
}

function artifactText(
  executor: ExecutorService,
  scope: ReturnType<typeof scopeFor>,
  binding: Parameters<
    ExecutorService["artifactStore"]["verify"]
  >[0]["binding"],
): string {
  return new TextDecoder().decode(
    executor.artifactStore.verify({
      executionScopeKey: scope,
      binding,
    }),
  );
}

function ownedWorktreeAbs(
  ctx: ReturnType<typeof makeExecutorService>,
  prepared: ReturnType<typeof prepareOwnedWorkspace>,
): string {
  return ctx.workspaceService.workspaceRegistry.resolve({
    workspaceRef: prepared.workspaceRef,
    executionScopeKey: prepared.scope,
  }).absPath;
}

function baseInput(
  prepared: ReturnType<typeof prepareOwnedWorkspace>,
): RunExecutorInput {
  return {
    workspaceRef: prepared.workspaceRef,
    executionScopeKey: prepared.scope,
    taskKey: TA008_TASK_KEY,
    requestCorrelationId: prepared.correlation,
    logicalImplementationAttempt: 0,
    renderAttempt: 0,
    agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
  };
}

describe("TA008 executor config + provider invocation", () => {
  it("closed codex|cursor backend selection", () => {
    const { repoRoot } = makeGitRepo();
    const storageRoot = makeTempStorageRoot("lewo-ta008-cfg-");
    for (const backend of ["codex", "cursor"] as const) {
      const cfg = loadExecutorRuntimeConfig({
        LEWO_STORAGE_ROOT: storageRoot,
        LEWO_REPOSITORY_KEY: TA008_REPO_KEY,
        LEWO_REPOSITORY_ROOT: repoRoot,
        LEWO_EXECUTOR_BACKEND: backend,
      });
      assert.equal(cfg.backend, backend);
      assert.equal(createAgentExecutor(backend).backend, backend);
    }
  });

  it("invalid backend/config fails closed", () => {
    const { repoRoot } = makeGitRepo();
    const storageRoot = makeTempStorageRoot("lewo-ta008-bad-");
    assert.throws(
      () =>
        loadExecutorRuntimeConfig({
          LEWO_STORAGE_ROOT: storageRoot,
          LEWO_REPOSITORY_KEY: TA008_REPO_KEY,
          LEWO_REPOSITORY_ROOT: repoRoot,
          LEWO_EXECUTOR_BACKEND: "gemini",
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
    assert.throws(
      () =>
        loadExecutorRuntimeConfig({
          LEWO_STORAGE_ROOT: storageRoot,
          LEWO_REPOSITORY_KEY: TA008_REPO_KEY,
          LEWO_REPOSITORY_ROOT: repoRoot,
          // missing backend
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("rejects a process deadline outside the Temporal model Activity envelope", () => {
    const { repoRoot } = makeGitRepo();
    const storageRoot = makeTempStorageRoot("lewo-ta008-timeout-");
    assert.throws(
      () =>
        loadExecutorRuntimeConfig({
          LEWO_STORAGE_ROOT: storageRoot,
          LEWO_REPOSITORY_KEY: TA008_REPO_KEY,
          LEWO_REPOSITORY_ROOT: repoRoot,
          LEWO_EXECUTOR_BACKEND: "cursor",
          LEWO_EXECUTOR_TIMEOUT_MS: String(MODEL_PROCESS_MAX_TIMEOUT_MS + 1),
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
  });

  it("provider command/args constructed without shell execution", () => {
    const { repoRoot } = makeGitRepo();
    const workspace = "/tmp/owned-worktree";
    const instruction = "implement demo-task only";
    const layout = makeDevCapabilityLayout();
    const baseConfig = makeExecutorConfig({
      layout,
      repositoryRoot: repoRoot,
      processTimeoutMs: 1000,
      maxStdoutBytes: 1000,
      maxStderrBytes: 1000,
    });
    const codex = createAgentExecutor("codex").buildInvocation({
      workspaceAbsPath: workspace,
      instruction,
      config: {
        ...baseConfig,
        backend: "codex",
        codexModel: "gpt-test",
      },
      parentEnv: { PATH: "/usr/bin", HOME: "/home/test" },
    });
    assert.equal(codex.executable, "codex");
    assert.deepEqual(codex.args.slice(0, 7), [
      "exec",
      "--json",
      "--color",
      "never",
      "--sandbox",
      "workspace-write",
      "-m",
    ]);
    assert.ok(codex.args.includes("-C"));
    assert.ok(codex.args.includes("--"));
    assert.equal(codex.args[codex.args.length - 1], instruction);
    assert.equal(codex.cwd, workspace);
    assert.equal(codex.env.CI, "1");
    assert.equal(codex.env.AWS_SECRET_ACCESS_KEY, undefined);

    const cursor = createAgentExecutor("cursor").buildInvocation({
      workspaceAbsPath: workspace,
      instruction,
      config: {
        ...baseConfig,
        backend: "cursor",
        cursorModel: "sonnet-test",
      },
      parentEnv: { PATH: "/usr/bin" },
    });
    assert.equal(cursor.executable, "agent");
    assert.ok(cursor.args.includes("--print"));
    assert.deepEqual(
      cursor.args.slice(cursor.args.indexOf("--output-format"), cursor.args.indexOf("--output-format") + 2),
      ["--output-format", "json"],
    );
    assert.ok(cursor.args.includes("--trust"));
    assert.ok(cursor.args.includes("--force"));
    assert.ok(cursor.args.includes("--workspace"));
    assert.equal(cursor.args[cursor.args.length - 1], instruction);
    const grok = createAgentExecutor("cursor").buildInvocation({
      workspaceAbsPath: workspace,
      instruction,
      config: { ...baseConfig, backend: "cursor", cursorCliProtocol: "grok",
        cursorInvocationModel: "gpt-6.2-sol", reasoningEffort: "high" },
      parentEnv: { PATH: "/usr/bin" },
    });
    assert.deepEqual(grok.args.slice(0, 4), ["--single", instruction, "--output-format", "json"]);
    assert.equal(grok.args[grok.args.indexOf("--model") + 1], "gpt-6.2-sol");
    assert.equal(grok.args[grok.args.indexOf("--reasoning-effort") + 1], "high");
    assert.ok(grok.args.includes("--no-subagents"));
    assert.throws(() => createAgentExecutor("cursor").buildInvocation({
      workspaceAbsPath: workspace, instruction,
      config: { ...baseConfig, backend: "cursor", cursorCliProtocol: "grok" }, parentEnv: {},
    }), /requires a pinned model and effort/);
  });
});

describe("TA008 production executor-agent-outcome/2 instruction seam", () => {
  function sampleInput(
    prepared: ReturnType<typeof prepareOwnedWorkspace>,
  ): RunExecutorInput {
    return baseInput(prepared);
  }

  it("buildExecutorInstruction requests v2 structured reportContent", () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    const instruction = buildExecutorInstruction(sampleInput(prepared));
    assert.match(instruction, /executor-agent-outcome\/2/);
    assert.match(instruction, /reportContent/);
    assert.match(instruction, /executor-draft-report-content\/1/);
    assert.match(instruction, /commandsAttempted/);
    assert.match(instruction, /"exit_code"/);
    assert.match(instruction, /untrusted descriptive material/i);
    // Must not teach agents to emit trusted identity / evidence authority.
    assert.doesNotMatch(
      instruction,
      /"TreeRevision"\s*:/,
    );
    assert.doesNotMatch(instruction, /"ExecutionScopeKey"\s*:/);
    assert.doesNotMatch(instruction, /"ArtifactBinding"\s*:/);
    // commandsAttempted examples must not teach required/output_ref (those may
    // appear on requirementMapping.required in the canonical populated example).
    assert.doesNotMatch(
      instruction,
      /"status": "passed"[^]*?"required"\s*:/,
    );
    assert.doesNotMatch(
      instruction,
      /"status": "failed"[^]*?"output_ref"\s*:/,
    );
    assert.match(
      instruction,
      /Do NOT emit commandsAttempted\.required or commandsAttempted\.output_ref/,
    );
    assert.match(
      instruction,
      /status "passed" → exit_code MUST be 0/,
    );
    assert.match(
      instruction,
      /status "failed" → exit_code MUST be the actual non-zero integer/,
    );
    assert.match(
      instruction,
      /status "not_run" → exit_code MUST be null/,
    );
    assert.match(instruction, /"status": "passed"/);
    assert.match(instruction, /"status": "failed"/);
    assert.match(instruction, /"status": "not_run"/);
    assert.match(instruction, /"exit_code": null/);
  });

  it("commandsAttempted status ↔ exit_code semantic invariants", () => {
    const baseContent = {
      schemaVersion: "executor-draft-report-content/1" as const,
      initialGitObservation: null,
      requirementMapping: [],
      implementationNotes: "",
      generatedArtifacts: [],
      deviations: [],
    };
    const decode = (commandsAttempted: unknown[]) =>
      decodeExecutorDraftReportContent({
        ...baseContent,
        commandsAttempted,
      });

    assert.doesNotThrow(() =>
      decode([
        {
          command: "ok",
          status: "passed",
          exit_code: 0,
          notes: "n",
        },
      ]),
    );
    assert.throws(
      () =>
        decode([
          {
            command: "ok",
            status: "passed",
            exit_code: 1,
            notes: "n",
          },
        ]),
      DecodeError,
    );
    assert.doesNotThrow(() =>
      decode([
        {
          command: "fail",
          status: "failed",
          exit_code: 1,
          notes: "n",
        },
      ]),
    );
    assert.doesNotThrow(() =>
      decode([
        {
          command: "fail-unknown",
          status: "failed",
          exit_code: null,
          notes: "no numeric exit",
        },
      ]),
    );
    assert.throws(
      () =>
        decode([
          {
            command: "fail",
            status: "failed",
            exit_code: 0,
            notes: "n",
          },
        ]),
      DecodeError,
    );
    assert.doesNotThrow(() =>
      decode([
        {
          command: "skip",
          status: "not_run",
          exit_code: null,
          notes: "n",
        },
      ]),
    );
    assert.throws(
      () =>
        decode([
          {
            command: "skip",
            status: "not_run",
            exit_code: 1,
            notes: "n",
          },
        ]),
      DecodeError,
    );
  });

  it("v2 draft_ready without reportContent is rejected", () => {
    assert.throws(
      () =>
        decodeAgentOutcome({
          schemaVersion: "executor-agent-outcome/2",
          outcome: "draft_ready",
          summary: "missing structured content",
          draftMarkdown: "# draft\n",
          externalBlockCodes: [],
        }),
      (err: unknown) =>
        err instanceof DecodeError && /reportContent/.test(err.message),
    );
  });

  it("v2 draft_ready with valid reportContent is accepted", () => {
    const decoded = decodeAgentOutcome({
      schemaVersion: "executor-agent-outcome/2",
      outcome: "draft_ready",
      summary: "ok",
      draftMarkdown: "# draft\n",
      externalBlockCodes: [],
      reportContent: {
        ...EMPTY_DRAFT_REPORT_CONTENT,
        implementationNotes: "structured notes",
        commandsAttempted: [
          {
            command: "git diff --check",
            status: "passed",
            exit_code: 0,
            notes: "ok",
          },
        ],
      },
    });
    assert.equal(decoded.outcome, "draft_ready");
    if (decoded.outcome !== "draft_ready") return;
    assert.equal(decoded.reportContent.implementationNotes, "structured notes");
    assert.equal(decoded.reportContent.commandsAttempted.length, 1);
    assert.ok(!("required" in decoded.reportContent.commandsAttempted[0]!));
    assert.ok(!("output_ref" in decoded.reportContent.commandsAttempted[0]!));
  });

  it("draft_ready without reportContent and schema version 1 are rejected", () => {
    const outcome = {
      outcome: "draft_ready",
      summary: "incomplete",
      draftMarkdown: "# incomplete\n",
      externalBlockCodes: [],
    };
    for (const schemaVersion of [
      "executor-agent-outcome/1",
      "executor-agent-outcome/2",
    ]) {
      assert.throws(
        () => decodeAgentOutcome({ schemaVersion, ...outcome }),
        DecodeError,
      );
    }
  });

  it("blocked executor outcome remains valid without reportContent", () => {
    const decoded = decodeAgentOutcome({
      schemaVersion: "executor-agent-outcome/2",
      outcome: "blocked",
      summary: "missing docker",
      draftMarkdown: "",
      externalBlockCodes: ["environment_unavailable"],
    });
    assert.equal(decoded.outcome, "blocked");
    if (decoded.outcome !== "blocked") return;
    assert.deepEqual(decoded.externalBlockCodes, ["environment_unavailable"]);
  });

  it("production instruction text is exercised before fake structured outcome is consumed", async () => {
    const ctx = makeExecutorService({ mode: "structured_draft" });
    const prepared = prepareOwnedWorkspace(ctx);
    const input = sampleInput(prepared);
    const instruction = buildExecutorInstruction(input);
    assert.match(instruction, /executor-agent-outcome\/2/);
    assert.match(instruction, /reportContent/);
    assert.match(instruction, /executor-draft-report-content\/1/);

    // Real Codex/Cursor path places this instruction as the final argv element.
    const codexInvocation = createAgentExecutor("codex").buildInvocation({
      workspaceAbsPath: "/tmp/owned-worktree",
      instruction,
      config: {
        ...ctx.config,
        backend: "codex",
        codexModel: "gpt-test",
        cursorModel: undefined,
      },
      parentEnv: { PATH: "/usr/bin", HOME: "/home/test" },
    });
    assert.equal(codexInvocation.args[codexInvocation.args.length - 1], instruction);

    const result = await ctx.executor.runExecutor(input);
    assert.equal(result.kind, "draft_ready");
    if (result.kind !== "draft_ready") return;
    const draft = decodeExecutionDraftBytes(
      ctx.executor.artifactStore.verify({
        executionScopeKey: prepared.scope,
        binding: result.executionDraft,
      }),
    );
    assert.equal(draft.schemaVersion, "executor-execution-draft/2");
    assert.ok(draft.reportContent.requirementMapping.length > 0);
    assert.ok(draft.reportContent.commandsAttempted.some((c) => c.status === "failed"));
    assert.ok(draft.reportContent.generatedArtifacts.length > 0);
    assert.ok(draft.reportContent.deviations.length > 0);
  });
});

describe("TA008 runExecutor workspace + result", () => {
  it("exact WorkspaceRef resolves to TA007 owned worktree", async () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    const owned = ctx.workspaceService.workspaceRegistry.resolve({
      workspaceRef: prepared.workspaceRef,
      executionScopeKey: prepared.scope,
    });
    const result = await ctx.executor.runExecutor(baseInput(prepared));
    assert.equal(result.kind, "draft_ready");
    assert.ok(
      fs.existsSync(path.join(owned.absPath, "executor-touched.txt")),
    );
  });

  it("wrong/cross-scope WorkspaceRef rejected before process invocation", async () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const preparedA = prepareOwnedWorkspace(ctx);
    const preparedB = prepareOwnedWorkspace({
      workspaceService: ctx.workspaceService,
      headCommit: ctx.headCommit,
    });
    let spawns = 0;
    const executor = new ExecutorService({
      modelInvocationProvenanceMode: "test_harness_exempt",
      config: ctx.config,
      agentExecutor: new FakeNodeAgentExecutor({ backend: "codex" }),
      runProcess: async (options) => {
        spawns += 1;
        return runAgentProcess(options);
      },
    });
    await assert.rejects(
      () =>
        executor.runExecutor({
          ...baseInput(preparedA),
          workspaceRef: preparedB.workspaceRef,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
    assert.equal(spawns, 0);
  });

  it("one child invocation per physical attempt", async () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    let spawns = 0;
    const executor = new ExecutorService({
      modelInvocationProvenanceMode: "test_harness_exempt",
      config: ctx.config,
      agentExecutor: new FakeNodeAgentExecutor({ backend: "codex" }),
      runProcess: async (options) => {
        spawns += 1;
        return runAgentProcess(options);
      },
    });
    await executor.runExecutor(baseInput(prepared));
    assert.equal(spawns, 1);
  });

  it("successful result returns ArtifactBindings, never TreeRevision", async () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    const result = await ctx.executor.runExecutor(baseInput(prepared));
    assert.equal(result.kind, "draft_ready");
    if (result.kind !== "draft_ready") {
      throw new Error("expected draft_ready");
    }
    assert.match(result.executionDraft.ref, /^ar1\./);
    assert.match(result.executionDraft.digest, /^sha256:[0-9a-f]{64}$/);
    assert.match(result.workspaceChange.ref, /^ar1\./);
    const decoded = decodeExecutionStageResult(result);
    assert.equal(decoded.kind, "draft_ready");
    assert.equal(
      "treeRevision" in (decoded as object),
      false,
    );
  });

  it("blocked outcome returns blockerEvidence bindings + codes", async () => {
    const ctx = makeExecutorService({ mode: "blocked" });
    const prepared = prepareOwnedWorkspace(ctx);
    const result = await ctx.executor.runExecutor(baseInput(prepared));
    assert.equal(result.kind, "blocked");
    if (result.kind !== "blocked") {
      throw new Error("expected blocked");
    }
    assert.deepEqual(result.externalBlockCodes, ["external_prerequisite"]);
    assert.match(result.blockerEvidence.digest, /^sha256:[0-9a-f]{64}$/);
  });

  it("stdout/stderr bounds and truncation", async () => {
    const ctx = makeExecutorService({
      mode: "noise",
      maxStdoutBytes: 2_048,
      maxStderrBytes: 1_024,
      parentEnv: { FAKE_AGENT_NOISE_BYTES: "200000" },
    });
    const prepared = prepareOwnedWorkspace(ctx);
    const result = await ctx.executor.runExecutor(baseInput(prepared));
    assert.equal(result.kind, "draft_ready");
    if (result.kind !== "draft_ready") {
      throw new Error("expected draft_ready");
    }
    const draftBytes = ctx.executor.artifactStore.verify({
      executionScopeKey: prepared.scope,
      binding: result.executionDraft,
    });
    const draft = JSON.parse(new TextDecoder().decode(draftBytes)) as {
      processEvidence: {
        stdout: { truncated: boolean; capturedByteLength: number; observedByteLength: number };
        stderr: { truncated: boolean; capturedByteLength: number; observedByteLength: number };
      };
    };
    assert.equal(draft.processEvidence.stdout.truncated, true);
    assert.equal(draft.processEvidence.stdout.capturedByteLength, 2_048);
    assert.ok(draft.processEvidence.stdout.observedByteLength > 2_048);
    assert.equal(draft.processEvidence.stderr.truncated, true);
    assert.equal(draft.processEvidence.stderr.capturedByteLength, 1_024);
  });

  it("allowlisted OPENAI_API_KEY never persists in results/artifacts", async () => {
    const openaiSecret = `sk-live-ta008-${cryptoRandom()}`;
    const forbiddenHostSecret = "super-secret-value-9f3a";
    const ctx = makeExecutorService({
      mode: "secret_echo",
      parentEnv: {
        FAKE_AGENT_SECRET_VALUE: "fake-only",
        LEWO_TEST_SECRET: forbiddenHostSecret,
        AWS_SECRET_ACCESS_KEY: forbiddenHostSecret,
        OPENAI_API_KEY: openaiSecret,
      },
    });
    const prepared = prepareOwnedWorkspace(ctx);
    const result = await ctx.executor.runExecutor(baseInput(prepared));
    assert.equal(result.kind, "draft_ready");
    if (result.kind !== "draft_ready") {
      throw new Error("expected draft_ready");
    }
    const draftText = artifactText(
      ctx.executor,
      prepared.scope,
      result.executionDraft,
    );
    const changeText = artifactText(
      ctx.executor,
      prepared.scope,
      result.workspaceChange,
    );
    const draft = JSON.parse(draftText) as {
      processEvidence: {
        stdout: Record<string, unknown>;
        stderr: Record<string, unknown>;
      };
    };
    assert.equal("textUtf8" in draft.processEvidence.stdout, false);
    assert.equal("textUtf8" in draft.processEvidence.stderr, false);
    assert.match(
      String(draft.processEvidence.stdout.capturedSha256),
      /^sha256:[0-9a-f]{64}$/,
    );
    for (const text of [draftText, changeText, JSON.stringify(result)]) {
      assert.equal(text.includes(openaiSecret), false);
      assert.equal(text.includes(forbiddenHostSecret), false);
      assert.equal(text.includes("AWS_SECRET_ACCESS_KEY"), false);
      assert.equal(text.includes("process.env"), false);
    }
  });
});

function cryptoRandom(): string {
  return Math.random().toString(16).slice(2) + Date.now().toString(16);
}

describe("TA008 timeout / cancellation / idempotency", () => {
  it("timeout reaps parent and stubborn descendant before settling", async () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta008-to-"));
    const parentPidFile = path.join(tmp, "parent.pid");
    const descendantPidFile = path.join(tmp, "descendant.pid");
    const ctx = makeExecutorService({
      mode: "stubborn_child",
      processTimeoutMs: 800,
      parentEnv: {
        FAKE_AGENT_PARENT_PID_FILE: parentPidFile,
        FAKE_AGENT_DESCENDANT_PID_FILE: descendantPidFile,
      },
    });
    const prepared = prepareOwnedWorkspace(ctx);
    await assert.rejects(
      () => ctx.executor.runExecutor(baseInput(prepared)),
      (err: unknown) => err instanceof ExecutorProcessTimeoutError,
    );
    const parentPid = readPidFile(parentPidFile);
    const descendantPid = readPidFile(descendantPidFile);
    assert.equal(processAlive(parentPid), false);
    assert.equal(processAlive(descendantPid), false);
  });

  it("Temporal cancellation reaps parent and stubborn descendant before settling", async () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta008-cancel-"));
    const parentPidFile = path.join(tmp, "parent.pid");
    const descendantPidFile = path.join(tmp, "descendant.pid");
    const ctx = makeExecutorService({
      mode: "stubborn_child",
      processTimeoutMs: 60_000,
      parentEnv: {
        FAKE_AGENT_PARENT_PID_FILE: parentPidFile,
        FAKE_AGENT_DESCENDANT_PID_FILE: descendantPidFile,
      },
    });
    const prepared = prepareOwnedWorkspace(ctx);
    const activities = createExecutorActivities(ctx.executor);
    const env = new MockActivityEnvironment({
      namespace: TA008_NAMESPACE,
      workflowExecution: {
        workflowId: prepared.workflowId,
        runId: "run-observational-only",
      },
    });
    const runPromise = env.run(activities.runExecutor, baseInput(prepared));
    const deadline = Date.now() + 10_000;
    while (
      !fs.existsSync(parentPidFile) ||
      !fs.existsSync(descendantPidFile)
    ) {
      if (Date.now() > deadline) {
        throw new Error("stubborn child pid files not created");
      }
      await new Promise((r) => setTimeout(r, 20));
    }
    const parentPid = readPidFile(parentPidFile);
    const descendantPid = readPidFile(descendantPidFile);
    assert.equal(processAlive(parentPid), true);
    assert.equal(processAlive(descendantPid), true);
    env.cancel();
    await assert.rejects(
      () => runPromise,
      (err: unknown) => err instanceof CancelledFailure,
    );
    assert.equal(processAlive(parentPid), false);
    assert.equal(processAlive(descendantPid), false);
  });

  it("completed idempotency retry does not invoke provider again", async () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    let spawns = 0;
    const executor = new ExecutorService({
      modelInvocationProvenanceMode: "test_harness_exempt",
      config: ctx.config,
      agentExecutor: new FakeNodeAgentExecutor({ backend: "codex" }),
      runProcess: async (options) => {
        spawns += 1;
        return runAgentProcess(options);
      },
    });
    const first = await executor.runExecutor(baseInput(prepared));
    const second = await executor.runExecutor(baseInput(prepared));
    assert.equal(spawns, 1);
    assert.deepEqual(first, second);
  });

  it("same executor key + different canonical input fails closed", async () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    const executor = ctx.executor;
    await executor.runExecutor(baseInput(prepared));
    await assert.rejects(
      () =>
        executor.runExecutor({
          ...baseInput(prepared),
          taskKey: "other-task",
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed",
    );
    const key = executorActivityKey({
      executionScopeKey: prepared.scope,
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
    });
    assert.match(key, /:executor:0:render:0$/);
    assert.notEqual(
      canonicalizeRunExecutorInput(baseInput(prepared)),
      canonicalizeRunExecutorInput({
        ...baseInput(prepared),
        taskKey: "other-task",
      }),
    );
  });

  it("uncertain/in-progress retry does not silently spawn a duplicate", async () => {
    const ctx = makeExecutorService({
      mode: "sleep",
      processTimeoutMs: 300,
      parentEnv: { FAKE_AGENT_SLEEP_MS: "30000" },
    });
    const prepared = prepareOwnedWorkspace(ctx);
    let spawns = 0;
    const executor = new ExecutorService({
      modelInvocationProvenanceMode: "test_harness_exempt",
      config: ctx.config,
      agentExecutor: new FakeNodeAgentExecutor({
        backend: "codex",
        mode: "sleep",
      }),
      parentEnv: {
        PATH: process.env.PATH,
        HOME: process.env.HOME,
        FAKE_AGENT_SLEEP_MS: "30000",
      },
      runProcess: async (options) => {
        spawns += 1;
        return runAgentProcess(options);
      },
    });
    await assert.rejects(
      () => executor.runExecutor(baseInput(prepared)),
      (err: unknown) => err instanceof ExecutorProcessTimeoutError,
    );
    assert.equal(spawns, 1);
    await assert.rejects(
      () => executor.runExecutor(baseInput(prepared)),
      (err: unknown) =>
        err instanceof ExecutorAttemptInterruptedError &&
        /already claimed|duplicate agent spawn/.test(err.message),
    );
    assert.equal(spawns, 1);
  });
});

describe("TA008 atomic spawn claim", () => {
  it("cross-process claim race: exactly one winner, one loser", async () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    const input = baseInput(prepared);
    const key = executorActivityKey({
      executionScopeKey: prepared.scope,
      logicalImplementationAttempt: input.logicalImplementationAttempt,
      renderAttempt: input.renderAttempt,
    });
    const digest = digestRunExecutorInput(input);
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta008-race-"));
    const goFile = path.join(tmp, "go");
    const resultA = path.join(tmp, "a.json");
    const resultB = path.join(tmp, "b.json");
    const workerJs = path.join(
      agentOrchestrationRoot(),
      "dist-test",
      "test",
      "helpers",
      "ta008-claim-race-worker.js",
    );
    assert.ok(fs.existsSync(workerJs), "claim race worker must be compiled");

    const spawnWorker = (resultFile: string) =>
      spawn(
        process.execPath,
        [
          workerJs,
          ctx.config.capabilities.executorAttemptsRoot,
          prepared.scope,
          key,
          digest,
          goFile,
          resultFile,
        ],
        { stdio: ["ignore", "pipe", "pipe"] },
      );

    const childA = spawnWorker(resultA);
    const childB = spawnWorker(resultB);

    const waitReady = async (readyPath: string): Promise<void> => {
      const deadline = Date.now() + 15_000;
      while (!fs.existsSync(readyPath)) {
        if (Date.now() > deadline) {
          throw new Error(`worker ready missing: ${readyPath}`);
        }
        await new Promise((r) => setTimeout(r, 5));
      }
    };
    await Promise.all([
      waitReady(`${resultA}.ready`),
      waitReady(`${resultB}.ready`),
    ]);

    // Synchronized start across independent Node processes.
    fs.writeFileSync(goFile, "go\n", "utf8");

    const waitExit = (child: ReturnType<typeof spawn>): Promise<number> =>
      new Promise((resolve, reject) => {
        child.once("error", reject);
        child.once("exit", (code) => resolve(code ?? 1));
      });
    const [codeA, codeB] = await Promise.all([
      waitExit(childA),
      waitExit(childB),
    ]);

    const parsedA = JSON.parse(fs.readFileSync(resultA, "utf8")) as {
      ok: boolean;
    };
    const parsedB = JSON.parse(fs.readFileSync(resultB, "utf8")) as {
      ok: boolean;
    };
    const winners = [parsedA, parsedB].filter((r) => r.ok);
    const losers = [parsedA, parsedB].filter((r) => !r.ok);
    assert.equal(winners.length, 1);
    assert.equal(losers.length, 1);
    assert.equal([codeA, codeB].filter((c) => c === 0).length, 1);
    assert.equal([codeA, codeB].filter((c) => c === 2).length, 1);

    const claim = ctx.executor.attemptJournal.lookup({
      executionScopeKey: prepared.scope,
      idempotencyKey: key,
    });
    assert.equal(claim.kind, "found");
  });
});

describe("TA008 reserved outcome leaf lifecycle", () => {
  it("successful run leaves no reserved outcome file and excludes it from workspaceChange + TA007 measure", async () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    const worktree = ownedWorktreeAbs(ctx, prepared);
    const leaf = executorOutcomeLeafName({
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
    });
    const result = await ctx.executor.runExecutor(baseInput(prepared));
    assert.equal(result.kind, "draft_ready");
    if (result.kind !== "draft_ready") {
      throw new Error("expected draft_ready");
    }
    assert.equal(fs.existsSync(path.join(worktree, leaf)), false);
    assert.equal(fs.existsSync(path.join(worktree, ".lewo-executor")), false);

    const changeText = artifactText(
      ctx.executor,
      prepared.scope,
      result.workspaceChange,
    );
    assert.equal(changeText.includes(leaf), false);
    assert.equal(changeText.includes(".lewo-executor"), false);

    const measured = measureTrustedTreeRevision(worktree);
    // Tree objects live only in the private measurement ODB; inspect via archive.
    const archive = measureAndArchiveWorktreeTree({
      worktreePath: worktree,
      expectedTreeRevision: measured,
    });
    const archiveText = Buffer.from(archive).toString("latin1");
    assert.equal(archiveText.includes(leaf), false);
    assert.equal(archiveText.includes(".lewo-executor"), false);
  });

  it("second render cannot reuse first render stale outcome", async () => {
    const ctx = makeExecutorService({
      mode: "write_stale_other_render",
      parentEnv: {
        FAKE_AGENT_STALE_RENDER: "0",
        FAKE_AGENT_LOGICAL_ATTEMPT: "0",
      },
    });
    const prepared = prepareOwnedWorkspace(ctx);
    // Plant a stale render-0 outcome, then run render 1 which must not accept it.
    const worktree = ownedWorktreeAbs(ctx, prepared);
    const staleLeaf = executorOutcomeLeafName({
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
    });
    fs.writeFileSync(
      path.join(worktree, staleLeaf),
      `${JSON.stringify({
        schemaVersion: "executor-agent-outcome/2",
        outcome: "draft_ready",
        summary: "stale render 0",
        draftMarkdown: "# stale\n",
        externalBlockCodes: [],
        reportContent: EMPTY_DRAFT_REPORT_CONTENT,
      })}\n`,
      "utf8",
    );

    await assert.rejects(
      () =>
        ctx.executor.runExecutor({
          ...baseInput(prepared),
          renderAttempt: 1,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed" &&
        /outcome file missing|reserved outcome namespace not clean|did not exit successfully/.test(
          err.message,
        ),
    );
    // No reserved executor-control leaf may remain after the attempt.
    assert.deepEqual(listReservedOutcomeLeaves(worktree), []);
    const measured = measureTrustedTreeRevision(worktree);
    const archive = measureAndArchiveWorktreeTree({
      worktreePath: worktree,
      expectedTreeRevision: measured,
    });
    assert.equal(
      Buffer.from(archive).toString("latin1").includes(".lewo-executor-outcome-v1-"),
      false,
    );
  });

  it("current outcome plus foreign reserved leaf fails closed with clean namespace", async () => {
    const ctx = makeExecutorService({
      mode: "current_plus_foreign_outcome",
      parentEnv: {
        FAKE_AGENT_FOREIGN_LOGICAL: "9",
        FAKE_AGENT_FOREIGN_RENDER: "9",
      },
    });
    const prepared = prepareOwnedWorkspace(ctx);
    const worktree = ownedWorktreeAbs(ctx, prepared);
    const currentLeaf = executorOutcomeLeafName({
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
    });
    const foreignLeaf = executorOutcomeLeafName({
      logicalImplementationAttempt: 9,
      renderAttempt: 9,
    });

    await assert.rejects(
      () => ctx.executor.runExecutor(baseInput(prepared)),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed" &&
        /reserved outcome namespace not clean/.test(err.message),
    );

    assert.deepEqual(listReservedOutcomeLeaves(worktree), []);
    assert.equal(fs.existsSync(path.join(worktree, currentLeaf)), false);
    assert.equal(fs.existsSync(path.join(worktree, foreignLeaf)), false);

    const cached = ctx.executor.idempotencyStore.beginOrReuse({
      executionScopeKey: prepared.scope,
      idempotencyKey: executorActivityKey({
        executionScopeKey: prepared.scope,
        logicalImplementationAttempt: 0,
        renderAttempt: 0,
      }),
      activityName: "runExecutor",
      canonicalInputDigest: digestRunExecutorInput(baseInput(prepared)),
    });
    assert.equal(cached.kind, "miss");

    const measured = measureTrustedTreeRevision(worktree);
    const archive = measureAndArchiveWorktreeTree({
      worktreePath: worktree,
      expectedTreeRevision: measured,
    });
    assert.equal(
      Buffer.from(archive).toString("latin1").includes(".lewo-executor-outcome-v1-"),
      false,
    );
  });

  it("pre-existing reserved outcome leaf fails closed before spawn", async () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    const worktree = ownedWorktreeAbs(ctx, prepared);
    const leaf = executorOutcomeLeafName({
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
    });
    fs.writeFileSync(
      path.join(worktree, leaf),
      `${JSON.stringify({
        schemaVersion: "executor-agent-outcome/2",
        outcome: "draft_ready",
        summary: "preexisting",
        draftMarkdown: "# preexisting\n",
        externalBlockCodes: [],
        reportContent: EMPTY_DRAFT_REPORT_CONTENT,
      })}\n`,
      "utf8",
    );
    let spawns = 0;
    const executor = new ExecutorService({
      modelInvocationProvenanceMode: "test_harness_exempt",
      config: ctx.config,
      agentExecutor: new FakeNodeAgentExecutor({ backend: "codex" }),
      runProcess: async (options) => {
        spawns += 1;
        return runAgentProcess(options);
      },
    });
    await assert.rejects(
      () => executor.runExecutor(baseInput(prepared)),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed" &&
        /already exists/.test(err.message),
    );
    assert.equal(spawns, 0);
    assert.doesNotThrow(() =>
      assertReservedOutcomeAbsent({
        workspaceAbsPath: worktree,
        relativeLeafName: executorOutcomeLeafName({
          logicalImplementationAttempt: 0,
          renderAttempt: 99,
        }),
      }),
    );
  });

  it("symlink outcome leaf is rejected and never read outside workspace", async () => {
    const ctx = makeExecutorService({ mode: "exit_zero_no_outcome" });
    const prepared = prepareOwnedWorkspace(ctx);
    const worktree = ownedWorktreeAbs(ctx, prepared);
    const leaf = executorOutcomeLeafName({
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
    });
    const outside = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta008-out-"));
    const outsideFile = path.join(outside, "secret-outcome.json");
    const marker = `outside-secret-${cryptoRandom()}`;
    fs.writeFileSync(
      outsideFile,
      `${JSON.stringify({
        schemaVersion: "executor-agent-outcome/2",
        outcome: "draft_ready",
        summary: marker,
        draftMarkdown: `# ${marker}\n`,
        externalBlockCodes: [],
        reportContent: EMPTY_DRAFT_REPORT_CONTENT,
      })}\n`,
      "utf8",
    );

    // Plant symlink after spawn by wrapping runProcess: create symlink while
    // child runs with exit_zero_no_outcome — instead, plant before and use a
    // mode that exits 0 without writing (symlink already present → preflight).
    // For symlink rejection during read: clear preflight by using draft mode
    // that writes a real file... Use custom runProcess that creates symlink
    // then returns successful exit without the fake CLI writing the leaf.
    const executor = new ExecutorService({
      modelInvocationProvenanceMode: "test_harness_exempt",
      config: ctx.config,
      agentExecutor: new FakeNodeAgentExecutor({ backend: "codex" }),
      runProcess: async () => {
        fs.symlinkSync(outsideFile, path.join(worktree, leaf));
        return {
          exitCode: 0,
          signal: null,
          stdout: {
            bytes: new Uint8Array(),
            truncated: false,
            capturedByteLength: 0,
            observedByteLength: 0,
          },
          stderr: {
            bytes: new Uint8Array(),
            truncated: false,
            capturedByteLength: 0,
            observedByteLength: 0,
          },
          terminationReason: "exit" as const,
          spawned: true,
        };
      },
    });
    await assert.rejects(
      () => executor.runExecutor(baseInput(prepared)),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed" &&
        /symlink/.test(err.message),
    );
    // Outside content must not be published.
    const idempotency = ctx.executor.idempotencyStore.beginOrReuse({
      executionScopeKey: prepared.scope,
      idempotencyKey: executorActivityKey({
        executionScopeKey: prepared.scope,
        logicalImplementationAttempt: 0,
        renderAttempt: 0,
      }),
      activityName: "runExecutor",
      canonicalInputDigest: digestRunExecutorInput(baseInput(prepared)),
    });
    assert.equal(idempotency.kind, "miss");
    assert.equal(fs.readFileSync(outsideFile, "utf8").includes(marker), true);
  });
});

describe("TA008 non-successful / stale outcome rejection", () => {
  it("non-zero exit with valid draft_ready outcome is diagnostic render_invalid, not published", async () => {
    const ctx = makeExecutorService({ mode: "non_zero_with_outcome" });
    const prepared = prepareOwnedWorkspace(ctx);
    const worktree = ownedWorktreeAbs(ctx, prepared);
    const leaf = executorOutcomeLeafName({
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
    });
    const result = await ctx.executor.runExecutor(baseInput(prepared));
    assert.equal(result.kind, "render_invalid");
    assert.equal(fs.existsSync(path.join(worktree, leaf)), false);
    const cached = ctx.executor.idempotencyStore.beginOrReuse({
      executionScopeKey: prepared.scope,
      idempotencyKey: executorActivityKey({
        executionScopeKey: prepared.scope,
        logicalImplementationAttempt: 0,
        renderAttempt: 0,
      }),
      activityName: "runExecutor",
      canonicalInputDigest: digestRunExecutorInput(baseInput(prepared)),
    });
    assert.equal(cached.kind, "reuse");
    // Claim remains — physical spawn happened.
    const claim = ctx.executor.attemptJournal.lookup({
      executionScopeKey: prepared.scope,
      idempotencyKey: executorActivityKey({
        executionScopeKey: prepared.scope,
        logicalImplementationAttempt: 0,
        renderAttempt: 0,
      }),
    });
    assert.equal(claim.kind, "found");
    const diagnostic = readExecutorProviderProcessDiagnostic({
      storageRoot: ctx.config.capabilities.executorAttemptsRoot,
      executionScopeKey: prepared.scope,
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
    });
    assert.ok(diagnostic);
    assert.equal(diagnostic.exitCode, 3);
    assert.equal(diagnostic.terminationReason, "exit");
    assert.equal(diagnostic.stdout.capturedSha256Hex.length, 64);
    assert.equal(diagnostic.stderr.capturedSha256Hex.length, 64);
  });

  it("exit 0 without current-attempt outcome is typed render_invalid", async () => {
    const ctx = makeExecutorService({ mode: "exit_zero_no_outcome" });
    const prepared = prepareOwnedWorkspace(ctx);
    const result = await ctx.executor.runExecutor(baseInput(prepared));
    assert.equal(result.kind, "render_invalid");
  });

  it("Cursor accepts a strictly decoded final JSON result when the outcome file is missing", async () => {
    const ctx = makeExecutorService({
      backend: "cursor",
      mode: "cursor_json_fallback",
    });
    const prepared = prepareOwnedWorkspace(ctx);
    const result = await ctx.executor.runExecutor(baseInput(prepared));
    assert.equal(result.kind, "draft_ready");
    const worktree = ownedWorktreeAbs(ctx, prepared);
    assert.equal(
      fs.existsSync(path.join(worktree, executorOutcomeLeafName({
        logicalImplementationAttempt: 0,
        renderAttempt: 0,
      }))),
      false,
    );
  });

  it("Cursor format retry preserves the focused delivery instruction", async () => {
    const ctx = makeExecutorService({ backend: "cursor", mode: "cursor_json_fallback" });
    const prepared = prepareOwnedWorkspace(ctx);
    const result = await ctx.executor.runExecutor({
      ...baseInput(prepared),
      renderAttempt: 1,
    });
    assert.equal(result.kind, "draft_ready");
  });

  it("Cursor worktree outcome takes priority over a conflicting final response", async () => {
    const ctx = makeExecutorService({ backend: "cursor", mode: "cursor_json_conflicting_file" });
    const prepared = prepareOwnedWorkspace(ctx);
    const result = await ctx.executor.runExecutor(baseInput(prepared));
    assert.equal(result.kind, "draft_ready");
  });

  it("Cursor final result cannot hide a malformed worktree outcome", async () => {
    const ctx = makeExecutorService({ backend: "cursor", mode: "cursor_json_invalid_file" });
    const prepared = prepareOwnedWorkspace(ctx);
    const result = await ctx.executor.runExecutor(baseInput(prepared));
    assert.equal(result.kind, "render_invalid");
    if (result.kind !== "render_invalid") return;
    assert.equal(result.protocolDiagnostic?.protocolFailureClass, "malformed_json");
  });

  it("Cursor prose in the final JSON result does not bypass the outcome protocol", async () => {
    const ctx = makeExecutorService({ backend: "cursor", mode: "cursor_json_bad" });
    const prepared = prepareOwnedWorkspace(ctx);
    const result = await ctx.executor.runExecutor(baseInput(prepared));
    assert.equal(result.kind, "render_invalid");
    if (result.kind !== "render_invalid") return;
    assert.equal(result.protocolDiagnostic?.protocolFailureClass, "outcome_missing");
  });

  it("render N+1 cannot publish using only render N outcome", async () => {
    const ctx = makeExecutorService({ mode: "draft_ready" });
    const prepared = prepareOwnedWorkspace(ctx);
    const first = await ctx.executor.runExecutor(baseInput(prepared));
    assert.equal(first.kind, "draft_ready");

    // Same owned workspace/storage: render 1 writes only a stale render-0 leaf.
    // Foreign reserved leaves are security/invariant failures, not soft render retries.
    const executor = new ExecutorService({
      modelInvocationProvenanceMode: "test_harness_exempt",
      config: ctx.config,
      agentExecutor: new FakeNodeAgentExecutor({
        backend: "codex",
        mode: "write_stale_other_render",
      }),
      parentEnv: {
        PATH: process.env.PATH,
        HOME: process.env.HOME,
        FAKE_AGENT_STALE_RENDER: "0",
        FAKE_AGENT_LOGICAL_ATTEMPT: "0",
      },
    });
    await assert.rejects(
      () =>
        executor.runExecutor({
          ...baseInput(prepared),
          renderAttempt: 1,
        }),
      (err: unknown) =>
        err instanceof OrchestrationBoundaryError &&
        err.code === "orchestration_invariant_failed" &&
        /outcome file missing|reserved outcome namespace not clean|did not exit successfully/.test(
          err.message,
        ),
    );
  });
});

describe("TA008 Worker wiring", () => {
  it("executor Worker contains Activities only", () => {
    const ctx = makeExecutorService();
    const activities = createExecutorActivities(ctx.executor);
    const options = buildExecutorWorkerOptions({
      connection: {} as never,
      namespace: TA008_NAMESPACE,
      activities,
    });
    assert.equal(options.taskQueue, "agent-executor");
    assert.doesNotThrow(() => assertExecutorWorkerIsActivityOnly(options));
    assert.equal(options.workflowsPath, undefined);
    assert.equal(options.workflowBundle, undefined);
  });

  it("non-executor role behavior remains unchanged", () => {
    const { repoRoot } = makeGitRepo();
    const { service, registry } = makeWorkspaceService(repoRoot);
    const workspaceOptions = buildWorkspaceWorkerOptions({
      connection: {} as never,
      namespace: TA008_NAMESPACE,
      activities: {
        ...createWorkspaceActivities(service),
        ...createPlanActivities(registry),
      },
    });
    assert.doesNotThrow(() =>
      assertWorkspaceWorkerIsActivityOnly(workspaceOptions),
    );

    const orch = buildOrchestrationWorkerOptions({
      connection: {} as never,
      namespace: TA008_NAMESPACE,
      workflowsPath: "/tmp/workflows/index.js",
    });
    assert.doesNotThrow(() => assertOrchestrationWorkerIsWorkflowOnly(orch));

    const entry = path.join(
      agentOrchestrationRoot(),
      "dist-test",
      "src",
      "workers",
      "run-activity-role.js",
    );
    // TA010 implements report-validator/reviewer; missing env fails closed on config.
    for (const role of ["report-validator", "reviewer"]) {
      const result = spawnSync(process.execPath, [entry, role], {
        encoding: "utf8",
        env: { PATH: process.env.PATH ?? "" },
      });
      assert.equal(result.status, 1, role);
      assert.doesNotMatch(result.stderr, /role activities not implemented/);
      assert.match(result.stderr, /LEWO_/);
    }
  });

  it("child env allowlist excludes arbitrary secrets", () => {
    const env = buildChildEnvironment({
      PATH: "/bin",
      HOME: "/home/x",
      AWS_SECRET_ACCESS_KEY: "nope",
      LEWO_TEST_SECRET: "nope",
      OPENAI_API_KEY: "sk-ok-for-child",
    });
    assert.equal(env.AWS_SECRET_ACCESS_KEY, undefined);
    assert.equal(env.LEWO_TEST_SECRET, undefined);
    assert.equal(env.OPENAI_API_KEY, "sk-ok-for-child");
    assert.equal(env.CI, "1");
  });
});
