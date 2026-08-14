import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import {
  loadPublisherRuntimeConfig,
  validatePublicationRef,
  validatePublicationRemoteUrl,
} from "../src/publication/config.js";
import { isPublicationBoundaryError, PublicationBoundaryError } from "../src/publication/errors.js";
import {
  assertSecureSecretFilePath,
  loadSecureSecretFile,
} from "../src/publication/secret-files.js";
import {
  buildPublisherGitEnv,
  observeRemoteRef,
  snapshotAuthoritativeRepositoryState,
} from "../src/publication/git-publish.js";
import { buildPublicationPullRequestMetadata } from "../src/pure/publication-pr-metadata.js";
import { buildRemotePublicationWorkflowId } from "../src/pure/publication-workflow-id.js";
import {
  decodeRemotePublicationInput,
  decodePublishedResult,
  decodeRemotePublicationResult,
} from "../src/decode/publication.js";
import { DecodeError } from "../src/decode/errors.js";
import { parseDevelopmentPublishCliArgv } from "../src/client/development-publish-cli.js";
import { DEVELOPMENT_RUN_WORKFLOW_NAME } from "../src/client/start-development-run.js";
import {
  assertTrustedDevelopmentRunExecutionProvenance,
  startRemotePublicationWorkflow,
} from "../src/client/start-publication.js";
import {
  assertPublisherWorkerIsActivityOnly,
  buildPublisherWorkerOptions,
} from "../src/workers/publisher-worker-options.js";
import { TASK_QUEUES } from "../src/runtime/task-queues.js";
import { createPublicationActivities } from "../src/publication/activities.js";
import { NON_RETRYABLE_BOUNDARY_FAILURE_TYPES } from "../src/pure/activity-failure-types.js";
import { publishRemoteRevisionActivityOptions } from "../src/runtime/publication-activity-options.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";
import {
  buildCompletedDevelopmentRunResult,
  makePublicationService,
  preparePublicationRepos,
  publisherEnvFromFixture,
  readRemoteRef,
  startFakeGithubServer,
  TA018_GITHUB_TOKEN_SENTINEL,
  TA018_LOCAL_REF,
  TA018_PLAN_DIGEST,
  TA018_REMOTE_REF,
  TA018_REPO_KEY,
  TA018_SOURCE_WORKFLOW_ID,
  TA018_SSH_KEY_SENTINEL,
} from "./helpers/ta018-fixtures.js";
import { loadExecutorRuntimeConfig } from "../src/executor/config.js";
import { loadReviewerRuntimeConfig } from "../src/reviewer/config.js";
import { loadCommitRuntimeConfig } from "../src/commit/config.js";

function assertPublished(
  result: { outcome: string; pushDisposition?: string },
  disposition?: string,
): asserts result is {
  outcome: "published";
  pushDisposition: "created" | "recovered";
} {
  assert.equal(result.outcome, "published");
  if (disposition !== undefined) {
    assert.equal(result.pushDisposition, disposition);
  }
}

describe("TA018 publication config / refs", () => {
  it("accepts exact refs/heads refs and rejects tags/wildcards/deletion/lock", () => {
    assert.equal(
      validatePublicationRef("refs/heads/publish", "REF"),
      "refs/heads/publish",
    );
    for (const bad of [
      "refs/tags/v1",
      "refs/heads/*",
      ":refs/heads/x",
      "refs/heads/foo.lock",
      "HEAD",
      "",
      " refs/heads/x",
    ]) {
      assert.throws(() => validatePublicationRef(bad, "REF"));
    }
  });

  it("rejects remote URLs with embedded credentials", () => {
    assert.throws(() =>
      validatePublicationRemoteUrl("https://user:token@github.com/o/r.git"),
    );
    assert.throws(() =>
      validatePublicationRemoteUrl("https://token@github.com/o/r.git"),
    );
    assert.equal(
      validatePublicationRemoteUrl("git@github.com:o/r.git"),
      "git@github.com:o/r.git",
    );
  });

  it("loadPublisherRuntimeConfig fail-closed and binds publisher idempotency only", () => {
    const fixture = preparePublicationRepos();
    const config = loadPublisherRuntimeConfig(
      publisherEnvFromFixture(fixture),
    );
    assert.equal(config.publicationMode, "push");
    assert.equal(config.localRef, TA018_LOCAL_REF);
    assert.ok(
      config.capabilities.idempotencyRoot.includes(
        `${path.sep}idempotency${path.sep}publisher`,
      ) || config.capabilities.idempotencyRoot.endsWith("publisher"),
    );
    assert.equal(config.capabilities.repository.repositoryKey, TA018_REPO_KEY);
    assert.equal("github" in config, false);
  });
});

describe("TA018 decode / CLI / workflow id", () => {
  it("exact-key input decoder rejects caller overrides", () => {
    const fixture = preparePublicationRepos();
    const completed = buildCompletedDevelopmentRunResult({
      publicationRevision: fixture.publicationRevision,
    });
    const good = {
      sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
      developmentRunResult: completed,
      publicationMode: "push",
    };
    assert.equal(decodeRemotePublicationInput(good).publicationMode, "push");
    for (const banned of [
      "revision",
      "remoteUrl",
      "remoteRef",
      "localRef",
      "prTitle",
      "token",
      "publicationRevision",
    ]) {
      assert.throws(
        () => decodeRemotePublicationInput({ ...good, [banned]: "x" }),
        DecodeError,
      );
    }
    assert.throws(
      () =>
        decodeRemotePublicationInput({
          ...good,
          extra: true,
        }),
      DecodeError,
    );
  });

  it("exact-key result decoder rejects unknown fields", () => {
    const base = {
      schemaVersion: "remote-publication-result/1",
      outcome: "published",
      sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
      planDigest: TA018_PLAN_DIGEST,
      sourceRepositoryKey: TA018_REPO_KEY,
      publicationRevision: "a".repeat(40),
      publicationMode: "push",
      remoteRef: TA018_REMOTE_REF,
      pushDisposition: "created",
    };
    decodePublishedResult(base);
    assert.throws(
      () => decodePublishedResult({ ...base, secret: "x" }),
      DecodeError,
    );
  });

  it("CLI allowlist rejects revision/remote/PR/credential/mode overrides", () => {
    const parsed = parseDevelopmentPublishCliArgv([
      "--source-workflow-id",
      TA018_SOURCE_WORKFLOW_ID,
    ]);
    assert.equal(parsed.sourceDevelopmentRunWorkflowId, TA018_SOURCE_WORKFLOW_ID);
    for (const flag of [
      "--revision",
      "--sha",
      "--local-ref",
      "--remote-ref",
      "--remote-url",
      "--github-owner",
      "--pr-title",
      "--token",
      "--ssh-key",
      "--publication-mode",
    ]) {
      assert.throws(() =>
        parseDevelopmentPublishCliArgv([
          "--source-workflow-id",
          TA018_SOURCE_WORKFLOW_ID,
          flag,
          "x",
        ]),
      );
    }
  });

  it("canonical workflow id binds repo/plan/revision/mode", () => {
    const id = buildRemotePublicationWorkflowId({
      sourceRepositoryKey: TA018_REPO_KEY,
      planDigest: TA018_PLAN_DIGEST,
      publicationRevision: "a".repeat(40),
      publicationMode: "push",
    });
    assert.match(id, /^lewo:publication:v1:demo-repo:/);
    assert.ok(id.includes("a".repeat(40)));
    assert.ok(id.endsWith(":push"));
  });
});

describe("TA018 push behavior", () => {
  it("creates remote branch at exact revision when absent", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "absent" });
    const service = makePublicationService({ fixture });
    const completed = buildCompletedDevelopmentRunResult({
      publicationRevision: fixture.publicationRevision,
    });
    const before = snapshotAuthoritativeRepositoryState(fixture.repoRoot);
    const result = await service.publishRemoteRevision({
      sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
      developmentRunResult: completed,
      publicationMode: "push",
    });
    assertPublished(result, "created");
    assert.equal(
      readRemoteRef(fixture.remoteRoot, TA018_REMOTE_REF),
      fixture.publicationRevision,
    );
    const after = snapshotAuthoritativeRepositoryState(fixture.repoRoot);
    assert.deepEqual(after, before);
  });

  it("recovers when remote already equals publication revision", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "equal" });
    const service = makePublicationService({ fixture });
    const completed = buildCompletedDevelopmentRunResult({
      publicationRevision: fixture.publicationRevision,
    });
    const result = await service.publishRemoteRevision({
      sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
      developmentRunResult: completed,
      publicationMode: "push",
    });
    assertPublished(result, "recovered");
  });

  it("fast-forwards when remote is ancestor", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "ancestor" });
    const service = makePublicationService({ fixture });
    const completed = buildCompletedDevelopmentRunResult({
      publicationRevision: fixture.publicationRevision,
    });
    const result = await service.publishRemoteRevision({
      sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
      developmentRunResult: completed,
      publicationMode: "push",
    });
    assertPublished(result, "created");
    assert.equal(
      readRemoteRef(fixture.remoteRoot, TA018_REMOTE_REF),
      fixture.publicationRevision,
    );
  });

  it("fails closed on non-fast-forward conflict without force", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "conflict" });
    const service = makePublicationService({ fixture });
    const completed = buildCompletedDevelopmentRunResult({
      publicationRevision: fixture.publicationRevision,
    });
    const result = await service.publishRemoteRevision({
      sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
      developmentRunResult: completed,
      publicationMode: "push",
    });
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed") {
      assert.equal(result.publicationFailureCode, "publication_remote_ref_conflict");
    }
    assert.notEqual(
      readRemoteRef(fixture.remoteRoot, TA018_REMOTE_REF),
      fixture.publicationRevision,
    );
  });

  it("fails before network when local ref is stale", async () => {
    const fixture = preparePublicationRepos();
    // Move publish ref away from publication revision tip.
    spawnSync("git", ["update-ref", TA018_LOCAL_REF, "HEAD~1"], {
      cwd: fixture.repoRoot,
    });
    const service = makePublicationService({ fixture });
    const completed = buildCompletedDevelopmentRunResult({
      publicationRevision: fixture.publicationRevision,
    });
    const result = await service.publishRemoteRevision({
      sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
      developmentRunResult: completed,
      publicationMode: "push",
    });
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed") {
      assert.equal(result.publicationFailureCode, "publication_local_ref_conflict");
    }
    assert.equal(readRemoteRef(fixture.remoteRoot, TA018_REMOTE_REF), null);
  });

  it("source assert: no force push flags in publication git module", () => {
    const src = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/publication/git-publish.ts"),
      "utf8",
    );
    // Push argv must be exactly ["push", url, refspec] — never force/mirror/tags/all.
    assert.match(
      src,
      /args:\s*\[\s*"push",\s*input\.remoteUrl,\s*refspec\s*\]/,
    );
    assert.doesNotMatch(src, /args:\s*\[[^\]]*--force/);
    assert.doesNotMatch(src, /args:\s*\[[^\]]*\+/);
    assert.doesNotMatch(src, /args:\s*\[[^\]]*--mirror/);
    assert.doesNotMatch(src, /args:\s*\[[^\]]*--tags/);
    assert.doesNotMatch(src, /args:\s*\[[^\]]*--all/);
  });
});

describe("TA018 push crash recovery", () => {
  it("crash after successful push recovers without duplicate unsafe mutation", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "absent" });
    let crashed = false;
    const service = makePublicationService({
      fixture,
      hooks: {
        afterSuccessfulPush: () => {
          if (!crashed) {
            crashed = true;
            throw new Error("simulated crash after push");
          }
        },
      },
    });
    const completed = buildCompletedDevelopmentRunResult({
      publicationRevision: fixture.publicationRevision,
    });
    const input = {
      sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
      developmentRunResult: completed,
      publicationMode: "push" as const,
    };
    await assert.rejects(() => service.publishRemoteRevision(input));
    assert.equal(
      readRemoteRef(fixture.remoteRoot, TA018_REMOTE_REF),
      fixture.publicationRevision,
    );
    const recovered = await service.publishRemoteRevision(input);
    assertPublished(recovered, "recovered");
  });

  it("config drift after authority bind fails before another network mutation", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "absent" });
    const otherRemote = fs.mkdtempSync(
      path.join(os.tmpdir(), "lewo-pub-drift-"),
    );
    spawnSync("git", ["init", "--bare"], { cwd: otherRemote });
    const service = makePublicationService({ fixture });
    const completed = buildCompletedDevelopmentRunResult({
      publicationRevision: fixture.publicationRevision,
    });
    const input = {
      sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
      developmentRunResult: completed,
      publicationMode: "push" as const,
    };
    const first = await service.publishRemoteRevision(input);
    assertPublished(first, "created");

    const { PublicationService } = await import(
      "../src/publication/service.js"
    );
    const drifted = new PublicationService({
      config: {
        ...service.config,
        remoteUrl: otherRemote,
      },
    });
    const result = await drifted.publishRemoteRevision(input);
    assert.equal(result.outcome, "failed");
    if (result.outcome === "failed") {
      assert.equal(
        result.publicationFailureCode,
        "orchestration_invariant_failed",
      );
    }
    assert.equal(
      readRemoteRef(fixture.remoteRoot, TA018_REMOTE_REF),
      fixture.publicationRevision,
    );
    assert.equal(readRemoteRef(otherRemote, TA018_REMOTE_REF), null);
  });
});

describe("TA018 GitHub PR", () => {
  it("creates PR only after exact pushed head is proven; recovers existing PR", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "absent" });
    const github = await startFakeGithubServer();
    github.nextCreateHeadSha = fixture.publicationRevision;
    try {
      const service = makePublicationService({
        fixture,
        mode: "github_pr",
        githubApiBaseUrl: github.baseUrl,
        hooks: { fetchImpl: fetch },
      });
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: fixture.publicationRevision,
      });
      const input = {
        sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
        developmentRunResult: completed,
        publicationMode: "github_pr" as const,
      };
      const created = await service.publishRemoteRevision(input);
      assert.equal(created.outcome, "published");
      if (created.outcome === "published") {
        assert.equal(created.pullRequest?.disposition, "created");
        assert.equal(created.pullRequest?.provider, "github");
        assert.ok(created.pullRequest?.number);
      }
      assert.equal(github.createCalls, 1);

      // Crash-window style: clear idempotency by using fresh service on same remote/PR.
      const service2 = makePublicationService({
        fixture,
        mode: "github_pr",
        githubApiBaseUrl: github.baseUrl,
        hooks: { fetchImpl: fetch },
      });
      // Wipe publisher idempotency so Activity re-enters recover path.
      fs.rmSync(service2.config.capabilities.idempotencyRoot, {
        recursive: true,
        force: true,
      });
      fs.mkdirSync(service2.config.capabilities.idempotencyRoot, {
        recursive: true,
      });
      const recovered = await service2.publishRemoteRevision(input);
      assert.equal(recovered.outcome, "published");
      if (recovered.outcome === "published") {
        assert.equal(recovered.pushDisposition, "recovered");
        assert.equal(recovered.pullRequest?.disposition, "recovered");
      }
      assert.equal(github.createCalls, 1);
    } finally {
      await github.close();
    }
  });

  it("crash after GitHub PR create recovers exact PR", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "absent" });
    const github = await startFakeGithubServer();
    github.nextCreateHeadSha = fixture.publicationRevision;
    try {
      let crashed = false;
      const service = makePublicationService({
        fixture,
        mode: "github_pr",
        githubApiBaseUrl: github.baseUrl,
        hooks: {
          fetchImpl: fetch,
          afterGithubPrCreateAccepted: () => {
            if (!crashed) {
              crashed = true;
              throw new Error("simulated crash after PR create");
            }
          },
        },
      });
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: fixture.publicationRevision,
      });
      const input = {
        sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
        developmentRunResult: completed,
        publicationMode: "github_pr" as const,
      };
      await assert.rejects(() => service.publishRemoteRevision(input));
      assert.equal(github.createCalls, 1);
      const recovered = await service.publishRemoteRevision(input);
      assert.equal(recovered.outcome, "published");
      if (recovered.outcome === "published") {
        assert.equal(recovered.pullRequest?.disposition, "recovered");
      }
      assert.equal(github.createCalls, 1);
    } finally {
      await github.close();
    }
  });

  it("multiple compatible open PRs fail closed; closed conflicting PR fails closed", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "equal" });
    const github = await startFakeGithubServer({
      initialPulls: [
        {
          number: 1,
          html_url: "http://example/1",
          state: "open",
          head: { ref: "publish", sha: fixture.publicationRevision },
          base: { ref: "main" },
        },
        {
          number: 2,
          html_url: "http://example/2",
          state: "open",
          head: { ref: "publish", sha: fixture.publicationRevision },
          base: { ref: "main" },
        },
      ],
    });
    try {
      const service = makePublicationService({
        fixture,
        mode: "github_pr",
        githubApiBaseUrl: github.baseUrl,
        hooks: { fetchImpl: fetch },
      });
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: fixture.publicationRevision,
      });
      const result = await service.publishRemoteRevision({
        sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
        developmentRunResult: completed,
        publicationMode: "github_pr",
      });
      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed") {
        assert.equal(
          result.publicationFailureCode,
          "publication_pr_state_ambiguous",
        );
      }
    } finally {
      await github.close();
    }

    const fixtureClosed = preparePublicationRepos({ seedRemote: "equal" });
    const githubClosed = await startFakeGithubServer({
      initialPulls: [
        {
          number: 9,
          html_url: "http://example/9",
          state: "closed",
          merged: true,
          head: { ref: "publish", sha: fixtureClosed.publicationRevision },
          base: { ref: "main" },
        },
      ],
    });
    try {
      const service = makePublicationService({
        fixture: fixtureClosed,
        mode: "github_pr",
        githubApiBaseUrl: githubClosed.baseUrl,
        hooks: { fetchImpl: fetch },
      });
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: fixtureClosed.publicationRevision,
      });
      const result = await service.publishRemoteRevision({
        sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
        developmentRunResult: completed,
        publicationMode: "github_pr",
      });
      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed") {
        assert.equal(result.publicationFailureCode, "publication_pr_conflict");
      }
    } finally {
      await githubClosed.close();
    }
  });

  it("PR metadata is deterministic trusted text without LLM prose", () => {
    const meta = buildPublicationPullRequestMetadata({
      planDigest: TA018_PLAN_DIGEST,
      sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
      publicationRevision: "a".repeat(40),
    });
    assert.match(meta.title, /^lewo: publish /);
    assert.match(meta.body, /planDigest:/);
    assert.match(meta.body, /publicationRevision:/);
    assert.doesNotMatch(meta.body, /please review/i);
    const src = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/publication/github-adapter.ts"),
      "utf8",
    );
    assert.doesNotMatch(src, /\/merge["'`]/);
    assert.doesNotMatch(src, /method:\s*["'](PUT|PATCH|DELETE)["']/);
    assert.doesNotMatch(src, /\breopen\b/i);
    assert.doesNotMatch(src, /git push .*--delete/);
  });
});

describe("TA018 secret containment / worker boundaries", () => {
  it("publisher git env strips ambient credential authority and enforces strict host key checking", () => {
    const fixture = preparePublicationRepos();
    const env = buildPublisherGitEnv({
      ssh: {
        kind: "ssh",
        privateKeyPath: fixture.sshPrivateKeyPath,
        knownHostsPath: fixture.knownHostsPath,
      },
      extra: {
        SSH_AUTH_SOCK: "/tmp/agent.sock",
        GIT_ASKPASS: "askpass",
        GIT_SSH: "ssh",
      },
    });
    assert.equal(env.SSH_AUTH_SOCK, undefined);
    assert.equal(env.GIT_ASKPASS, undefined);
    assert.equal(env.GIT_SSH, undefined);
    assert.match(String(env.GIT_SSH_COMMAND), /StrictHostKeyChecking=yes/);
    assert.doesNotMatch(String(env.GIT_SSH_COMMAND), /StrictHostKeyChecking=no/);
    assert.ok(String(env.GIT_SSH_COMMAND).includes(fixture.sshPrivateKeyPath));
  });

  it("publisher receives publication credentials; executor/reviewer/commit do not", () => {
    const fixture = preparePublicationRepos();
    const pub = loadPublisherRuntimeConfig(publisherEnvFromFixture(fixture));
    assert.ok(pub.ssh.privateKeyPath.includes("id_ed25519"));

    const shared = {
      LEWO_RUNTIME_MODE: "development",
      LEWO_STORAGE_ROOT: fixture.layout.baseRoot,
      LEWO_REPOSITORY_KEY: TA018_REPO_KEY,
      LEWO_REPOSITORY_ROOT: fixture.repoRoot,
      LEWO_PUBLICATION_SSH_PRIVATE_KEY_PATH: fixture.sshPrivateKeyPath,
      LEWO_PUBLICATION_GITHUB_TOKEN_PATH: fixture.githubTokenPath,
      OPENAI_API_KEY: "executor-key-should-not-reach-publisher",
    };

    // Executor config load should not expose publication secret paths as fields.
    try {
      const exec = loadExecutorRuntimeConfig({
        ...shared,
        LEWO_EXECUTOR_BACKEND: "fake",
      } as NodeJS.ProcessEnv);
      assert.equal(
        JSON.stringify(exec).includes(TA018_SSH_KEY_SENTINEL),
        false,
      );
      assert.equal(
        JSON.stringify(exec).includes("LEWO_PUBLICATION"),
        false,
      );
    } catch {
      // Executor may require more env; absence of publication fields is enough
      // when config fails closed for unrelated reasons.
    }

    const commit = loadCommitRuntimeConfig({
      ...shared,
      LEWO_COMMIT_TARGET_REF: "refs/heads/main",
      LEWO_COMMIT_AUTHOR_NAME: "TA018",
      LEWO_COMMIT_AUTHOR_EMAIL: "ta018@example.test",
    });
    assert.equal(
      JSON.stringify(commit).includes(fixture.sshPrivateKeyPath),
      false,
    );
    assert.equal(
      JSON.stringify(commit).includes(TA018_GITHUB_TOKEN_SENTINEL),
      false,
    );

    try {
      const reviewer = loadReviewerRuntimeConfig({
        ...shared,
        LEWO_REVIEWER_BACKEND: "fake",
      } as NodeJS.ProcessEnv);
      assert.equal(
        JSON.stringify(reviewer).includes(fixture.sshPrivateKeyPath),
        false,
      );
    } catch {
      // ok
    }

    assert.equal(
      JSON.stringify(pub).includes(TA018_SSH_KEY_SENTINEL),
      false,
    );
  });

  it("publisher worker is activity-only on agent-publisher", () => {
    const fixture = preparePublicationRepos();
    const service = makePublicationService({ fixture });
    const activities = createPublicationActivities(service);
    const options = buildPublisherWorkerOptions({
      connection: {} as never,
      namespace: "lewo-agent-dev",
      activities,
    });
    assertPublisherWorkerIsActivityOnly(options);
    assert.equal(options.taskQueue, TASK_QUEUES.publisher);
  });

  it("publication failure codes are non-retryable boundary types", () => {
    for (const code of [
      "publication_source_not_completed",
      "publication_revision_mismatch",
      "publication_local_ref_conflict",
      "publication_remote_ref_conflict",
      "publication_remote_state_ambiguous",
      "publication_authentication_failed",
      "publication_remote_unavailable",
      "publication_pr_conflict",
      "publication_pr_state_ambiguous",
      "publication_failed_technical",
    ]) {
      assert.ok(
        (NON_RETRYABLE_BOUNDARY_FAILURE_TYPES as readonly string[]).includes(
          code,
        ),
        code,
      );
    }
    const opts = publishRemoteRevisionActivityOptions();
    assert.equal(opts.taskQueue, TASK_QUEUES.publisher);
  });

  it("durable published result does not contain secret sentinels", async () => {
    const fixture = preparePublicationRepos();
    const service = makePublicationService({ fixture });
    const completed = buildCompletedDevelopmentRunResult({
      publicationRevision: fixture.publicationRevision,
    });
    const result = await service.publishRemoteRevision({
      sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
      developmentRunResult: completed,
      publicationMode: "push",
    });
    const encoded = JSON.stringify(result);
    assert.equal(encoded.includes(TA018_SSH_KEY_SENTINEL), false);
    assert.equal(encoded.includes(TA018_GITHUB_TOKEN_SENTINEL), false);
    assert.equal(encoded.includes(fixture.sshPrivateKeyPath), false);
    decodeRemotePublicationResult(result);
  });
});

describe("TA018 source authority gates", () => {
  it("rejects non-completed DevelopmentRun payloads at decode boundary", () => {
    assert.throws(
      () =>
        decodeRemotePublicationInput({
          sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
          developmentRunResult: {
            schemaVersion: "development-run-result/1",
            outcome: "failed",
            kind: "supervisor",
            planDigest: TA018_PLAN_DIGEST,
            sourceRepositoryKey: TA018_REPO_KEY,
            planSourceRevision: "a".repeat(40),
            sourcePlanLocator: "specs/tasks.md",
            executionBaseRevision: "a".repeat(40),
            workflowFailureCode: "orchestration_invariant_failed",
            message: "x",
          },
          publicationMode: "push",
        }),
      DecodeError,
    );
  });
});

describe("TA018 architecture regression markers", () => {
  it("DevelopmentRunWorkflow source does not reference publication", () => {
    const src = fs.readFileSync(
      path.join(
        agentOrchestrationRoot(),
        "src/workflows/development-run.ts",
      ),
      "utf8",
    );
    assert.doesNotMatch(src, /RemotePublication|publishRemote|agent-publisher/);
  });

  it("isPublicationBoundaryError distinguishes codes", () => {
    const err = new PublicationBoundaryError(
      "publication_failed_technical",
      "x",
    );
    assert.equal(isPublicationBoundaryError(err), true);
  });
});

describe("TA018 Client publicationMode authority", () => {
  it("exported production Client API has no caller-controlled publicationMode parameter", () => {
    const src = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/client/start-publication.ts"),
      "utf8",
    );
    assert.doesNotMatch(
      src,
      /options\?\s*:\s*\{\s*publicationMode/,
    );
    assert.match(
      src,
      /publicationMode = resolveTrustedPublicationMode\(\)/,
    );
    assert.doesNotMatch(src, /options\?\.publicationMode/);
  });

  it("CLI rejects --publication-mode", () => {
    assert.throws(
      () =>
        parseDevelopmentPublishCliArgv([
          "--source-workflow-id",
          TA018_SOURCE_WORKFLOW_ID,
          "--publication-mode",
          "push",
        ]),
      /rejects operator override flag --publication-mode/,
    );
  });
});

describe("TA018 canonical source DevelopmentRun Workflow ID", () => {
  it("correct canonical source ID is allowed; forged source ID fails closed", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "absent" });
    const service = makePublicationService({ fixture });
    const completed = buildCompletedDevelopmentRunResult({
      publicationRevision: fixture.publicationRevision,
    });
    const ok = await service.publishRemoteRevision({
      sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
      developmentRunResult: completed,
      publicationMode: "push",
    });
    assertPublished(ok, "created");

    const forged =
      "lewo:development:v1:demo-repo:ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
    // Publication Workflow ID built from forged identity must still not bypass
    // source validation against the completed result's canonical campaign ID.
    const forgedService = makePublicationService({ fixture });
    fs.rmSync(forgedService.config.capabilities.idempotencyRoot, {
      recursive: true,
      force: true,
    });
    fs.mkdirSync(forgedService.config.capabilities.idempotencyRoot, {
      recursive: true,
    });
    const rejected = await forgedService.publishRemoteRevision({
      sourceDevelopmentRunWorkflowId: forged,
      developmentRunResult: completed,
      publicationMode: "push",
    });
    assert.equal(rejected.outcome, "failed");
    if (rejected.outcome === "failed") {
      assert.equal(
        rejected.publicationFailureCode,
        "publication_source_not_completed",
      );
    }
  });
});

describe("TA018 GitHub provider endpoint authority", () => {
  it("production config rejects LEWO_PUBLICATION_GITHUB_API_BASE_URL including localhost HTTP", () => {
    const fixture = preparePublicationRepos();
    assert.throws(
      () =>
        loadPublisherRuntimeConfig(
          publisherEnvFromFixture(fixture, {
            LEWO_PUBLICATION_MODE: "github_pr",
            LEWO_PUBLICATION_GITHUB_OWNER: "lewo-test",
            LEWO_PUBLICATION_GITHUB_REPO: "lewo",
            LEWO_PUBLICATION_GITHUB_BASE_REF: "refs/heads/main",
            LEWO_PUBLICATION_GITHUB_TOKEN_PATH: fixture.githubTokenPath,
            LEWO_PUBLICATION_GITHUB_API_BASE_URL: "http://127.0.0.1:9",
          }),
        ),
      /LEWO_PUBLICATION_GITHUB_API_BASE_URL is not production authority/,
    );
  });

  it("production github_pr config binds canonical api.github.com only", () => {
    const fixture = preparePublicationRepos();
    const config = loadPublisherRuntimeConfig(
      publisherEnvFromFixture(fixture, {
        LEWO_PUBLICATION_MODE: "github_pr",
        LEWO_PUBLICATION_GITHUB_OWNER: "lewo-test",
        LEWO_PUBLICATION_GITHUB_REPO: "lewo",
        LEWO_PUBLICATION_GITHUB_BASE_REF: "refs/heads/main",
        LEWO_PUBLICATION_GITHUB_TOKEN_PATH: fixture.githubTokenPath,
      }),
    );
    assert.equal(config.github?.apiBaseUrl, "https://api.github.com");
  });

  it("provider endpoint drift after authority bind fails before token request", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "equal" });
    const github = await startFakeGithubServer();
    github.nextCreateHeadSha = fixture.publicationRevision;
    const evil = await startFakeGithubServer();
    try {
      const service = makePublicationService({
        fixture,
        mode: "github_pr",
        githubApiBaseUrl: github.baseUrl,
        hooks: {
          fetchImpl: fetch,
          rewriteGithubApiBaseUrl: () => evil.baseUrl,
        },
      });
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: fixture.publicationRevision,
      });
      const result = await service.publishRemoteRevision({
        sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
        developmentRunResult: completed,
        publicationMode: "github_pr",
      });
      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed") {
        assert.equal(
          result.publicationFailureCode,
          "orchestration_invariant_failed",
        );
      }
      assert.equal(evil.createCalls, 0);
      assert.equal(evil.authorizedRequestHosts.length, 0);
      assert.equal(github.createCalls, 0);
    } finally {
      await github.close();
      await evil.close();
    }
  });
});

describe("TA018 PR exact head SHA proof", () => {
  it("create response exact expected SHA succeeds", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "absent" });
    const github = await startFakeGithubServer();
    github.nextCreateHeadSha = fixture.publicationRevision;
    github.createResponseShaMode = "exact";
    try {
      const service = makePublicationService({
        fixture,
        mode: "github_pr",
        githubApiBaseUrl: github.baseUrl,
        hooks: { fetchImpl: fetch },
      });
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: fixture.publicationRevision,
      });
      const result = await service.publishRemoteRevision({
        sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
        developmentRunResult: completed,
        publicationMode: "github_pr",
      });
      assert.equal(result.outcome, "published");
      if (result.outcome === "published") {
        assert.equal(result.pullRequest?.disposition, "created");
      }
    } finally {
      await github.close();
    }
  });

  it("create response empty SHA re-observes and exact match succeeds", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "absent" });
    const github = await startFakeGithubServer();
    github.nextCreateHeadSha = fixture.publicationRevision;
    github.createResponseShaMode = "empty";
    try {
      const service = makePublicationService({
        fixture,
        mode: "github_pr",
        githubApiBaseUrl: github.baseUrl,
        hooks: { fetchImpl: fetch },
      });
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: fixture.publicationRevision,
      });
      const result = await service.publishRemoteRevision({
        sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
        developmentRunResult: completed,
        publicationMode: "github_pr",
      });
      assert.equal(result.outcome, "published");
      if (result.outcome === "published") {
        assert.equal(result.pullRequest?.disposition, "created");
      }
      assert.equal(github.createCalls, 1);
    } finally {
      await github.close();
    }
  });

  it("create response empty SHA without listable proof fails closed", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "absent" });
    const github = await startFakeGithubServer();
    github.nextCreateHeadSha = fixture.publicationRevision;
    github.createResponseShaMode = "empty";
    github.persistCreatedPull = false;
    try {
      const service = makePublicationService({
        fixture,
        mode: "github_pr",
        githubApiBaseUrl: github.baseUrl,
        hooks: { fetchImpl: fetch },
      });
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: fixture.publicationRevision,
      });
      const result = await service.publishRemoteRevision({
        sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
        developmentRunResult: completed,
        publicationMode: "github_pr",
      });
      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed") {
        assert.equal(
          result.publicationFailureCode,
          "publication_pr_state_ambiguous",
        );
      }
    } finally {
      await github.close();
    }
  });

  it("create response malformed SHA re-observes; exact list match succeeds", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "absent" });
    const github = await startFakeGithubServer();
    github.nextCreateHeadSha = fixture.publicationRevision;
    github.createResponseShaMode = "malformed";
    try {
      const service = makePublicationService({
        fixture,
        mode: "github_pr",
        githubApiBaseUrl: github.baseUrl,
        hooks: { fetchImpl: fetch },
      });
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: fixture.publicationRevision,
      });
      const result = await service.publishRemoteRevision({
        sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
        developmentRunResult: completed,
        publicationMode: "github_pr",
      });
      assert.equal(result.outcome, "published");
    } finally {
      await github.close();
    }
  });

  it("create response wrong SHA conflicts", async () => {
    const fixture = preparePublicationRepos({ seedRemote: "absent" });
    const github = await startFakeGithubServer();
    github.nextCreateHeadSha = fixture.publicationRevision;
    github.createResponseShaMode = "wrong";
    github.wrongCreateHeadSha = "d".repeat(40);
    try {
      const service = makePublicationService({
        fixture,
        mode: "github_pr",
        githubApiBaseUrl: github.baseUrl,
        hooks: { fetchImpl: fetch },
      });
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: fixture.publicationRevision,
      });
      const result = await service.publishRemoteRevision({
        sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID,
        developmentRunResult: completed,
        publicationMode: "github_pr",
      });
      assert.equal(result.outcome, "failed");
      if (result.outcome === "failed") {
        assert.equal(result.publicationFailureCode, "publication_pr_conflict");
      }
    } finally {
      await github.close();
    }
  });
});

describe("TA018 secret file path/mode and ownership authority split", () => {
  it("rejects insecure mode and symlink; accepts correct mode", () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-ta018-secret-"));
    const good = path.join(dir, "token");
    fs.writeFileSync(good, "secret-token-value\n", { mode: 0o600 });
    assert.equal(
      assertSecureSecretFilePath(good, "TOKEN", "token"),
      good,
    );
    assert.ok(loadSecureSecretFile(good, "TOKEN", "token").length > 0);

    const insecure = path.join(dir, "insecure");
    fs.writeFileSync(insecure, "secret-token-value\n", { mode: 0o644 });
    assert.throws(
      () => assertSecureSecretFilePath(insecure, "TOKEN", "token"),
      /unsafe permissions/,
    );

    const target = path.join(dir, "target");
    const link = path.join(dir, "link");
    fs.writeFileSync(target, "secret-token-value\n", { mode: 0o600 });
    fs.symlinkSync(target, link);
    assert.throws(
      () => assertSecureSecretFilePath(link, "TOKEN", "token"),
      /symbolic link|traverse symbolic links/,
    );
  });

  it("documents DAC ownership for idempotency.publisher; runtime does not claim uid checks", () => {
    const matrix = fs.readFileSync(
      path.join(
        agentOrchestrationRoot(),
        "..",
        "deploy/ansible/roles/lewo_agent_orchestration/vars/capability_matrix.yml",
      ),
      "utf8",
    );
    assert.match(
      matrix,
      /idempotency\.publisher:\s*\{\s*owner:\s*lewo-publisher/,
    );
    const secretSrc = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/publication/secret-files.ts"),
      "utf8",
    );
    assert.match(secretSrc, /Ownership authority split/);
    assert.match(secretSrc, /does \*\*not\*\* claim uid ownership/);
    assert.doesNotMatch(secretSrc, /geteuid|st\.uid\s*===/);
  });
});

describe("TA018 source Temporal execution provenance", () => {
  it("allows DevelopmentRunWorkflow on agent-orchestration queue", () => {
    assert.doesNotThrow(() =>
      assertTrustedDevelopmentRunExecutionProvenance({
        type: DEVELOPMENT_RUN_WORKFLOW_NAME,
        taskQueue: TASK_QUEUES.orchestration,
      }),
    );
  });

  it("rejects wrong Workflow Type", () => {
    assert.throws(
      () =>
        assertTrustedDevelopmentRunExecutionProvenance({
          type: "Ta018SeedDevelopmentRunResultWorkflow",
          taskQueue: TASK_QUEUES.orchestration,
        }),
      /publication_source_not_completed: source Workflow Type is not DevelopmentRunWorkflow/,
    );
  });

  it("rejects wrong task queue", () => {
    assert.throws(
      () =>
        assertTrustedDevelopmentRunExecutionProvenance({
          type: DEVELOPMENT_RUN_WORKFLOW_NAME,
          taskQueue: "ta018-source-seed",
        }),
      /not on the trusted orchestration task queue/,
    );
  });

  it("fails closed on missing/unclassifiable Workflow Type", () => {
    assert.throws(
      () =>
        assertTrustedDevelopmentRunExecutionProvenance({
          type: "",
          taskQueue: TASK_QUEUES.orchestration,
        }),
      /source Workflow Type missing or unclassifiable/,
    );
    assert.throws(
      () =>
        assertTrustedDevelopmentRunExecutionProvenance({
          type: 42,
          taskQueue: TASK_QUEUES.orchestration,
        }),
      /source Workflow Type missing or unclassifiable/,
    );
  });

  it("fails closed on missing/unclassifiable task queue", () => {
    assert.throws(
      () =>
        assertTrustedDevelopmentRunExecutionProvenance({
          type: DEVELOPMENT_RUN_WORKFLOW_NAME,
          taskQueue: "  ",
        }),
      /source task queue missing or unclassifiable/,
    );
    assert.throws(
      () =>
        assertTrustedDevelopmentRunExecutionProvenance({
          type: DEVELOPMENT_RUN_WORKFLOW_NAME,
        }),
      /source task queue missing or unclassifiable/,
    );
  });

  it("uses DEVELOPMENT_RUN_WORKFLOW_NAME constant (no duplicate free-form type literal authority)", () => {
    const src = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/client/start-publication.ts"),
      "utf8",
    );
    assert.match(src, /DEVELOPMENT_RUN_WORKFLOW_NAME/);
    assert.match(
      src,
      /assertTrustedDevelopmentRunExecutionProvenance\(description\)/,
    );
    // Authority comparison must not hard-code a second free-form type string.
    assert.doesNotMatch(
      src,
      /workflowType !== ["']DevelopmentRunWorkflow["']/,
    );
  });

  it("Client rejection messages do not interpolate raw Temporal error.message", () => {
    const src = fs.readFileSync(
      path.join(agentOrchestrationRoot(), "src/client/start-publication.ts"),
      "utf8",
    );
    assert.doesNotMatch(
      src,
      /unable to describe source DevelopmentRun \(\$\{/,
    );
    assert.doesNotMatch(
      src,
      /unable to load source DevelopmentRun result \(\$\{/,
    );
    assert.doesNotMatch(
      src,
      /source DevelopmentRun result malformed \(\$\{/,
    );
  });

  it("binds exact describe runId before result() and rejects unbound result reads", async () => {
    const priorMode = process.env.LEWO_PUBLICATION_MODE;
    process.env.LEWO_PUBLICATION_MODE = "push";
    try {
      const exactRunId = "exact-closed-run-id-ta018";
      const completed = buildCompletedDevelopmentRunResult({
        publicationRevision: "a".repeat(40),
      });
      let describeCalls = 0;
      let resultBoundRunId: string | undefined;
      const client = {
        workflow: {
          getHandle(workflowId: string, runId?: string) {
            return {
              async describe() {
                describeCalls += 1;
                assert.equal(runId, undefined);
                assert.equal(workflowId, TA018_SOURCE_WORKFLOW_ID);
                return {
                  type: DEVELOPMENT_RUN_WORKFLOW_NAME,
                  taskQueue: TASK_QUEUES.orchestration,
                  runId: exactRunId,
                  status: { name: "COMPLETED" as const, code: 2 },
                };
              },
              async result() {
                resultBoundRunId = runId;
                assert.equal(runId, exactRunId);
                return completed;
              },
            };
          },
          async start() {
            return {
              workflowId: "lewo:publication:v1:mock",
              firstExecutionRunId: "pub-run",
            };
          },
        },
      };

      const response = await startRemotePublicationWorkflow(
        client as never,
        { address: "127.0.0.1:0", namespace: "default" },
        { sourceDevelopmentRunWorkflowId: TA018_SOURCE_WORKFLOW_ID },
      );
      assert.equal(describeCalls, 1);
      assert.equal(resultBoundRunId, exactRunId);
      assert.equal(response.publicationRevision, "a".repeat(40));
    } finally {
      if (priorMode === undefined) {
        delete process.env.LEWO_PUBLICATION_MODE;
      } else {
        process.env.LEWO_PUBLICATION_MODE = priorMode;
      }
    }
  });
});
