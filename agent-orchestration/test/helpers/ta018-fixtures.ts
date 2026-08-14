import { createServer, type IncomingMessage, type Server } from "node:http";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import type { DevelopmentRunCampaignCompletedResult } from "../../src/contracts/development-run.js";
import type { TaskDefinitionDigest, TaskPlanDigest } from "../../src/contracts/digests.js";
import type { TrustedTaskCompletion } from "../../src/contracts/development-run.js";
import type { PublisherRuntimeConfig } from "../../src/publication/config.js";
import { PublicationService } from "../../src/publication/service.js";
import { makeTempStorageRoot } from "../../src/storage/atomic-file.js";
import {
  makeDevCapabilityLayout,
  publisherCapabilitiesFromLayout,
  type DevCapabilityLayout,
} from "./ta013-capabilities.js";
import { makeGitRepo } from "./ta007-fixtures.js";

export const TA018_REPO_KEY = "demo-repo";
export const TA018_LOCAL_REF = "refs/heads/publish";
export const TA018_REMOTE_REF = "refs/heads/publish";
export const TA018_GITHUB_BASE_REF = "refs/heads/main";
export const TA018_PLAN_DIGEST =
  "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" as TaskPlanDigest;
export const TA018_SOURCE_WORKFLOW_ID =
  "lewo:development:v1:demo-repo:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

export const TA018_GITHUB_TOKEN_SENTINEL =
  "SYNTHETIC_LEWO_GITHUB_TOKEN_SENTINEL_DO_NOT_USE";
export const TA018_SSH_KEY_SENTINEL =
  "SYNTHETIC_LEWO_SSH_PRIVATE_KEY_SENTINEL_DO_NOT_USE";

function run(cwd: string, args: string[]): string {
  const result = spawnSync(args[0]!, args.slice(1), {
    cwd,
    encoding: "utf8",
  });
  if (result.status !== 0) {
    throw new Error(
      `command failed: ${args.join(" ")}\n${result.stderr ?? ""}`,
    );
  }
  return (result.stdout ?? "").trim();
}

export function writeSecretFile(
  dir: string,
  name: string,
  contents: string,
  mode = 0o600,
): string {
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  const abs = path.join(dir, name);
  fs.writeFileSync(abs, contents, { mode });
  return abs;
}

export interface PublicationRepoFixture {
  repoRoot: string;
  remoteRoot: string;
  publicationRevision: string;
  layout: DevCapabilityLayout;
  secretsDir: string;
  sshPrivateKeyPath: string;
  knownHostsPath: string;
  githubTokenPath: string;
}

/**
 * Authoritative local repo with publish branch at exact revision + bare remote.
 */
export function preparePublicationRepos(options?: {
  remoteRef?: string;
  seedRemote?: "absent" | "equal" | "ancestor" | "conflict";
}): PublicationRepoFixture {
  const { repoRoot, headCommit } = makeGitRepo();
  // Create a second commit on publish branch as publication tip.
  run(repoRoot, ["git", "checkout", "-b", "publish"]);
  fs.writeFileSync(path.join(repoRoot, "published.txt"), "publish-me\n", "utf8");
  run(repoRoot, ["git", "add", "published.txt"]);
  run(repoRoot, ["git", "commit", "-m", "publish tip"]);
  const publicationRevision = run(repoRoot, ["git", "rev-parse", "HEAD"]);

  const remoteRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-pub-remote-"));
  run(remoteRoot, ["git", "init", "--bare"]);

  const seed = options?.seedRemote ?? "absent";
  const remoteRef = options?.remoteRef ?? TA018_REMOTE_REF;
  if (seed === "equal") {
    run(repoRoot, [
      "git",
      "push",
      remoteRoot,
      `${publicationRevision}:${remoteRef}`,
    ]);
  } else if (seed === "ancestor") {
    run(repoRoot, [
      "git",
      "push",
      remoteRoot,
      `${headCommit}:${remoteRef}`,
    ]);
  } else if (seed === "conflict") {
    // Divergent commit not ancestor of publication tip.
    const conflictRepo = fs.mkdtempSync(
      path.join(os.tmpdir(), "lewo-pub-conflict-"),
    );
    run(conflictRepo, ["git", "init"]);
    run(conflictRepo, ["git", "config", "user.email", "c@example.test"]);
    run(conflictRepo, ["git", "config", "user.name", "C"]);
    fs.writeFileSync(path.join(conflictRepo, "x.txt"), "conflict\n", "utf8");
    run(conflictRepo, ["git", "add", "x.txt"]);
    run(conflictRepo, ["git", "commit", "-m", "conflict"]);
    const conflictOid = run(conflictRepo, ["git", "rev-parse", "HEAD"]);
    run(conflictRepo, [
      "git",
      "push",
      remoteRoot,
      `${conflictOid}:${remoteRef}`,
    ]);
  }

  const layout = makeDevCapabilityLayout("lewo-ta018-");
  const secretsDir = path.join(layout.baseRoot, "secrets");
  const sshPrivateKeyPath = writeSecretFile(
    secretsDir,
    "id_ed25519",
    `${TA018_SSH_KEY_SENTINEL}\n-----BEGIN OPENSSH PRIVATE KEY-----\ndummy\n-----END OPENSSH PRIVATE KEY-----\n`,
  );
  const knownHostsPath = writeSecretFile(
    secretsDir,
    "known_hosts",
    "github.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl\n",
    0o644,
  );
  const githubTokenPath = writeSecretFile(
    secretsDir,
    "github_token",
    `${TA018_GITHUB_TOKEN_SENTINEL}\n`,
  );

  return {
    repoRoot,
    remoteRoot,
    publicationRevision,
    layout,
    secretsDir,
    sshPrivateKeyPath,
    knownHostsPath,
    githubTokenPath,
  };
}

export function buildCompletedDevelopmentRunResult(input: {
  publicationRevision: string;
  planDigest?: TaskPlanDigest;
  sourceRepositoryKey?: string;
}): DevelopmentRunCampaignCompletedResult {
  const completion: TrustedTaskCompletion = {
    planDigest: input.planDigest ?? TA018_PLAN_DIGEST,
    taskKey: "t001",
    definitionDigest:
      "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb" as TaskDefinitionDigest,
    acceptedRevision: input.publicationRevision,
    committedRevision: input.publicationRevision,
    sourceRunTaskWorkflowId: "lewo:run:v1:demo-repo:t001",
    sourceRunTaskFirstExecutionRunId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
    commitWorkflowId: "lewo:commit:v1:aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
  };
  return {
    schemaVersion: "development-run-result/1",
    outcome: "completed",
    planDigest: input.planDigest ?? TA018_PLAN_DIGEST,
    sourceRepositoryKey: input.sourceRepositoryKey ?? TA018_REPO_KEY,
    planSourceRevision: input.publicationRevision,
    sourcePlanLocator: "specs/tasks.md",
    executionBaseRevision: input.publicationRevision,
    completed: [completion],
  };
}

/** Shared identity fields for non-completed campaign terminal fixtures. */
export function buildDevelopmentRunIdentityFields(input?: {
  publicationRevision?: string;
  planDigest?: TaskPlanDigest;
  sourceRepositoryKey?: string;
  taskKey?: string;
}) {
  const revision = input?.publicationRevision ?? "a".repeat(40);
  return {
    planDigest: input?.planDigest ?? TA018_PLAN_DIGEST,
    sourceRepositoryKey: input?.sourceRepositoryKey ?? TA018_REPO_KEY,
    planSourceRevision: revision,
    sourcePlanLocator: "specs/tasks.md",
    executionBaseRevision: revision,
    taskKey: input?.taskKey ?? "t001",
    definitionDigest:
      "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb" as TaskDefinitionDigest,
    sourceRunTaskWorkflowId: "lewo:run:v1:demo-repo:t001",
    sourceRunTaskFirstExecutionRunId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
  };
}

export function makePublisherRuntimeConfig(input: {
  fixture: PublicationRepoFixture;
  mode?: "push" | "github_pr";
  githubApiBaseUrl?: string;
  remoteUrl?: string;
  localRef?: string;
  remoteRef?: string;
}): PublisherRuntimeConfig {
  const mode = input.mode ?? "push";
  const capabilities = publisherCapabilitiesFromLayout(input.fixture.layout, {
    repositoryKey: TA018_REPO_KEY,
    repositoryRoot: input.fixture.repoRoot,
  });
  const config: PublisherRuntimeConfig = {
    capabilities,
    publicationMode: mode,
    localRef: input.localRef ?? TA018_LOCAL_REF,
    remoteUrl: input.remoteUrl ?? input.fixture.remoteRoot,
    remoteRef: input.remoteRef ?? TA018_REMOTE_REF,
    ssh: {
      kind: "ssh",
      privateKeyPath: input.fixture.sshPrivateKeyPath,
      knownHostsPath: input.fixture.knownHostsPath,
    },
  };
  if (mode === "github_pr") {
    config.github = {
      owner: "lewo-test",
      repo: "lewo",
      baseRef: TA018_GITHUB_BASE_REF,
      tokenPath: input.fixture.githubTokenPath,
      apiBaseUrl: input.githubApiBaseUrl ?? "http://127.0.0.1:9",
    };
  }
  return config;
}

export function makePublicationService(input: {
  fixture: PublicationRepoFixture;
  mode?: "push" | "github_pr";
  githubApiBaseUrl?: string;
  hooks?: ConstructorParameters<typeof PublicationService>[0]["hooks"];
}): PublicationService {
  const configInput: Parameters<typeof makePublisherRuntimeConfig>[0] = {
    fixture: input.fixture,
  };
  if (input.mode !== undefined) {
    configInput.mode = input.mode;
  }
  if (input.githubApiBaseUrl !== undefined) {
    configInput.githubApiBaseUrl = input.githubApiBaseUrl;
  }
  return new PublicationService({
    config: makePublisherRuntimeConfig(configInput),
    ...(input.hooks !== undefined ? { hooks: input.hooks } : {}),
  });
}

export function publisherEnvFromFixture(
  fixture: PublicationRepoFixture,
  extra: NodeJS.ProcessEnv = {},
): NodeJS.ProcessEnv {
  return {
    LEWO_RUNTIME_MODE: "development",
    LEWO_STORAGE_ROOT: fixture.layout.baseRoot,
    LEWO_REPOSITORY_KEY: TA018_REPO_KEY,
    LEWO_REPOSITORY_ROOT: fixture.repoRoot,
    LEWO_PUBLICATION_MODE: "push",
    LEWO_PUBLICATION_LOCAL_REF: TA018_LOCAL_REF,
    LEWO_PUBLICATION_REMOTE_URL: fixture.remoteRoot,
    LEWO_PUBLICATION_REMOTE_REF: TA018_REMOTE_REF,
    LEWO_PUBLICATION_SSH_PRIVATE_KEY_PATH: fixture.sshPrivateKeyPath,
    LEWO_PUBLICATION_SSH_KNOWN_HOSTS_PATH: fixture.knownHostsPath,
    ...extra,
  };
}

export function readRemoteRef(
  remoteRoot: string,
  ref: string,
): string | null {
  const result = spawnSync(
    "git",
    ["--git-dir", remoteRoot, "rev-parse", "--verify", "--quiet", `${ref}^{commit}`],
    { encoding: "utf8" },
  );
  if (result.status !== 0) {
    return null;
  }
  return (result.stdout ?? "").trim();
}

export interface FakeGithubServer {
  baseUrl: string;
  close: () => Promise<void>;
  pulls: Array<{
    number: number;
    html_url: string;
    state: string;
    merged?: boolean;
    head: { ref: string; sha: string };
    base: { ref: string };
  }>;
  /**
   * Authoritative head SHA stored on the listable PR after create
   * (used by re-observation). Required for empty/omit/malformed create
   * response tests that still need a recoverable list state.
   */
  nextCreateHeadSha: string | null;
  /**
   * Create HTTP response head.sha policy:
   * - `exact` (default): response uses nextCreateHeadSha
   * - `empty`: response sha is ""
   * - `omit`: response omits sha
   * - `malformed`: response sha is "not-a-git-sha"
   * - `wrong`: response sha is a different valid 40-hex
   */
  createResponseShaMode: "exact" | "empty" | "omit" | "malformed" | "wrong";
  /** When createResponseShaMode is wrong, optional override (defaults to fff…f). */
  wrongCreateHeadSha: string | null;
  /**
   * When true, create persists nothing listable (re-observe cannot prove).
   */
  persistCreatedPull: boolean;
  createCalls: number;
  /** Hosts that received Authorization bearer requests (for drift tests). */
  authorizedRequestHosts: string[];
}

/**
 * Deterministic fake GitHub HTTP API for PR list/create.
 */
export async function startFakeGithubServer(options?: {
  initialPulls?: FakeGithubServer["pulls"];
}): Promise<FakeGithubServer> {
  const state: FakeGithubServer = {
    baseUrl: "",
    close: async () => undefined,
    pulls: [...(options?.initialPulls ?? [])],
    nextCreateHeadSha: null,
    createResponseShaMode: "exact",
    wrongCreateHeadSha: null,
    persistCreatedPull: true,
    createCalls: 0,
    authorizedRequestHosts: [],
  };

  const server: Server = createServer((req, res) => {
    void handleGithubRequest(req, res, state);
  });

  await new Promise<void>((resolve) => {
    server.listen(0, "127.0.0.1", () => resolve());
  });
  const addr = server.address();
  if (addr === null || typeof addr === "string") {
    throw new Error("fake github server address unavailable");
  }
  state.baseUrl = `http://127.0.0.1:${addr.port}`;
  state.close = () =>
    new Promise<void>((resolve, reject) => {
      server.close((err) => (err ? reject(err) : resolve()));
    });
  return state;
}

async function readBody(req: IncomingMessage): Promise<string> {
  const chunks: Buffer[] = [];
  for await (const chunk of req) {
    chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk));
  }
  return Buffer.concat(chunks).toString("utf8");
}

async function handleGithubRequest(
  req: IncomingMessage,
  res: import("node:http").ServerResponse,
  state: FakeGithubServer,
): Promise<void> {
  const auth = req.headers.authorization ?? "";
  if (auth.startsWith("Bearer ")) {
    state.authorizedRequestHosts.push(new URL(state.baseUrl).host);
  }
  if (!auth.includes(TA018_GITHUB_TOKEN_SENTINEL)) {
    res.writeHead(401, { "content-type": "application/json" });
    res.end(JSON.stringify({ message: "bad credentials" }));
    return;
  }

  const url = new URL(req.url ?? "/", state.baseUrl);
  if (req.method === "GET" && url.pathname.endsWith("/pulls")) {
    const head = url.searchParams.get("head") ?? "";
    const base = url.searchParams.get("base") ?? "";
    const headBranch = head.includes(":") ? head.split(":")[1]! : head;
    const filtered = state.pulls.filter(
      (p) => p.head.ref === headBranch && p.base.ref === base,
    );
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify(filtered));
    return;
  }

  if (req.method === "POST" && url.pathname.endsWith("/pulls")) {
    const body = JSON.parse(await readBody(req)) as {
      title?: string;
      body?: string;
      head?: string;
      base?: string;
    };
    state.createCalls += 1;
    const number = 1000 + state.createCalls;
    const storedSha =
      state.nextCreateHeadSha ??
      state.pulls.find((p) => p.head.ref === (body.head ?? "publish"))?.head
        .sha ??
      "0".repeat(40);
    const created = {
      number,
      html_url: `${state.baseUrl}/pulls/${number}`,
      state: "open",
      head: {
        ref: body.head ?? "publish",
        sha: storedSha,
      },
      base: { ref: body.base ?? "main" },
    };
    if (state.persistCreatedPull) {
      state.pulls.push(created);
    }

    const responseHead: { ref: string; sha?: string } = {
      ref: body.head ?? "publish",
    };
    switch (state.createResponseShaMode) {
      case "exact":
        responseHead.sha = storedSha;
        break;
      case "empty":
        responseHead.sha = "";
        break;
      case "omit":
        break;
      case "malformed":
        responseHead.sha = "not-a-git-sha";
        break;
      case "wrong":
        responseHead.sha = state.wrongCreateHeadSha ?? "f".repeat(40);
        break;
    }

    res.writeHead(201, { "content-type": "application/json" });
    res.end(
      JSON.stringify({
        number,
        html_url: created.html_url,
        state: "open",
        head: responseHead,
        base: { ref: body.base ?? "main" },
      }),
    );
    return;
  }

  res.writeHead(404, { "content-type": "application/json" });
  res.end(JSON.stringify({ message: "not found" }));
}

export function makeEmptyTempRoot(): string {
  return makeTempStorageRoot("lewo-ta018-empty-");
}
