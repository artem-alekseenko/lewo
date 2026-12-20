import fs from "node:fs";
import path from "node:path";
import type { ExecutorRuntimeConfig } from "../../src/executor/config.js";
import type { AgentExecutor, ProviderInvocation } from "../../src/executor/providers/types.js";
import { buildChildEnvironment } from "../../src/executor/providers/types.js";
import { createAgentExecutor } from "../../src/executor/providers/index.js";
import { ExecutorService } from "../../src/executor/service.js";
import { agentOrchestrationRoot } from "./package-paths.js";
import {
  makeGitRepo,
  makeWorkspaceService,
  newCorrelationId,
  scopeFor,
  TA007_NAMESPACE,
  TA007_REPO_KEY,
  TA007_TASK_KEY,
} from "./ta007-fixtures.js";
import {
  executorCapabilitiesFromLayout,
  type DevCapabilityLayout,
} from "./ta013-capabilities.js";

export const TA008_NAMESPACE = TA007_NAMESPACE;
export const TA008_REPO_KEY = TA007_REPO_KEY;
export const TA008_TASK_KEY = TA007_TASK_KEY;

export function fakeAgentCliPath(): string {
  return path.join(
    agentOrchestrationRoot(),
    "test",
    "helpers",
    "fake-agent-cli.mjs",
  );
}

/**
 * Test AgentExecutor: preserves real provider argv construction, but runs the
 * fake Node CLI via process.execPath (no shell).
 */
export class FakeNodeAgentExecutor implements AgentExecutor {
  readonly backend: "codex" | "cursor";
  private readonly mode: string;
  private readonly real: AgentExecutor;

  constructor(input: { backend: "codex" | "cursor"; mode?: string }) {
    this.backend = input.backend;
    this.mode = input.mode ?? "draft_ready";
    this.real = createAgentExecutor(input.backend);
  }

  buildInvocation(input: {
    workspaceAbsPath: string;
    instruction: string;
    config: ExecutorRuntimeConfig;
    parentEnv: NodeJS.ProcessEnv;
  }): ProviderInvocation {
    const realInvocation = this.real.buildInvocation(input);
    const env = buildChildEnvironment(input.parentEnv);
    env.FAKE_AGENT_MODE = this.mode;
    const leafMatch = input.instruction.match(
      /\.lewo-executor-outcome-v1-\d+-\d+\.json/,
    );
    if (leafMatch) {
      env.FAKE_AGENT_OUTCOME_LEAF = leafMatch[0];
    }
    if (input.parentEnv.FAKE_AGENT_SLEEP_MS) {
      env.FAKE_AGENT_SLEEP_MS = input.parentEnv.FAKE_AGENT_SLEEP_MS;
    }
    if (input.parentEnv.FAKE_AGENT_NOISE_BYTES) {
      env.FAKE_AGENT_NOISE_BYTES = input.parentEnv.FAKE_AGENT_NOISE_BYTES;
    }
    if (input.parentEnv.FAKE_AGENT_SECRET_VALUE) {
      env.FAKE_AGENT_SECRET_VALUE = input.parentEnv.FAKE_AGENT_SECRET_VALUE;
    }
    if (input.parentEnv.FAKE_AGENT_DESCENDANT_PID_FILE) {
      env.FAKE_AGENT_DESCENDANT_PID_FILE =
        input.parentEnv.FAKE_AGENT_DESCENDANT_PID_FILE;
    }
    if (input.parentEnv.FAKE_AGENT_PARENT_PID_FILE) {
      env.FAKE_AGENT_PARENT_PID_FILE =
        input.parentEnv.FAKE_AGENT_PARENT_PID_FILE;
    }
    if (input.parentEnv.FAKE_AGENT_STALE_RENDER) {
      env.FAKE_AGENT_STALE_RENDER = input.parentEnv.FAKE_AGENT_STALE_RENDER;
    }
    if (input.parentEnv.FAKE_AGENT_FOREIGN_LOGICAL) {
      env.FAKE_AGENT_FOREIGN_LOGICAL =
        input.parentEnv.FAKE_AGENT_FOREIGN_LOGICAL;
    }
    if (input.parentEnv.FAKE_AGENT_FOREIGN_RENDER) {
      env.FAKE_AGENT_FOREIGN_RENDER = input.parentEnv.FAKE_AGENT_FOREIGN_RENDER;
    }
    if (input.parentEnv.FAKE_AGENT_LOGICAL_ATTEMPT) {
      env.FAKE_AGENT_LOGICAL_ATTEMPT =
        input.parentEnv.FAKE_AGENT_LOGICAL_ATTEMPT;
    }
    if (input.parentEnv.FAKE_AGENT_RENDER_ATTEMPT) {
      env.FAKE_AGENT_RENDER_ATTEMPT = input.parentEnv.FAKE_AGENT_RENDER_ATTEMPT;
    }
    return {
      backend: this.backend,
      executable: process.execPath,
      // Real provider args are retained for inspection in process evidence after
      // path redaction; the fake CLI ignores argv and uses FAKE_AGENT_MODE.
      args: [fakeAgentCliPath(), ...realInvocation.args],
      cwd: input.workspaceAbsPath,
      env,
    };
  }
}

export function makeExecutorConfig(input: {
  layout: DevCapabilityLayout;
  repositoryRoot: string;
  backend?: "codex" | "cursor" | "claude";
  processTimeoutMs?: number;
  maxStdoutBytes?: number;
  maxStderrBytes?: number;
}): ExecutorRuntimeConfig {
  return {
    capabilities: executorCapabilitiesFromLayout(input.layout, {
      repositoryKey: TA008_REPO_KEY,
      repositoryRoot: input.repositoryRoot,
    }),
    backend: input.backend ?? "codex",
    codexModel: "test-model",
    cursorModel: "test-cursor-model",
    processTimeoutMs: input.processTimeoutMs ?? 15_000,
    maxStdoutBytes: input.maxStdoutBytes ?? 4_096,
    maxStderrBytes: input.maxStderrBytes ?? 4_096,
    codexExecutable: "codex",
    cursorAgentExecutable: "agent",
    claudeExecutable: "claude",
    ...(input.backend === "claude"
      ? {
          claudeModel: "claude-opus-5-5",
          claudeInvocationModel: "claude-opus-5-5",
          reasoningEffort: "high",
        }
      : {}),
  };
}

export function makeExecutorService(input?: {
  backend?: "codex" | "cursor";
  mode?: string;
  processTimeoutMs?: number;
  maxStdoutBytes?: number;
  maxStderrBytes?: number;
  parentEnv?: NodeJS.ProcessEnv;
}): {
  repoRoot: string;
  headCommit: string;
  storageRoot: string;
  workspaceService: ReturnType<typeof makeWorkspaceService>["service"];
  executor: ExecutorService;
  config: ExecutorRuntimeConfig;
} {
  const { repoRoot, headCommit } = makeGitRepo();
  fs.mkdirSync(path.join(repoRoot, ".agent", "policies"), { recursive: true });
  fs.writeFileSync(
    path.join(repoRoot, ".agent", "policies", "core.md"),
    "# core\n",
    "utf8",
  );
  const { storageRoot, layout, service: workspaceService } =
    makeWorkspaceService(repoRoot);
  const backend = input?.backend ?? "codex";
  const config = makeExecutorConfig({
    layout,
    repositoryRoot: repoRoot,
    backend,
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
  const executor = new ExecutorService({
    config,
    agentExecutor: new FakeNodeAgentExecutor({
      backend,
      ...(input?.mode !== undefined ? { mode: input.mode } : {}),
    }),
    parentEnv: {
      PATH: process.env.PATH,
      HOME: process.env.HOME,
      ...input?.parentEnv,
    },
    modelInvocationProvenanceMode: "test_harness_exempt",
  });
  return {
    repoRoot,
    headCommit,
    storageRoot,
    workspaceService,
    executor,
    config,
  };
}

export function prepareOwnedWorkspace(input: {
  workspaceService: ReturnType<typeof makeWorkspaceService>["service"];
  headCommit: string;
  requestCorrelationId?: string;
}): {
  correlation: string;
  workflowId: string;
  scope: ReturnType<typeof scopeFor>;
  workspaceRef: { __brand: "WorkspaceRef"; id: string };
} {
  const correlation = input.requestCorrelationId ?? newCorrelationId();
  const workflowId = `lewo:v1:${TA008_REPO_KEY}:${TA008_TASK_KEY}`;
  const scope = scopeFor({
    workflowId,
    requestCorrelationId: correlation,
    namespace: TA008_NAMESPACE,
  });
  const workspaceRef = input.workspaceService.prepareWorkspace({
    repositoryKey: TA008_REPO_KEY,
    baseRevision: input.headCommit,
    executionScopeKey: scope,
    taskKey: TA008_TASK_KEY,
    requestCorrelationId: correlation,
  });
  return { correlation, workflowId, scope, workspaceRef };
}

export { newCorrelationId, scopeFor };
