import fs from "node:fs";
import path from "node:path";
import type { ArtifactBinding } from "../../src/contracts/artifacts.js";
import type { RunValidationInput } from "../../src/contracts/validation-activity.js";
import type { ValidationRuntimeConfig } from "../../src/validation/config.js";
import { ValidationService } from "../../src/validation/service.js";
import {
  fixedGateSelection,
  type ValidationGate,
} from "../../src/validation/gates.js";
import {
  makeExecutorService,
  prepareOwnedWorkspace,
  TA008_REPO_KEY,
  TA008_TASK_KEY,
} from "./ta008-fixtures.js";
import {
  makeGitRepo,
  makeWorkspaceService,
  newCorrelationId,
  scopeFor,
  TA007_NAMESPACE,
  writeWorktreeFile,
} from "./ta007-fixtures.js";
import {
  validationCapabilitiesFromLayout,
  type DevCapabilityLayout,
} from "./ta013-capabilities.js";
import type { AgentProcessResult } from "../../src/executor/process.js";
import type { ProviderInvocation } from "../../src/executor/providers/types.js";
import { measureTrustedTreeRevision } from "../../src/workspace/git-workspace.js";
import { resolveOwnedWorkspacePath } from "../../src/workspace/owned-workspace-path.js";
export const TA009_NAMESPACE = TA007_NAMESPACE;
export const TA009_REPO_KEY = TA008_REPO_KEY;
/** Fixture orchestration taskKey (canonical lowercase KEY_PATTERN). */
export const TA009_TASK_KEY = TA008_TASK_KEY;
/** Schema-valid `.agent` implementation-report task_id (AgentReportTaskId). */
export const TA009_REPORT_TASK_ID =
  "T009" as import("../../src/contracts/identifiers.js").AgentReportTaskId;
/** @deprecated Use {@link TA009_REPORT_TASK_ID}. */
export const TA009_REPORT_TASK_KEY = TA009_REPORT_TASK_ID;

export function richDraftReportContent(input?: {
  /** Include unsatisfied mapping (valid on blocked reports; forbidden on completed). */
  includeUnsatisfied?: boolean;
}) {
  return {
    schemaVersion: "executor-draft-report-content/1" as const,
    initialGitObservation: null,
    requirementMapping: [
      {
        requirement_ref: "RV-TEST-001",
        satisfaction: "satisfied" as const,
        evidence: "Agent-authored mapping from draft reportContent.",
        required: true,
      },
      input?.includeUnsatisfied === true
        ? {
            requirement_ref: "RV-TEST-002",
            satisfaction: "unsatisfied" as const,
            evidence: "Optional follow-up remains open.",
            required: false,
          }
        : {
            requirement_ref: "RV-TEST-002",
            satisfaction: "not_applicable" as const,
            evidence: "Optional follow-up not in scope for this attempt.",
            required: false,
          },
    ],
    implementationNotes: "Fixture draft notes.",
    commandsAttempted: [
      {
        // Untrusted descriptive history only — required/output_ref stripped.
        command: "npm --prefix agent-orchestration run typecheck",
        status: "failed" as const,
        exit_code: 1,
        notes: "failed then rerun",
        // Hostile fields (stripped at decode; must not become trusted evidence):
        required: false,
        output_ref: "executor-attempt:typecheck:1",
      },
      {
        command: "npm --prefix agent-orchestration run typecheck",
        status: "passed" as const,
        exit_code: 0,
        notes: "rerun passed",
        required: false,
        output_ref: "executor-attempt:typecheck:2",
      },
    ],
    generatedArtifacts: [
      {
        path: "agent-orchestration/src/fixture.ts",
        action: "regenerated" as const,
        generator_command: "manual",
        notes: "non-empty generated_artifacts regression",
      },
    ],
    deviations: [
      {
        description: "Used fixture structured draft content",
        justification: "Acceptance regression requires non-empty deviations",
        rule_id: "RV-TEST-009",
      },
    ],
  };
}

export function makeValidationConfig(input: {
  layout: DevCapabilityLayout;
  repositoryRoot: string;
  processTimeoutMs?: number;
  maxStdoutBytes?: number;
  maxStderrBytes?: number;
}): ValidationRuntimeConfig {
  return {
    capabilities: validationCapabilitiesFromLayout(input.layout, {
      repositoryKey: TA009_REPO_KEY,
      repositoryRoot: input.repositoryRoot,
    }),
    processTimeoutMs: input.processTimeoutMs ?? 15_000,
    maxStdoutBytes: input.maxStdoutBytes ?? 4_096,
    maxStderrBytes: input.maxStderrBytes ?? 4_096,
  };
}

export function makeValidationService(input?: {
  processTimeoutMs?: number;
  maxStdoutBytes?: number;
  maxStderrBytes?: number;
  parentEnv?: NodeJS.ProcessEnv;
  runProcess?: typeof import("../../src/executor/process.js").runAgentProcess;
  selectGates?: typeof import("../../src/validation/gates.js").selectRequiredGates;
}): {
  repoRoot: string;
  headCommit: string;
  storageRoot: string;
  layout: DevCapabilityLayout;
  workspaceService: ReturnType<typeof makeWorkspaceService>["service"];
  validation: ValidationService;
  config: ValidationRuntimeConfig;
} {
  const { repoRoot, headCommit } = makeGitRepo();
  fs.mkdirSync(path.join(repoRoot, ".agent", "policies"), { recursive: true });
  fs.writeFileSync(
    path.join(repoRoot, ".agent", "policies", "testing.md"),
    "# testing\n",
    "utf8",
  );
  fs.writeFileSync(
    path.join(repoRoot, ".agent", "policy-set.json"),
    JSON.stringify({ schema_version: "1.0.0", policy_version: "1.0.0" }),
    "utf8",
  );
  const { storageRoot, layout, service: workspaceService } =
    makeWorkspaceService(repoRoot);
  const config = makeValidationConfig({
    layout,
    repositoryRoot: repoRoot,
    ...(input?.processTimeoutMs !== undefined
      ? { processTimeoutMs: input.processTimeoutMs }
      : {}),
    ...(input?.maxStdoutBytes !== undefined
      ? { maxStdoutBytes: input.maxStdoutBytes }
      : {}),
    ...(input?.maxStderrBytes !== undefined
      ? { maxStderrBytes: input.maxStderrBytes }
      : {}),
  });
  const validation = new ValidationService({
    config,
    parentEnv: {
      PATH: process.env.PATH,
      HOME: process.env.HOME,
      ...input?.parentEnv,
    },
    ...(input?.runProcess !== undefined ? { runProcess: input.runProcess } : {}),
    ...(input?.selectGates !== undefined
      ? { selectGates: input.selectGates }
      : {}),
  });
  return {
    repoRoot,
    headCommit,
    storageRoot,
    layout,
    workspaceService,
    validation,
    config,
  };
}

export async function prepareValidationWorkspace(input?: {
  withAgentOrchestrationFile?: boolean;
}): Promise<{
  ctx: ReturnType<typeof makeValidationService>;
  prepared: ReturnType<typeof prepareOwnedWorkspace>;
  worktreeAbs: string;
  draftBinding: ArtifactBinding;
  changeBinding: ArtifactBinding;
  trustedTree: ReturnType<typeof measureTrustedTreeRevision>;
}> {
  const ctx = makeValidationService();
  const prepared = prepareOwnedWorkspace({
    workspaceService: ctx.workspaceService,
    headCommit: ctx.headCommit,
  });
  const worktreeAbs = resolveOwnedWorkspacePath({
    workspacesRoot: ctx.workspaceService.storageRoot,
    executionScopeKey: prepared.scope,
    repositoryRoot: ctx.repoRoot,
  });

  writeWorktreeFile(worktreeAbs, "note.txt", "validation fixture\n");
  if (input?.withAgentOrchestrationFile) {
    fs.mkdirSync(path.join(worktreeAbs, "agent-orchestration", "src"), {
      recursive: true,
    });
    writeWorktreeFile(
      worktreeAbs,
      "agent-orchestration/src/fixture.ts",
      "export const x = 1;\n",
    );
  }

  const draftBinding = ctx.validation.artifactStore.publish({
    executionScopeKey: prepared.scope,
    logicalIdentity: "test:execution-draft",
    bytes: new TextEncoder().encode(
      JSON.stringify({
        schemaVersion: "executor-execution-draft/2",
        summary: "fixture draft",
        draftMarkdown: "agent draft content",
        reportContent: richDraftReportContent(),
      }),
    ),
  });
  const changeBinding = ctx.validation.artifactStore.publish({
    executionScopeKey: prepared.scope,
    logicalIdentity: "test:workspace-change",
    bytes: new TextEncoder().encode(
      JSON.stringify({
        schemaVersion: "executor-workspace-change/1",
        gitStatusShort: input?.withAgentOrchestrationFile
          ? "?? note.txt\n?? agent-orchestration/src/fixture.ts\n"
          : "?? note.txt\n",
        gitStatusShortTruncated: false,
        diffStat: " note.txt | 1 +\n",
        diffStatTruncated: false,
      }),
    ),
  });

  const trustedTree = measureTrustedTreeRevision(worktreeAbs);

  return {
    ctx,
    prepared,
    worktreeAbs,
    draftBinding,
    changeBinding,
    trustedTree,
  };
}

export function baseRunValidationInput(input: {
  prepared: ReturnType<typeof prepareOwnedWorkspace>;
  draftBinding: ArtifactBinding;
  changeBinding: ArtifactBinding;
  taskNamedCommands?: readonly string[];
}): RunValidationInput {
  return {
    workspaceRef: input.prepared.workspaceRef,
    executionScopeKey: input.prepared.scope,
    taskKey: TA009_TASK_KEY,
    requestCorrelationId: input.prepared.correlation,
    logicalImplementationAttempt: 0,
    executionDraft: input.draftBinding,
    workspaceChange: input.changeBinding,
    taskNamedCommands: input.taskNamedCommands ?? [],
  };
}

export const GIT_DIFF_CHECK_GATE: ValidationGate = {
  id: "git-diff-check",
  argv: ["git", "diff", "--check"],
  commandIdentity: "git diff --check",
  required: true,
  selectionReason: "test",
};

export function selectFixedGates(
  gates: readonly ValidationGate[] = [GIT_DIFF_CHECK_GATE],
): typeof import("../../src/validation/gates.js").selectRequiredGates {
  return () => fixedGateSelection(gates);
}

/** Fake process runner: argv-driven deterministic exits for unit tests. */
export function makeFakeProcessRunner(behavior: {
  /** Map commandIdentity substring → exit code (default 0). */
  exitByArgvIncludes?: Record<string, number>;
  /** If set, print this on stdout for every gate. */
  stdoutText?: string;
  /** If set, print this on stderr for every gate. */
  stderrText?: string;
  /** Force spawn_error for argv including this string. */
  spawnErrorIncludes?: string;
  /** Sleep before exit (for cancellation/timeout tests). */
  sleepMs?: number;
  /** Spawn a stubborn descendant that ignores SIGTERM. */
  stubbornDescendant?: boolean;
  calls?: { argv: string[]; cwd: string }[];
}): typeof import("../../src/executor/process.js").runAgentProcess {
  const calls = behavior.calls ?? [];
  return async (options) => {
    calls.push({
      argv: [options.invocation.executable, ...options.invocation.args],
      cwd: options.invocation.cwd,
    });

    if (
      behavior.spawnErrorIncludes !== undefined &&
      [options.invocation.executable, ...options.invocation.args]
        .join(" ")
        .includes(behavior.spawnErrorIncludes)
    ) {
      return emptyResult("spawn_error");
    }

    if (behavior.sleepMs !== undefined && behavior.sleepMs > 0) {
      await sleep(behavior.sleepMs, options.cancellationSignal);
    }

    const joined = [
      options.invocation.executable,
      ...options.invocation.args,
    ].join(" ");
    let exitCode = 0;
    if (behavior.exitByArgvIncludes !== undefined) {
      for (const [needle, code] of Object.entries(behavior.exitByArgvIncludes)) {
        if (joined.includes(needle)) {
          exitCode = code;
          break;
        }
      }
    }

    const stdoutText = behavior.stdoutText ?? "";
    const stderrText = behavior.stderrText ?? "";
    const stdoutBytes = Buffer.from(stdoutText);
    const stderrBytes = Buffer.from(stderrText);

    return {
      exitCode,
      signal: null,
      stdout: {
        bytes: stdoutBytes.subarray(
          0,
          Math.min(stdoutBytes.length, options.maxStdoutBytes),
        ),
        truncated: stdoutBytes.length > options.maxStdoutBytes,
        capturedByteLength: Math.min(stdoutBytes.length, options.maxStdoutBytes),
        observedByteLength: stdoutBytes.length,
      },
      stderr: {
        bytes: stderrBytes.subarray(
          0,
          Math.min(stderrBytes.length, options.maxStderrBytes),
        ),
        truncated: stderrBytes.length > options.maxStderrBytes,
        capturedByteLength: Math.min(stderrBytes.length, options.maxStderrBytes),
        observedByteLength: stderrBytes.length,
      },
      terminationReason: "exit",
      spawned: true,
    } satisfies AgentProcessResult;
  };
}

function emptyResult(
  reason: AgentProcessResult["terminationReason"],
): AgentProcessResult {
  return {
    exitCode: null,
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
    terminationReason: reason,
    spawned: reason !== "spawn_error",
  };
}

function sleep(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(new Error("aborted"));
      return;
    }
    const timer = setTimeout(resolve, ms);
    signal?.addEventListener(
      "abort",
      () => {
        clearTimeout(timer);
        reject(new Error("aborted"));
      },
      { once: true },
    );
  });
}

export {
  makeExecutorService,
  prepareOwnedWorkspace,
  newCorrelationId,
  scopeFor,
  fixedGateSelection,
};
export type { ProviderInvocation };
