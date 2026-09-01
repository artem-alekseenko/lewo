/**
 * TA016 production ExecutorService frozen-definition proof.
 *
 * Goes through ExecutorService.runExecutor / runCorrection (not instruction
 * builders alone). Authority binds revision A (FROZEN); working tree / tip B
 * carries MUTATED — provider instruction must use FROZEN only.
 */

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { SUPPORTED_AGENT_POLICY_VERSION } from "../src/contracts/enums.js";
import type { AgentExecutor, ProviderInvocation } from "../src/executor/providers/types.js";
import { ExecutorService } from "../src/executor/service.js";
import { runAgentProcess } from "../src/executor/process.js";
import {
  bindTrustedPlanWithRegistry,
  buildTrustedTaskExecutionAuthority,
  resolveTrustedTaskDefinition,
} from "../src/plan/index.js";
import { FilesystemArtifactStore } from "../src/storage/filesystem-artifact-store.js";
import { ConfigRepositoryRegistry } from "../src/workspace/repository-registry.js";
import {
  FakeNodeAgentExecutor,
  makeExecutorConfig,
  TA008_NAMESPACE,
} from "./helpers/ta008-fixtures.js";
import { makeWorkspaceService } from "./helpers/ta007-fixtures.js";
import { executorCapabilitiesFromLayout } from "./helpers/ta013-capabilities.js";

const REPO_KEY = "demo-repo";
const TASK_KEY = "t001";
const PLAN_LOCATOR = "specs/demo/tasks.md";
const FROZEN = "TA016_FROZEN_DEF_SENTINEL_9f3a2c";
const MUTATED = "TA016_MUTATED_DEF_SENTINEL_7b1e4d";

function runGit(cwd: string, args: string[]): string {
  const result = spawnSync("git", args, { cwd, encoding: "utf8" });
  if (result.status !== 0) {
    throw new Error(
      `git ${args.join(" ")} failed: ${result.stderr || result.stdout}`,
    );
  }
  return (result.stdout ?? "").trim();
}

function makeFrozenMutatedPlanRepo(): {
  repoRoot: string;
  planSourceRevision: string;
  tipRevision: string;
  registry: ConfigRepositoryRegistry;
} {
  const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta016-exec-"));
  runGit(repoRoot, ["init"]);
  runGit(repoRoot, ["config", "user.email", "ta016@example.test"]);
  runGit(repoRoot, ["config", "user.name", "TA016"]);
  runGit(repoRoot, ["checkout", "-b", "main"]);

  const abs = path.join(repoRoot, PLAN_LOCATOR);
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  fs.writeFileSync(
    abs,
    `# Tasks\n\n## Phase 1: Test\n\n- [ ] T001 Frozen task ${FROZEN} (depends: none)\n`,
    "utf8",
  );
  runGit(repoRoot, ["add", "-A"]);
  runGit(repoRoot, ["commit", "-m", "plan A frozen"]);
  const planSourceRevision = runGit(repoRoot, ["rev-parse", "HEAD"]);

  fs.writeFileSync(
    abs,
    `# Tasks\n\n## Phase 1: Test\n\n- [ ] T001 Frozen task ${MUTATED} (depends: none)\n`,
    "utf8",
  );
  runGit(repoRoot, ["add", "-A"]);
  runGit(repoRoot, ["commit", "-m", "plan B mutated tip"]);
  const tipRevision = runGit(repoRoot, ["rev-parse", "HEAD"]);

  const registry = new ConfigRepositoryRegistry({
    repositoryKey: REPO_KEY,
    repositoryRoot: repoRoot,
  });
  return { repoRoot, planSourceRevision, tipRevision, registry };
}

function capturingExecutor(backend: "codex" | "cursor" = "codex"): {
  agent: AgentExecutor;
  instructions: string[];
} {
  const instructions: string[] = [];
  const inner = new FakeNodeAgentExecutor({ backend, mode: "draft_ready" });
  const agent: AgentExecutor = {
    backend: inner.backend,
    buildInvocation(input): ProviderInvocation {
      instructions.push(input.instruction);
      return inner.buildInvocation(input);
    },
  };
  return { agent, instructions };
}

describe("TA016 production ExecutorService frozen definition", () => {
  it("J — runExecutor provider instruction uses FROZEN, never MUTATED", async () => {
    const { repoRoot, planSourceRevision, tipRevision, registry } =
      makeFrozenMutatedPlanRepo();
    assert.notEqual(planSourceRevision, tipRevision);

    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const resolved = resolveTrustedTaskDefinition(plan, TASK_KEY, {
      resolveRepositoryRoot: (key) => registry.resolve(key),
    });
    const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });
    assert.match(resolved.canonicalUtf8, new RegExp(FROZEN));
    assert.doesNotMatch(resolved.canonicalUtf8, new RegExp(MUTATED));

    const { layout, service: workspaceService } = makeWorkspaceService(repoRoot);
    const config = {
      ...makeExecutorConfig({
        layout,
        repositoryRoot: repoRoot,
      }),
      capabilities: executorCapabilitiesFromLayout(layout, {
        repositoryKey: REPO_KEY,
        repositoryRoot: repoRoot,
      }),
    };
    const { agent, instructions } = capturingExecutor();
    const executor = new ExecutorService({
      modelInvocationProvenanceMode: "test_harness_exempt",
      config,
      agentExecutor: agent,
      runProcess: runAgentProcess,
    });

    const { deriveExecutionScopeKey } = await import(
      "../src/pure/execution-scope.js"
    );
    const correlation = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    const workflowId = `lewo:v1:${REPO_KEY}:${TASK_KEY}`;
    const scope = deriveExecutionScopeKey({
      namespace: TA008_NAMESPACE,
      workflowId,
      requestCorrelationId: correlation,
    });
    const workspaceRef = workspaceService.prepareWorkspace({
      repositoryKey: REPO_KEY,
      baseRevision: tipRevision,
      executionScopeKey: scope,
      taskKey: TASK_KEY,
      requestCorrelationId: correlation,
    });

    const result = await executor.runExecutor({
      workspaceRef,
      executionScopeKey: scope,
      taskKey: TASK_KEY,
      requestCorrelationId: correlation,
      logicalImplementationAttempt: 0,
      renderAttempt: 0,
      agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      taskDefinitionAuthority: authority,
    });
    assert.equal(result.kind, "draft_ready");
    assert.equal(instructions.length, 1);
    assert.match(instructions[0]!, new RegExp(FROZEN));
    assert.doesNotMatch(instructions[0]!, new RegExp(MUTATED));
    assert.match(instructions[0]!, /TRUSTED FROZEN TASK DEFINITION/);
  });

  it("K — runCorrection provider instruction uses FROZEN, never MUTATED", async () => {
    const { repoRoot, planSourceRevision, tipRevision, registry } =
      makeFrozenMutatedPlanRepo();

    const plan = bindTrustedPlanWithRegistry(
      {
        repositoryKey: REPO_KEY,
        planSourceRevision,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      registry,
    );
    const resolved = resolveTrustedTaskDefinition(plan, TASK_KEY, {
      resolveRepositoryRoot: (key) => registry.resolve(key),
    });
    const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });

    const { layout, service: workspaceService } = makeWorkspaceService(repoRoot);
    const config = {
      ...makeExecutorConfig({
        layout,
        repositoryRoot: repoRoot,
      }),
      capabilities: executorCapabilitiesFromLayout(layout, {
        repositoryKey: REPO_KEY,
        repositoryRoot: repoRoot,
      }),
    };
    const { agent, instructions } = capturingExecutor();
    const executor = new ExecutorService({
      modelInvocationProvenanceMode: "test_harness_exempt",
      config,
      agentExecutor: agent,
      runProcess: runAgentProcess,
    });

    const { deriveExecutionScopeKey } = await import(
      "../src/pure/execution-scope.js"
    );
    const correlation = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    const workflowId = `lewo:v1:${REPO_KEY}:${TASK_KEY}`;
    const scope = deriveExecutionScopeKey({
      namespace: TA008_NAMESPACE,
      workflowId,
      requestCorrelationId: correlation,
    });
    const workspaceRef = workspaceService.prepareWorkspace({
      repositoryKey: REPO_KEY,
      baseRevision: tipRevision,
      executionScopeKey: scope,
      taskKey: TASK_KEY,
      requestCorrelationId: correlation,
    });

    const store = new FilesystemArtifactStore(config.capabilities.artifacts);
    const validationResult = store.publish({
      executionScopeKey: scope,
      logicalIdentity: "validation-result",
      bytes: new TextEncoder().encode('{"kind":"failed_domain"}'),
    });
    const priorDraft = store.publish({
      executionScopeKey: scope,
      logicalIdentity: "prior-draft",
      bytes: new TextEncoder().encode("# draft"),
    });

    const result = await executor.runCorrection({
      workspaceRef,
      executionScopeKey: scope,
      taskKey: TASK_KEY,
      requestCorrelationId: correlation,
      logicalImplementationAttempt: 1,
      renderAttempt: 0,
      agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      trigger: {
        kind: "validation_failed",
        validationResult,
        priorDraft,
      },
      taskDefinitionAuthority: authority,
    });
    assert.equal(result.kind, "draft_ready");
    assert.equal(instructions.length, 1);
    assert.match(instructions[0]!, new RegExp(FROZEN));
    assert.doesNotMatch(instructions[0]!, new RegExp(MUTATED));
    assert.match(instructions[0]!, /TRUSTED FROZEN TASK DEFINITION/);
    assert.match(instructions[0]!, /CORRECTION MODE/);
  });
});
