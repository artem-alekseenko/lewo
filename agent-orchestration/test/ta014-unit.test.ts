import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import {
  AUTHORIZED_RERUN_OPEN_STATUSES,
  AUTHORIZED_RERUN_TERMINAL_STATUSES,
  AUTHORIZED_RERUN_WORKFLOW_START_ID_POLICIES,
  AuthorizeRerunRejectionError,
  authorizeRerun,
  classifyPriorExecutionStatus,
  isAuthorizeRerunRejectionError,
} from "../src/client/authorize-rerun.js";
import { parseAuthorizeRerunCliArgv } from "../src/client/authorize-rerun-cli.js";
import {
  loadAuthorizedRerunBaseAuthority,
  resolveTrustedBaseRevision,
} from "../src/client/rerun-base-authority.js";
import {
  ORDINARY_WORKFLOW_START_ID_POLICIES,
  startRunTaskWorkflow,
} from "../src/client/start.js";
import { DecodeError } from "../src/decode/errors.js";
import { decodeAuthorizeRerunRequest } from "../src/decode/authorize-rerun.js";
import { StartRejectionError } from "../src/contracts/start-rejection.js";
import { SUPPORTED_ORCHESTRATION_POLICY_VERSION } from "../src/contracts/enums.js";
import { deriveExecutionScopeKey } from "../src/pure/execution-scope.js";
import { buildWorkflowId } from "../src/pure/workflow-id.js";
import {
  FilesystemLocalIdempotencyStore,
} from "../src/storage/local-idempotency-store.js";
import { makeTempStorageRoot } from "../src/storage/atomic-file.js";
import { brandActivityInputDigest } from "../src/decode/digests.js";
import { isOrchestrationBoundaryError } from "../src/storage/errors.js";
import { makeGitRepo } from "./helpers/ta007-fixtures.js";
import { WorkflowExecutionAlreadyStartedError } from "@temporalio/client";

const POLICY = {
  orchestrationPolicyVersion: SUPPORTED_ORCHESTRATION_POLICY_VERSION,
  policyVersion: "1.0.0",
} as const;

const FIXED_CORRELATION = "aaaaaaaa-bbbb-4ccc-8ddd-111111111111";
const FIXED_CORRELATION_2 = "bbbbbbbb-cccc-4ddd-8eee-222222222222";

function runGit(cwd: string, args: string[]): string {
  const result = spawnSync("git", args, { cwd, encoding: "utf8" });
  if (result.status !== 0) {
    throw new Error(
      `git ${args.join(" ")} failed: ${result.stderr || result.stdout}`,
    );
  }
  return (result.stdout ?? "").trim();
}

function digest(hexPair = "aa"): ReturnType<typeof brandActivityInputDigest> {
  return brandActivityInputDigest(`sha256:${hexPair.repeat(32)}`);
}

describe("TA014 ordinary start regression (A)", () => {
  it("keeps REJECT_DUPLICATE / FAIL on ordinary start; ALLOW_DUPLICATE only on rerun", () => {
    assert.deepEqual(ORDINARY_WORKFLOW_START_ID_POLICIES, {
      workflowIdConflictPolicy: "FAIL",
      workflowIdReusePolicy: "REJECT_DUPLICATE",
    });
    assert.deepEqual(AUTHORIZED_RERUN_WORKFLOW_START_ID_POLICIES, {
      workflowIdConflictPolicy: "FAIL",
      workflowIdReusePolicy: "ALLOW_DUPLICATE",
    });
    assert.notEqual(
      ORDINARY_WORKFLOW_START_ID_POLICIES.workflowIdReusePolicy,
      AUTHORIZED_RERUN_WORKFLOW_START_ID_POLICIES.workflowIdReusePolicy,
    );
  });

  it("ordinary start path still uses REJECT_DUPLICATE options when calling Temporal", async () => {
    let captured: Record<string, unknown> | undefined;
    const client = {
      workflow: {
        start: async (_name: string, options: Record<string, unknown>) => {
          captured = options;
          return {
            workflowId: "lewo:v1:demo-repo:demo-task",
            firstExecutionRunId: "run-ordinary-1",
          };
        },
      },
    };
    await startRunTaskWorkflow(
      client as never,
      { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
      {
        repositoryKey: "demo-repo",
        taskKey: "demo-task",
        baseRevision: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        requestCorrelationId: FIXED_CORRELATION,
        ...POLICY,
      },
    );
    assert.equal(captured?.workflowIdReusePolicy, "REJECT_DUPLICATE");
    assert.equal(captured?.workflowIdConflictPolicy, "FAIL");
  });
});

describe("TA014 decoder / caller authority rejection (D)", () => {
  it("accepts the closed authorizeRerun field set", () => {
    const decoded = decodeAuthorizeRerunRequest({
      repositoryKey: "demo-repo",
      taskKey: "demo-task",
      ...POLICY,
    });
    assert.equal(decoded.repositoryKey, "demo-repo");
    assert.equal(decoded.taskKey, "demo-task");
    assert.equal(decoded.orchestrationPolicyVersion, SUPPORTED_ORCHESTRATION_POLICY_VERSION);
  });

  it("rejects legacy orchestrationPolicyVersion 1.0.0 as new-start authority", () => {
    assert.throws(
      () =>
        decodeAuthorizeRerunRequest({
          repositoryKey: "demo-repo",
          taskKey: "demo-task",
          orchestrationPolicyVersion: "1.0.0",
          policyVersion: "1.0.0",
        }),
      (error: unknown) =>
        error instanceof StartRejectionError &&
        error.code === "unknown_orchestration_policy_version",
    );
  });

  it("rejects caller-supplied requestCorrelationId", () => {
    assert.throws(
      () =>
        decodeAuthorizeRerunRequest({
          repositoryKey: "demo-repo",
          taskKey: "demo-task",
          requestCorrelationId: FIXED_CORRELATION,
          ...POLICY,
        }),
      (error: unknown) =>
        error instanceof DecodeError &&
        error.message.includes("forbidden field requestCorrelationId"),
    );
  });

  it("rejects caller-supplied baseRevision / SHA", () => {
    assert.throws(
      () =>
        decodeAuthorizeRerunRequest({
          repositoryKey: "demo-repo",
          taskKey: "demo-task",
          baseRevision: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
          ...POLICY,
        }),
      (error: unknown) =>
        error instanceof DecodeError &&
        error.message.includes("forbidden field baseRevision"),
    );
  });

  it("rejects caller-supplied alternate targetRef", () => {
    assert.throws(
      () =>
        decodeAuthorizeRerunRequest({
          repositoryKey: "demo-repo",
          taskKey: "demo-task",
          targetRef: "refs/heads/attacker",
          ...POLICY,
        }),
      (error: unknown) =>
        error instanceof DecodeError &&
        error.message.includes("forbidden field targetRef"),
    );
  });

  it("rejects unknown fields", () => {
    assert.throws(
      () =>
        decodeAuthorizeRerunRequest({
          repositoryKey: "demo-repo",
          taskKey: "demo-task",
          ...POLICY,
          extra: "nope",
        }),
      (error: unknown) =>
        error instanceof DecodeError && error.message.includes("unknown field"),
    );
  });
});

describe("TA014 CLI exact flag boundary", () => {
  const validArgv = [
    "--repository-key",
    "demo-repo",
    "--task-key",
    "demo-task",
    "--orchestration-policy-version",
    "1.0.0",
    "--policy-version",
    "1.0.0",
  ];

  it("accepts the exact allowed flag set", () => {
    const parsed = parseAuthorizeRerunCliArgv(validArgv);
    assert.deepEqual(parsed, {
      repositoryKey: "demo-repo",
      taskKey: "demo-task",
      orchestrationPolicyVersion: "1.0.0",
      policyVersion: "1.0.0",
    });
  });

  it("rejects arbitrary unknown flags before Temporal start", () => {
    assert.throws(
      () => parseAuthorizeRerunCliArgv([...validArgv, "--foo", "bar"]),
      (error: unknown) =>
        error instanceof Error && error.message === "unknown flag --foo",
    );
  });

  for (const flag of [
    "request-correlation-id",
    "base-revision",
    "target-ref",
    "workflow-id",
    "run-id",
    "repository-root",
  ] as const) {
    it(`rejects caller authority flag --${flag}`, () => {
      assert.throws(
        () =>
          parseAuthorizeRerunCliArgv([
            ...validArgv,
            `--${flag}`,
            "attacker-value",
          ]),
        (error: unknown) =>
          error instanceof Error &&
          error.message === `unknown flag --${flag}`,
      );
    });
  }
});

describe("TA014 prior-execution status allowlist", () => {
  for (const status of AUTHORIZED_RERUN_TERMINAL_STATUSES) {
    it(`classifies ${status} as terminal (eligible)`, () => {
      assert.deepEqual(classifyPriorExecutionStatus(status), {
        kind: "terminal",
        status,
      });
    });
  }

  for (const status of AUTHORIZED_RERUN_OPEN_STATUSES) {
    it(`classifies ${status} as open (reject)`, () => {
      assert.deepEqual(classifyPriorExecutionStatus(status), {
        kind: "open",
        status,
      });
    });
  }

  for (const status of ["UNKNOWN", "UNSPECIFIED"] as const) {
    it(`classifies ${status} as unclassifiable`, () => {
      assert.deepEqual(classifyPriorExecutionStatus(status), {
        kind: "unclassifiable",
        status,
      });
    });
  }

  it("classifies synthetic future status as unclassifiable", () => {
    // Test-only cast: future Temporal status must not silently authorize rerun.
    const future = "FUTURE_STATUS_NOT_IN_SDK" as string;
    assert.deepEqual(classifyPriorExecutionStatus(future), {
      kind: "unclassifiable",
      status: future,
    });
  });
});

describe("TA014 base revision authority (E, F)", () => {
  it("resolves tip of configured target ref (scenario tip A)", () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const authority = loadAuthorizedRerunBaseAuthority({
      LEWO_REPOSITORY_KEY: "demo-repo",
      LEWO_REPOSITORY_ROOT: repoRoot,
      LEWO_COMMIT_TARGET_REF: "refs/heads/main",
    });
    const tip = resolveTrustedBaseRevision({
      authority,
      repositoryKey: "demo-repo",
    });
    assert.equal(tip, headCommit);
  });

  it("resolves moved tip after trusted commit advances A→B (scenario tip B)", () => {
    const { repoRoot, headCommit: tipA } = makeGitRepo();
    fs.writeFileSync(path.join(repoRoot, "next.txt"), "advance\n", "utf8");
    runGit(repoRoot, ["add", "next.txt"]);
    runGit(repoRoot, ["commit", "-m", "advance"]);
    const tipB = runGit(repoRoot, ["rev-parse", "HEAD"]);
    assert.notEqual(tipA, tipB);

    const authority = loadAuthorizedRerunBaseAuthority({
      LEWO_REPOSITORY_KEY: "demo-repo",
      LEWO_REPOSITORY_ROOT: repoRoot,
      LEWO_COMMIT_TARGET_REF: "refs/heads/main",
    });
    const tip = resolveTrustedBaseRevision({
      authority,
      repositoryKey: "demo-repo",
    });
    assert.equal(tip, tipB);
  });

  it("fails closed on unknown repositoryKey", () => {
    const { repoRoot } = makeGitRepo();
    const authority = loadAuthorizedRerunBaseAuthority({
      LEWO_REPOSITORY_KEY: "demo-repo",
      LEWO_REPOSITORY_ROOT: repoRoot,
      LEWO_COMMIT_TARGET_REF: "refs/heads/main",
    });
    assert.throws(
      () =>
        resolveTrustedBaseRevision({
          authority,
          repositoryKey: "other-repo",
        }),
      (error: unknown) =>
        isOrchestrationBoundaryError(error) &&
        error.message.includes("unknown or mismatched repositoryKey"),
    );
  });

  it("fails closed when configured target ref is absent", () => {
    const { repoRoot } = makeGitRepo();
    const authority = loadAuthorizedRerunBaseAuthority({
      LEWO_REPOSITORY_KEY: "demo-repo",
      LEWO_REPOSITORY_ROOT: repoRoot,
      LEWO_COMMIT_TARGET_REF: "refs/heads/does-not-exist",
    });
    assert.throws(
      () =>
        resolveTrustedBaseRevision({
          authority,
          repositoryKey: "demo-repo",
        }),
      (error: unknown) =>
        isOrchestrationBoundaryError(error) &&
        error.message.includes("absent or does not resolve"),
    );
  });

  it("fails closed when repository binding is missing", () => {
    assert.throws(
      () =>
        loadAuthorizedRerunBaseAuthority({
          LEWO_COMMIT_TARGET_REF: "refs/heads/main",
        }),
      (error: unknown) =>
        isOrchestrationBoundaryError(error) &&
        error.message.includes("LEWO_REPOSITORY_KEY must be set"),
    );
  });

  it("fails closed when repository path is not a git repo", () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-not-git-"));
    assert.throws(
      () =>
        loadAuthorizedRerunBaseAuthority({
          LEWO_REPOSITORY_KEY: "demo-repo",
          LEWO_REPOSITORY_ROOT: dir,
          LEWO_COMMIT_TARGET_REF: "refs/heads/main",
        }),
      (error: unknown) =>
        isOrchestrationBoundaryError(error) &&
        error.message.includes("must be a Git repository"),
    );
  });
});

describe("TA014 authorizeRerun Client unit (B, C, G, H)", () => {
  it("happy path: fresh correlation, new scope, tip base, audit linkage, ALLOW_DUPLICATE", async () => {
    const { repoRoot, headCommit } = makeGitRepo();
    const authority = loadAuthorizedRerunBaseAuthority({
      LEWO_REPOSITORY_KEY: "demo-repo",
      LEWO_REPOSITORY_ROOT: repoRoot,
      LEWO_COMMIT_TARGET_REF: "refs/heads/main",
    });

    let startOptions: Record<string, unknown> | undefined;
    const client = {
      workflow: {
        getHandle: () => ({
          describe: async () => ({
            runId: "previous-closed-run",
            status: { name: "COMPLETED" },
          }),
        }),
        start: async (_name: string, options: Record<string, unknown>) => {
          startOptions = options;
          return {
            workflowId: "lewo:v1:demo-repo:demo-task",
            firstExecutionRunId: "new-rerun-run",
          };
        },
      },
    };

    const result = await authorizeRerun(
      client as never,
      { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
      {
        repositoryKey: "demo-repo",
        taskKey: "demo-task",
        ...POLICY,
      },
      {
        baseAuthority: authority,
        generateRequestCorrelationId: () => FIXED_CORRELATION,
      },
    );

    assert.equal(result.workflowId, "lewo:v1:demo-repo:demo-task");
    assert.equal(result.runId, "new-rerun-run");
    assert.equal(result.requestCorrelationId, FIXED_CORRELATION);
    assert.equal(result.baseRevision, headCommit);
    assert.equal(startOptions?.workflowIdReusePolicy, "ALLOW_DUPLICATE");
    assert.equal(startOptions?.workflowIdConflictPolicy, "FAIL");

    const args = startOptions?.args as unknown[];
    const input = args?.[0] as {
      requestCorrelationId: string;
      baseRevision: string;
    };
    assert.equal(input.requestCorrelationId, FIXED_CORRELATION);
    assert.equal(input.baseRevision, headCommit);

    assert.equal(result.audit.action, "authorizeRerun");
    assert.equal(result.audit.previousRunId, "previous-closed-run");
    assert.equal(result.audit.newRunId, "new-rerun-run");
    assert.equal(result.audit.requestCorrelationId, FIXED_CORRELATION);
    assert.equal(result.audit.baseRevision, headCommit);
    assert.equal(result.audit.configuredTargetRef, "refs/heads/main");
    assert.equal(result.audit.repositoryKey, "demo-repo");
    assert.equal(result.audit.taskKey, "demo-task");
    // Run IDs are observational only — executionScopeKey derives from correlation.
    const expectedScope = deriveExecutionScopeKey({
      namespace: "lewo-agent-dev",
      workflowId: result.workflowId,
      requestCorrelationId: FIXED_CORRELATION,
    });
    assert.equal(result.executionScopeKey, expectedScope);
    assert.equal(result.audit.executionScopeKey, expectedScope);
  });

  it("rejects open prior execution without starting (typed execution_open)", async () => {
    const { repoRoot } = makeGitRepo();
    const authority = loadAuthorizedRerunBaseAuthority({
      LEWO_REPOSITORY_KEY: "demo-repo",
      LEWO_REPOSITORY_ROOT: repoRoot,
      LEWO_COMMIT_TARGET_REF: "refs/heads/main",
    });
    let startCalled = false;
    const client = {
      workflow: {
        getHandle: () => ({
          describe: async () => ({
            runId: "open-run",
            status: { name: "RUNNING" },
          }),
        }),
        start: async () => {
          startCalled = true;
          throw new Error("must not start");
        },
      },
    };

    await assert.rejects(
      () =>
        authorizeRerun(
          client as never,
          { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
          {
            repositoryKey: "demo-repo",
            taskKey: "demo-task",
            ...POLICY,
          },
          { baseAuthority: authority },
        ),
      (error: unknown) =>
        isAuthorizeRerunRejectionError(error) &&
        error.code === "execution_open" &&
        error instanceof AuthorizeRerunRejectionError,
    );
    assert.equal(startCalled, false);
  });

  it("rejects PAUSED prior execution without starting (typed execution_open)", async () => {
    const { repoRoot } = makeGitRepo();
    const authority = loadAuthorizedRerunBaseAuthority({
      LEWO_REPOSITORY_KEY: "demo-repo",
      LEWO_REPOSITORY_ROOT: repoRoot,
      LEWO_COMMIT_TARGET_REF: "refs/heads/main",
    });
    let startCalled = false;
    const client = {
      workflow: {
        getHandle: () => ({
          describe: async () => ({
            runId: "paused-run",
            status: { name: "PAUSED" },
          }),
        }),
        start: async () => {
          startCalled = true;
          throw new Error("must not start");
        },
      },
    };

    await assert.rejects(
      () =>
        authorizeRerun(
          client as never,
          { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
          {
            repositoryKey: "demo-repo",
            taskKey: "demo-task",
            ...POLICY,
          },
          { baseAuthority: authority },
        ),
      (error: unknown) =>
        isAuthorizeRerunRejectionError(error) &&
        error.code === "execution_open",
    );
    assert.equal(startCalled, false);
  });

  for (const status of AUTHORIZED_RERUN_TERMINAL_STATUSES) {
    it(`allows describe status ${status} through to Temporal start`, async () => {
      const { repoRoot } = makeGitRepo();
      const authority = loadAuthorizedRerunBaseAuthority({
        LEWO_REPOSITORY_KEY: "demo-repo",
        LEWO_REPOSITORY_ROOT: repoRoot,
        LEWO_COMMIT_TARGET_REF: "refs/heads/main",
      });
      let startCalled = false;
      const client = {
        workflow: {
          getHandle: () => ({
            describe: async () => ({
              runId: `prior-${status}`,
              status: { name: status },
            }),
          }),
          start: async () => {
            startCalled = true;
            return {
              workflowId: "lewo:v1:demo-repo:demo-task",
              firstExecutionRunId: `new-${status}`,
            };
          },
        },
      };
      const result = await authorizeRerun(
        client as never,
        { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
        {
          repositoryKey: "demo-repo",
          taskKey: "demo-task",
          ...POLICY,
        },
        {
          baseAuthority: authority,
          generateRequestCorrelationId: () => FIXED_CORRELATION,
        },
      );
      assert.equal(startCalled, true);
      assert.equal(result.audit.previousStatus, status);
    });
  }

  for (const status of ["UNKNOWN", "UNSPECIFIED"] as const) {
    it(`fails closed on ${status} status without starting`, async () => {
      const { repoRoot } = makeGitRepo();
      const authority = loadAuthorizedRerunBaseAuthority({
        LEWO_REPOSITORY_KEY: "demo-repo",
        LEWO_REPOSITORY_ROOT: repoRoot,
        LEWO_COMMIT_TARGET_REF: "refs/heads/main",
      });
      let startCalled = false;
      const client = {
        workflow: {
          getHandle: () => ({
            describe: async () => ({
              runId: "weird-run",
              status: { name: status },
            }),
          }),
          start: async () => {
            startCalled = true;
            throw new Error("must not start");
          },
        },
      };
      await assert.rejects(
        () =>
          authorizeRerun(
            client as never,
            { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
            {
              repositoryKey: "demo-repo",
              taskKey: "demo-task",
              ...POLICY,
            },
            { baseAuthority: authority },
          ),
        (error: unknown) =>
          isOrchestrationBoundaryError(error) &&
          error.message.includes("cannot classify prior execution status"),
      );
      assert.equal(startCalled, false);
    });
  }

  it("fails closed on synthetic future status without starting", async () => {
    const { repoRoot } = makeGitRepo();
    const authority = loadAuthorizedRerunBaseAuthority({
      LEWO_REPOSITORY_KEY: "demo-repo",
      LEWO_REPOSITORY_ROOT: repoRoot,
      LEWO_COMMIT_TARGET_REF: "refs/heads/main",
    });
    let startCalled = false;
    const client = {
      workflow: {
        getHandle: () => ({
          describe: async () => ({
            runId: "future-run",
            // Test-only cast for a future Temporal status name.
            status: { name: "FUTURE_STATUS_NOT_IN_SDK" as never },
          }),
        }),
        start: async () => {
          startCalled = true;
          throw new Error("must not start");
        },
      },
    };
    await assert.rejects(
      () =>
        authorizeRerun(
          client as never,
          { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
          {
            repositoryKey: "demo-repo",
            taskKey: "demo-task",
            ...POLICY,
          },
          { baseAuthority: authority },
        ),
      (error: unknown) =>
        isOrchestrationBoundaryError(error) &&
        error.message.includes("cannot classify prior execution status"),
    );
    assert.equal(startCalled, false);
  });

  it("maps start-race WorkflowExecutionAlreadyStartedError to same typed execution_open", async () => {
    const { repoRoot } = makeGitRepo();
    const authority = loadAuthorizedRerunBaseAuthority({
      LEWO_REPOSITORY_KEY: "demo-repo",
      LEWO_REPOSITORY_ROOT: repoRoot,
      LEWO_COMMIT_TARGET_REF: "refs/heads/main",
    });
    const client = {
      workflow: {
        getHandle: () => ({
          describe: async () => ({
            runId: "closed-prior",
            status: { name: "COMPLETED" },
          }),
        }),
        start: async () => {
          throw new WorkflowExecutionAlreadyStartedError(
            "already started",
            "lewo:v1:demo-repo:demo-task",
            "RunTaskWorkflow",
          );
        },
      },
    };

    await assert.rejects(
      () =>
        authorizeRerun(
          client as never,
          { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
          {
            repositoryKey: "demo-repo",
            taskKey: "demo-task",
            ...POLICY,
          },
          {
            baseAuthority: authority,
            generateRequestCorrelationId: () => FIXED_CORRELATION,
          },
        ),
      (error: unknown) =>
        isAuthorizeRerunRejectionError(error) &&
        error.code === "execution_open" &&
        !(error instanceof WorkflowExecutionAlreadyStartedError),
    );
  });

  it("rejects missing prior execution", async () => {
    const { WorkflowNotFoundError } = await import("@temporalio/client");
    const { repoRoot } = makeGitRepo();
    const authority = loadAuthorizedRerunBaseAuthority({
      LEWO_REPOSITORY_KEY: "demo-repo",
      LEWO_REPOSITORY_ROOT: repoRoot,
      LEWO_COMMIT_TARGET_REF: "refs/heads/main",
    });
    const client = {
      workflow: {
        getHandle: () => ({
          describe: async () => {
            throw new WorkflowNotFoundError(
              "not found",
              "lewo:v1:demo-repo:demo-task",
              undefined,
            );
          },
        }),
        start: async () => {
          throw new Error("must not start");
        },
      },
    };

    await assert.rejects(
      () =>
        authorizeRerun(
          client as never,
          { address: "127.0.0.1:7233", namespace: "lewo-agent-dev" },
          {
            repositoryKey: "demo-repo",
            taskKey: "demo-task",
            ...POLICY,
          },
          { baseAuthority: authority },
        ),
      (error: unknown) =>
        isOrchestrationBoundaryError(error) &&
        error.message.includes("prior closed execution"),
    );
  });

  it("proves new correlation ⇒ new ExecutionScopeKey and run-local store isolation (G)", () => {
    const workflowId = buildWorkflowId("demo-repo", "demo-task");
    const oldScope = deriveExecutionScopeKey({
      namespace: "lewo-agent-dev",
      workflowId,
      requestCorrelationId: FIXED_CORRELATION,
    });
    const newScope = deriveExecutionScopeKey({
      namespace: "lewo-agent-dev",
      workflowId,
      requestCorrelationId: FIXED_CORRELATION_2,
    });
    assert.notEqual(FIXED_CORRELATION, FIXED_CORRELATION_2);
    assert.notEqual(oldScope, newScope);

    const root = makeTempStorageRoot();
    const store = new FilesystemLocalIdempotencyStore(root);
    const key = `${oldScope}:prepareWorkspace`;
    store.commit({
      executionScopeKey: oldScope,
      idempotencyKey: key,
      activityName: "prepareWorkspace",
      canonicalInputDigest: digest("11"),
      output: { reused: true },
    });

    // New scope does not see prior run-local authority.
    const underNew = store.beginOrReuse({
      executionScopeKey: newScope,
      idempotencyKey: `${newScope}:prepareWorkspace`,
      activityName: "prepareWorkspace",
      canonicalInputDigest: digest("11"),
    });
    assert.equal(underNew.kind, "miss");

    // Old scope still has its own record.
    const underOld = store.beginOrReuse({
      executionScopeKey: oldScope,
      idempotencyKey: key,
      activityName: "prepareWorkspace",
      canonicalInputDigest: digest("11"),
    });
    assert.equal(underOld.kind, "reuse");
  });
});
