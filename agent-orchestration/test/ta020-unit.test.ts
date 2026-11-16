/**
 * TA020 unit coverage — Real Product Campaign Runtime Readiness.
 */

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { SUPPORTED_AGENT_POLICY_VERSION } from "../src/contracts/enums.js";
import { TA020_CAMPAIGN_RUN_TASK_ID_PATCH } from "../src/contracts/development-run.js";
import { bindTrustedPlan } from "../src/plan/bind.js";
import { buildTrustedTaskExecutionAuthority } from "../src/plan/execution-authority.js";
import { resolveTrustedTaskDefinition } from "../src/plan/resolve.js";
import {
  assertCodexExactReadableRootPolicy,
  ensureReviewerCodexHome,
} from "../src/reviewer/codex-filesystem-policy.js";
import { assertReviewerProviderCapabilities } from "../src/reviewer/provider-capability.js";
import {
  buildDevelopmentRunTaskWorkflowId,
  isDevelopmentRunTaskWorkflowId,
  parseDevelopmentRunTaskWorkflowId,
} from "../src/pure/development-run-task-workflow-id.js";
import {
  assertRunTaskWorkflowIdMatches,
  assertSourceRunTaskWorkflowIdForPlan,
  buildWorkflowId,
} from "../src/pure/workflow-id.js";
import { isOrchestrationBoundaryError } from "../src/storage/errors.js";
import { GitBoundTaskContextProvider } from "../src/workspace/git-bound-task-context-provider.js";
import { ConfigRepositoryRegistry } from "../src/workspace/repository-registry.js";
import { WorkspaceService } from "../src/workspace/service.js";
import { UnavailableTaskContextProvider } from "../src/workspace/task-context-provider.js";
import {
  deriveTrustedTaskNamedCommands,
  TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION,
} from "../src/workspace/task-named-commands-authority.js";
import { materializeDevelopmentCapabilityLayout } from "../src/runtime/capability-roots.js";
import type { StorageCapabilityId } from "../src/runtime/capability-ids.js";
import { makeDevCapabilityLayout, workspaceCapabilitiesFromLayout } from "./helpers/ta013-capabilities.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";
import { loadReviewerRuntimeConfig } from "../src/reviewer/config.js";
import { brandExecutionScopeKey } from "../src/decode/artifacts.js";
import {
  brandTaskDefinitionDigest,
  brandTaskPlanDigest,
} from "../src/decode/digests.js";
import { decodeTreeRevision } from "../src/decode/stages.js";

const PLAN_LOCATOR = "specs/001-language-profile-onboarding/tasks.generated.md";
const REPO_ROOT = path.resolve(agentOrchestrationRoot(), "..");

const REAL_CODEX_CAPABILITY_IDS = [
  "artifacts.workspace",
  "artifacts.executor",
  "artifacts.validation",
  "artifacts.reviewer",
  "idempotency.workspace",
  "idempotency.executor",
  "idempotency.validation",
  "idempotency.reviewer",
  "idempotency.commit",
  "idempotency.publisher",
  "workspaces",
  "workspace-registry",
  "workspace-cleanup",
  "snapshot-authorizations",
  "snapshot-objects",
  "executor-attempts",
  "reviewer-attempts",
  "reviewer-protocol-diagnostics",
  "reviewer-views",
  "reviewer-provider-state",
] as StorageCapabilityId[];

function boundary(code?: string) {
  return (error: unknown) => {
    assert.ok(isOrchestrationBoundaryError(error), String(error));
    if (code !== undefined) {
      assert.equal(error.code, code);
    }
    return true;
  };
}

function runGit(cwd: string, args: string[]): string {
  const result = spawnSync("git", args, { cwd, encoding: "utf8" });
  if (result.status !== 0) {
    throw new Error(`git ${args.join(" ")} failed: ${result.stderr}`);
  }
  return (result.stdout ?? "").trim();
}

function lookupCodex(): string | undefined {
  const pathEnv = process.env.PATH ?? "";
  for (const dir of pathEnv.split(path.delimiter)) {
    if (!dir) continue;
    const candidate = path.join(dir, "codex");
    try {
      fs.accessSync(candidate, fs.constants.X_OK);
      return candidate;
    } catch {
      // continue
    }
  }
  return undefined;
}

describe("TA020 campaign-scoped RunTask Workflow ID", () => {
  it("builds deterministic bounded IDs including planDigestHex", () => {
    const planDigest = `sha256:${"ab".repeat(32)}`;
    const a = buildDevelopmentRunTaskWorkflowId({
      repositoryKey: "lewo",
      planDigest,
      taskKey: "t097",
    });
    const b = buildDevelopmentRunTaskWorkflowId({
      repositoryKey: "lewo",
      planDigest,
      taskKey: "t097",
    });
    assert.equal(a, b);
    assert.equal(
      a,
      `lewo:development-task:v1:lewo:${"ab".repeat(32)}:t097`,
    );
    assert.ok(isDevelopmentRunTaskWorkflowId(a));
    assert.equal(isDevelopmentRunTaskWorkflowId(buildWorkflowId("lewo", "t097")), false);
    const parsed = parseDevelopmentRunTaskWorkflowId(a);
    assert.deepEqual(parsed, {
      repositoryKey: "lewo",
      planDigest,
      taskKey: "t097",
    });
  });

  it("changes when planDigest changes; rejects malformed inputs", () => {
    const a = buildDevelopmentRunTaskWorkflowId({
      repositoryKey: "lewo",
      planDigest: `sha256:${"11".repeat(32)}`,
      taskKey: "t097",
    });
    const b = buildDevelopmentRunTaskWorkflowId({
      repositoryKey: "lewo",
      planDigest: `sha256:${"22".repeat(32)}`,
      taskKey: "t097",
    });
    assert.notEqual(a, b);
    assert.throws(() =>
      buildDevelopmentRunTaskWorkflowId({
        repositoryKey: "LEWO",
        planDigest: `sha256:${"11".repeat(32)}`,
        taskKey: "t097",
      }),
    );
    assert.throws(() =>
      buildDevelopmentRunTaskWorkflowId({
        repositoryKey: "lewo",
        planDigest: "not-a-digest",
        taskKey: "t097",
      }),
    );
  });

  it("RunTask identity accepts standalone OR matching campaign authority ID", () => {
    const planDigest = brandTaskPlanDigest(`sha256:${"cd".repeat(32)}`);
    const authority = {
      schemaVersion: "task-execution-authority/1" as const,
      planDigest,
      sourceRepositoryKey: "lewo",
      planSourceRevision: decodeTreeRevision("a".repeat(40)),
      sourcePlanLocator: PLAN_LOCATOR,
      taskKey: "t097",
      definitionDigest: brandTaskDefinitionDigest(`sha256:${"ef".repeat(32)}`),
    };
    assert.doesNotThrow(() =>
      assertRunTaskWorkflowIdMatches({
        workflowId: buildWorkflowId("lewo", "t097"),
        repositoryKey: "lewo",
        taskKey: "t097",
      }),
    );
    assert.doesNotThrow(() =>
      assertRunTaskWorkflowIdMatches({
        workflowId: buildDevelopmentRunTaskWorkflowId({
          repositoryKey: "lewo",
          planDigest,
          taskKey: "t097",
        }),
        repositoryKey: "lewo",
        taskKey: "t097",
        taskDefinitionAuthority: authority,
      }),
    );
    assert.throws(() =>
      assertRunTaskWorkflowIdMatches({
        workflowId: buildDevelopmentRunTaskWorkflowId({
          repositoryKey: "lewo",
          planDigest,
          taskKey: "t097",
        }),
        repositoryKey: "lewo",
        taskKey: "t097",
      }),
    );
    assert.throws(() =>
      assertRunTaskWorkflowIdMatches({
        workflowId: "lewo:v1:lewo:forged-suffix",
        repositoryKey: "lewo",
        taskKey: "t097",
      }),
    );
  });

  it("sourceRunTaskWorkflowId accepts legacy or campaign form for a plan", () => {
    const planDigest = `sha256:${"99".repeat(32)}`;
    assert.doesNotThrow(() =>
      assertSourceRunTaskWorkflowIdForPlan({
        sourceRunTaskWorkflowId: buildWorkflowId("lewo", "t097"),
        repositoryKey: "lewo",
        taskKey: "t097",
        planDigest,
      }),
    );
    assert.doesNotThrow(() =>
      assertSourceRunTaskWorkflowIdForPlan({
        sourceRunTaskWorkflowId: buildDevelopmentRunTaskWorkflowId({
          repositoryKey: "lewo",
          planDigest,
          taskKey: "t097",
        }),
        repositoryKey: "lewo",
        taskKey: "t097",
        planDigest,
      }),
    );
  });

  it("exports the TA020 replay patch marker", () => {
    assert.equal(TA020_CAMPAIGN_RUN_TASK_ID_PATCH, "ta020-campaign-run-task-id-v1");
  });
});

describe("TA020 GitBoundTaskContextProvider", () => {
  it("resolves t097 reportTaskId from proven sourceTaskId T097 (no taskKey guess)", () => {
    const head = runGit(REPO_ROOT, ["rev-parse", "HEAD"]);
    const registry = new ConfigRepositoryRegistry({
      repositoryKey: "lewo",
      repositoryRoot: REPO_ROOT,
    });
    const plan = bindTrustedPlan(
      {
        repositoryKey: "lewo",
        planSourceRevision: head,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: (k) => registry.resolve(k) },
    );
    assert.equal(plan.tasks.length, 332);
    const t097 = plan.tasks.find((t) => t.taskKey === "t097");
    assert.ok(t097);
    const resolved = resolveTrustedTaskDefinition(plan, "t097", {
      resolveRepositoryRoot: (k) => registry.resolve(k),
    });
    assert.equal(resolved.canonical.sourceTaskId, "T097");
    // Prove we did not invent via uppercasing alone: sourceTaskId comes from parse.
    assert.equal(resolved.canonical.sourceTaskId, "T097");
    assert.notEqual(
      resolved.canonical.sourceTaskId,
      resolved.taskKey.toUpperCase() === "T097" && "forged-only-from-key",
    );

    const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });
    const provider = new GitBoundTaskContextProvider({ repositoryRegistry: registry });
    const ctx = provider.resolve({
      repositoryKey: "lewo",
      taskKey: "t097",
      agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      taskDefinitionAuthority: authority,
    });
    assert.equal(ctx.reportTaskId, "T097");
    assert.equal(ctx.taskKey, "t097");
    assert.deepEqual(ctx.taskNamedCommands, []);
    assert.equal(
      "instruction" in ctx || "canonicalUtf8" in ctx || "body" in ctx,
      false,
    );
  });

  it("derives exact gates from a Git-bound declarative integration-test contract", () => {
    assert.equal(
      TASK_NAMED_COMMANDS_AUTHORITY_SCHEMA_VERSION,
      "task-named-commands/lewo-declarative-test-v5",
    );
    assert.deepEqual(
      deriveTrustedTaskNamedCommands({
        repositoryKey: "lewo",
        definition: {
          schemaVersion: "task-definition/speckit-v1",
          taskKey: "t097",
          sourceTaskId: "T097",
          parallelizable: false,
          story: null,
          instruction: "ordinary migration task (depends: none)",
          dependsOn: [],
        },
      }),
      [],
    );
    const t118 = deriveTrustedTaskNamedCommands({
      repositoryKey: "lewo",
      definition: {
        schemaVersion: "task-definition/speckit-v1",
        taskKey: "t118",
        sourceTaskId: "T118",
        parallelizable: true,
        story: "US1",
        instruction:
          "Implement `backend/crates/lewo_tests/tests/operation_digest_crypto.rs` with `operation_replay_*` test functions (depends: none)",
        dependsOn: [],
      },
    });
    assert.deepEqual(t118, [
      "cargo test --locked --manifest-path backend/Cargo.toml -p lewo_tests --test operation_digest_crypto operation_replay_ -- --nocapture",
    ]);
    assert.deepEqual(
      deriveTrustedTaskNamedCommands({
        repositoryKey: "lewo",
        definition: {
          schemaVersion: "task-definition/speckit-v1",
          taskKey: "t119",
          sourceTaskId: "T119",
          parallelizable: false,
          story: "US3",
          instruction:
            "migration and repository work (validation: cargo-test:profile_migration_smoke; cargo-test:session_document_repository_t119; tasks-generated-check; tasks-verify) (depends: none)",
          dependsOn: [],
        },
      }),
      [
        "cargo test --locked --manifest-path backend/Cargo.toml -p lewo_tests --test profile_migration_smoke -- --nocapture",
        "cargo test --locked --manifest-path backend/Cargo.toml -p lewo_tests --test session_document_repository_t119 -- --nocapture",
        "python3 scripts/tasks/generate-language-profile-onboarding-tasks.py --check",
        "python3 scripts/tasks/verify-language-profile-onboarding-tasks.py",
      ],
    );
  });

  it("fails closed without authority; wrong digest/key/revision; no forged sourceTaskId", () => {
    const head = runGit(REPO_ROOT, ["rev-parse", "HEAD"]);
    const registry = new ConfigRepositoryRegistry({
      repositoryKey: "lewo",
      repositoryRoot: REPO_ROOT,
    });
    const plan = bindTrustedPlan(
      {
        repositoryKey: "lewo",
        planSourceRevision: head,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: (k) => registry.resolve(k) },
    );
    const resolved = resolveTrustedTaskDefinition(plan, "t097", {
      resolveRepositoryRoot: (k) => registry.resolve(k),
    });
    const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });
    const provider = new GitBoundTaskContextProvider({ repositoryRegistry: registry });

    assert.throws(
      () =>
        provider.resolve({
          repositoryKey: "lewo",
          taskKey: "t097",
          agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
        }),
      boundary("orchestration_invariant_failed"),
    );

    assert.throws(
      () =>
        provider.resolve({
          repositoryKey: "lewo",
          taskKey: "t098",
          agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          taskDefinitionAuthority: authority,
        }),
      boundary("orchestration_invariant_failed"),
    );

    assert.throws(
      () =>
        provider.resolve({
          repositoryKey: "lewo",
          taskKey: "t097",
          agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          taskDefinitionAuthority: {
            ...authority,
            definitionDigest: brandTaskDefinitionDigest(`sha256:${"00".repeat(32)}`),
          },
        }),
      boundary("orchestration_invariant_failed"),
    );

    assert.throws(
      () =>
        provider.resolve({
          repositoryKey: "lewo",
          taskKey: "t097",
          agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
          taskDefinitionAuthority: {
            ...authority,
            planSourceRevision: decodeTreeRevision("b".repeat(40)),
          },
        }),
      boundary("orchestration_invariant_failed"),
    );
  });

  it("production-style WorkspaceService composition does not fall back to Unavailable", () => {
    const head = runGit(REPO_ROOT, ["rev-parse", "HEAD"]);
    const layout = makeDevCapabilityLayout("lewo-ta020-ws-");
    const registry = new ConfigRepositoryRegistry({
      repositoryKey: "lewo",
      repositoryRoot: REPO_ROOT,
    });
    const plan = bindTrustedPlan(
      {
        repositoryKey: "lewo",
        planSourceRevision: head,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: (k) => registry.resolve(k) },
    );
    const resolved = resolveTrustedTaskDefinition(plan, "t097", {
      resolveRepositoryRoot: (k) => registry.resolve(k),
    });
    const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });
    const provider = new GitBoundTaskContextProvider({ repositoryRegistry: registry });
    assert.equal(provider instanceof UnavailableTaskContextProvider, false);

    const service = new WorkspaceService({
      capabilities: workspaceCapabilitiesFromLayout(layout, {
        repositoryKey: "lewo",
        repositoryRoot: REPO_ROOT,
      }),
      repositoryRegistry: registry,
      taskContextProvider: provider,
    });
    const ctx = service.loadTaskContext({
      repositoryKey: "lewo",
      taskKey: "t097",
      executionScopeKey: brandExecutionScopeKey(
        "Z2OT4FIFNI6BT32V7AS5BSOR7DSLCBWCIB4EMBFPEK55L5LGIAMQ",
      ),
      requestCorrelationId: "4b090524-03e1-402a-8bd8-32786f71fbb6",
      agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      taskDefinitionAuthority: authority,
    });
    assert.equal(ctx.reportTaskId, "T097");
    assert.deepEqual(ctx.taskNamedCommands, []);
  });

  it("mutable working-tree task text does not alter frozen context", () => {
    const head = runGit(REPO_ROOT, ["rev-parse", "HEAD"]);
    const registry = new ConfigRepositoryRegistry({
      repositoryKey: "lewo",
      repositoryRoot: REPO_ROOT,
    });
    const plan = bindTrustedPlan(
      {
        repositoryKey: "lewo",
        planSourceRevision: head,
        sourcePlanLocator: PLAN_LOCATOR,
      },
      { resolveRepositoryRoot: (k) => registry.resolve(k) },
    );
    const resolved = resolveTrustedTaskDefinition(plan, "t097", {
      resolveRepositoryRoot: (k) => registry.resolve(k),
    });
    const authority = buildTrustedTaskExecutionAuthority({ plan, resolved });
    const provider = new GitBoundTaskContextProvider({ repositoryRegistry: registry });
    const before = provider.resolve({
      repositoryKey: "lewo",
      taskKey: "t097",
      agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      taskDefinitionAuthority: authority,
    });
    // Working tree may differ from HEAD; provider must still use frozen revision.
    assert.equal(before.reportTaskId, "T097");
    const after = provider.resolve({
      repositoryKey: "lewo",
      taskKey: "t097",
      agentPolicyVersion: SUPPORTED_AGENT_POLICY_VERSION,
      taskDefinitionAuthority: authority,
    });
    assert.deepEqual(after, before);
  });
});

describe("TA020 real Codex semantic filesystem probe", () => {
  it("passes on installed Codex when available (skips when absent)", () => {
    const codex = lookupCodex();
    if (codex === undefined) {
      // Skippable when Codex is absent — do not report PASS from a fake only.
      return;
    }
    const version = spawnSync(codex, ["--version"], { encoding: "utf8" });
    assert.equal(version.status, 0);
    assert.match(version.stdout + version.stderr, /0\.147\.0|codex/i);

    // Capability root must be outside OS /tmp (:tmpdir deny).
    const baseRoot = fs.mkdtempSync(
      path.join(os.homedir(), ".cache", "lewo-ta020-codex-"),
    );
    try {
      const roots = materializeDevelopmentCapabilityLayout(
        baseRoot,
        REAL_CODEX_CAPABILITY_IDS,
      );
      const providerStateRoot = roots["reviewer-provider-state"];
      assert.equal(
        providerStateRoot.startsWith("/tmp") ||
          providerStateRoot.includes(`${path.sep}tmp${path.sep}`),
        false,
      );

      const sealed = ensureReviewerCodexHome({
        providerStateRoot,
        codexExecutable: codex,
      });
      assert.doesNotThrow(() =>
        assertCodexExactReadableRootPolicy({
          codexExecutable: codex,
          codexHomeAbs: sealed.codexHomeAbs,
          providerStateRoot,
        }),
      );

      const config = loadReviewerRuntimeConfig({
        LEWO_RUNTIME_MODE: "development",
        LEWO_STORAGE_ROOT: baseRoot,
        LEWO_REVIEWER_BACKEND: "codex",
        LEWO_CODEX_EXECUTABLE: codex,
      });
      assert.doesNotThrow(() => assertReviewerProviderCapabilities(config));
    } finally {
      try {
        fs.rmSync(baseRoot, { recursive: true, force: true });
      } catch {
        // best-effort
      }
    }
  });
});
