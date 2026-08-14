import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { assertValidRepositoryKey } from "../pure/keys.js";
import { resolveRequiredCapabilityRoots } from "../runtime/capability-roots.js";
import { loadRuntimeMode } from "../runtime/mode.js";
import type { PublisherFilesystemCapabilities } from "../runtime/role-capabilities.js";
import type { PublicationMode } from "../contracts/publication.js";
import {
  CANONICAL_GITHUB_API_BASE_URL,
} from "../pure/publication-authority.js";
import { failBoundary } from "../storage/errors.js";
import { assertSecureSecretFilePath } from "./secret-files.js";

export interface PublisherSshCredentials {
  kind: "ssh";
  privateKeyPath: string;
  knownHostsPath: string;
}

export interface PublisherGithubPrConfig {
  owner: string;
  repo: string;
  baseRef: string;
  /** Absolute path to token file — never loaded into Workflow authority. */
  tokenPath: string;
  /**
   * Exact GitHub API base URL used for bearer-token requests.
   *
   * Production `loadPublisherRuntimeConfig` always sets the hard-coded
   * canonical public GitHub endpoint. Test fixtures may inject a fake HTTP
   * base URL via direct `PublisherRuntimeConfig` construction — never via
   * production process.env authority.
   */
  apiBaseUrl: string;
}

export interface PublisherRuntimeConfig {
  capabilities: PublisherFilesystemCapabilities;
  publicationMode: PublicationMode;
  localRef: string;
  remoteUrl: string;
  remoteRef: string;
  ssh: PublisherSshCredentials;
  github?: PublisherGithubPrConfig;
}

/**
 * Validate a fully-qualified heads ref for trusted publication.
 * Same fail-closed policy as commit target refs.
 */
export function validatePublicationRef(ref: string, envLabel: string): string {
  const trimmed = ref.trim();
  if (trimmed.length === 0 || trimmed !== ref) {
    failBoundary(
      "orchestration_invariant_failed",
      `${envLabel} must be a fully-qualified refs/heads/… ref`,
    );
  }
  if (
    trimmed === "HEAD" ||
    trimmed.startsWith("refs/tags/") ||
    trimmed.startsWith("refs/remotes/") ||
    !trimmed.startsWith("refs/heads/") ||
    trimmed.length <= "refs/heads/".length
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      `${envLabel} must be a fully-qualified refs/heads/… ref`,
    );
  }
  for (let i = 0; i < trimmed.length; i += 1) {
    const code = trimmed.charCodeAt(i);
    if (code < 0x20 || code === 0x7f || trimmed[i] === " ") {
      failBoundary(
        "orchestration_invariant_failed",
        `${envLabel} contains whitespace or control characters`,
      );
    }
  }
  for (const component of trimmed.split("/")) {
    if (component.length === 0) {
      failBoundary(
        "orchestration_invariant_failed",
        `${envLabel} has empty path component`,
      );
    }
    if (component === "." || component === "..") {
      failBoundary(
        "orchestration_invariant_failed",
        `${envLabel} has '.' or '..' path component`,
      );
    }
    if (component.endsWith(".lock")) {
      failBoundary(
        "orchestration_invariant_failed",
        `${envLabel} has .lock suffix/component`,
      );
    }
  }
  if (trimmed.includes("*") || trimmed.includes("?") || trimmed.startsWith(":")) {
    failBoundary(
      "orchestration_invariant_failed",
      `${envLabel} must not be a wildcard or deletion refspec`,
    );
  }

  const result = spawnSync("git", ["check-ref-format", trimmed], {
    encoding: "utf8",
    env: {
      PATH: process.env.PATH,
      HOME: process.env.HOME,
      LANG: "C",
      LC_ALL: "C",
      GIT_TERMINAL_PROMPT: "0",
      GIT_CONFIG_NOSYSTEM: "1",
      GIT_CONFIG_GLOBAL: "/dev/null",
      GIT_CONFIG_SYSTEM: "/dev/null",
    },
  });
  if (result.error || result.status !== 0) {
    failBoundary(
      "orchestration_invariant_failed",
      `${envLabel} rejected by git check-ref-format`,
    );
  }
  return trimmed;
}

/**
 * Reject remote URLs that embed username/password/token credentials.
 */
export function validatePublicationRemoteUrl(url: string): string {
  const trimmed = url.trim();
  if (trimmed.length === 0 || trimmed !== url) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_PUBLICATION_REMOTE_URL must be a non-empty URL without surrounding whitespace",
    );
  }
  for (let i = 0; i < trimmed.length; i += 1) {
    const code = trimmed.charCodeAt(i);
    if (code < 0x20 || code === 0x7f || trimmed[i] === " ") {
      failBoundary(
        "orchestration_invariant_failed",
        "LEWO_PUBLICATION_REMOTE_URL contains whitespace or control characters",
      );
    }
  }
  // Reject userinfo credentials in URL forms (https://user:pass@host, https://token@host).
  if (/^[a-zA-Z][a-zA-Z0-9+.-]*:\/\/[^/]*@/.test(trimmed)) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_PUBLICATION_REMOTE_URL must not embed credentials",
    );
  }
  // Reject scp-like user@host:path with password-like forms is fine for SSH user;
  // but reject URL with explicit password separators in userinfo already handled.
  if (trimmed.includes("://") && trimmed.includes("@")) {
    try {
      const parsed = new URL(trimmed);
      if (parsed.username.length > 0 || parsed.password.length > 0) {
        failBoundary(
          "orchestration_invariant_failed",
          "LEWO_PUBLICATION_REMOTE_URL must not embed credentials",
        );
      }
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        "LEWO_PUBLICATION_REMOTE_URL is malformed",
      );
    }
  }
  return trimmed;
}

function validateGithubIdentity(value: string, label: string): string {
  const trimmed = value.trim();
  if (trimmed.length === 0 || trimmed !== value) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} must be a non-empty identity`,
    );
  }
  if (!/^[A-Za-z0-9_.-]+$/.test(trimmed)) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} has invalid characters`,
    );
  }
  return trimmed;
}

/**
 * Fail-closed publisher worker runtime config (TA018).
 *
 * Exact remote publication destination + SSH/GitHub secret file paths.
 * No model credentials; no ArtifactStore mutation; no commit ref-write;
 * no unrelated idempotency roots.
 */
export function loadPublisherRuntimeConfig(
  env: NodeJS.ProcessEnv = process.env,
): PublisherRuntimeConfig {
  const mode = loadRuntimeMode(env);
  const repositoryKeyRaw = env.LEWO_REPOSITORY_KEY?.trim();
  const repositoryRootRaw = env.LEWO_REPOSITORY_ROOT?.trim();
  const publicationModeRaw = env.LEWO_PUBLICATION_MODE?.trim();
  const localRefRaw = env.LEWO_PUBLICATION_LOCAL_REF;
  const remoteUrlRaw = env.LEWO_PUBLICATION_REMOTE_URL;
  const remoteRefRaw = env.LEWO_PUBLICATION_REMOTE_REF;
  const sshKeyRaw = env.LEWO_PUBLICATION_SSH_PRIVATE_KEY_PATH;
  const knownHostsRaw = env.LEWO_PUBLICATION_SSH_KNOWN_HOSTS_PATH;

  if (!repositoryKeyRaw) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_REPOSITORY_KEY must be set",
    );
  }
  try {
    assertValidRepositoryKey(repositoryKeyRaw);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_REPOSITORY_KEY is not a valid repositoryKey",
    );
  }
  if (!repositoryRootRaw || !path.isAbsolute(repositoryRootRaw)) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_REPOSITORY_ROOT must be an absolute path",
    );
  }
  if (publicationModeRaw !== "push" && publicationModeRaw !== "github_pr") {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_PUBLICATION_MODE must be push|github_pr",
    );
  }
  if (localRefRaw === undefined) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_PUBLICATION_LOCAL_REF must be set",
    );
  }
  if (remoteUrlRaw === undefined) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_PUBLICATION_REMOTE_URL must be set",
    );
  }
  if (remoteRefRaw === undefined) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_PUBLICATION_REMOTE_REF must be set",
    );
  }
  if (sshKeyRaw === undefined) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_PUBLICATION_SSH_PRIVATE_KEY_PATH must be set",
    );
  }
  if (knownHostsRaw === undefined) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_PUBLICATION_SSH_KNOWN_HOSTS_PATH must be set",
    );
  }

  const localRef = validatePublicationRef(
    localRefRaw,
    "LEWO_PUBLICATION_LOCAL_REF",
  );
  const remoteRef = validatePublicationRef(
    remoteRefRaw,
    "LEWO_PUBLICATION_REMOTE_REF",
  );
  const remoteUrl = validatePublicationRemoteUrl(remoteUrlRaw);
  const privateKeyPath = assertSecureSecretFilePath(
    sshKeyRaw,
    "LEWO_PUBLICATION_SSH_PRIVATE_KEY_PATH",
    "private_key",
  );
  const knownHostsPath = assertSecureSecretFilePath(
    knownHostsRaw,
    "LEWO_PUBLICATION_SSH_KNOWN_HOSTS_PATH",
    "known_hosts",
  );

  let github: PublisherGithubPrConfig | undefined;
  if (publicationModeRaw === "github_pr") {
    const ownerRaw = env.LEWO_PUBLICATION_GITHUB_OWNER;
    const repoRaw = env.LEWO_PUBLICATION_GITHUB_REPO;
    const baseRaw = env.LEWO_PUBLICATION_GITHUB_BASE_REF;
    const tokenRaw = env.LEWO_PUBLICATION_GITHUB_TOKEN_PATH;
    if (
      ownerRaw === undefined ||
      repoRaw === undefined ||
      baseRaw === undefined ||
      tokenRaw === undefined
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "github_pr mode requires LEWO_PUBLICATION_GITHUB_OWNER/REPO/BASE_REF/TOKEN_PATH",
      );
    }
    const owner = validateGithubIdentity(
      ownerRaw,
      "LEWO_PUBLICATION_GITHUB_OWNER",
    );
    const repo = validateGithubIdentity(
      repoRaw,
      "LEWO_PUBLICATION_GITHUB_REPO",
    );
    const baseRef = validatePublicationRef(
      baseRaw,
      "LEWO_PUBLICATION_GITHUB_BASE_REF",
    );
    if (baseRef === remoteRef) {
      failBoundary(
        "orchestration_invariant_failed",
        "GitHub PR head and base refs must differ",
      );
    }
    const tokenPath = assertSecureSecretFilePath(
      tokenRaw,
      "LEWO_PUBLICATION_GITHUB_TOKEN_PATH",
      "token",
    );
    // Production public-GitHub mode: hard-coded canonical endpoint only.
    // LEWO_PUBLICATION_GITHUB_API_BASE_URL is intentionally not production
    // runtime authority (prevents bearer-token redirection).
    if (env.LEWO_PUBLICATION_GITHUB_API_BASE_URL !== undefined) {
      failBoundary(
        "orchestration_invariant_failed",
        "LEWO_PUBLICATION_GITHUB_API_BASE_URL is not production authority; public GitHub uses the canonical API endpoint",
      );
    }
    github = {
      owner,
      repo,
      baseRef,
      tokenPath,
      apiBaseUrl: CANONICAL_GITHUB_API_BASE_URL,
    };
  }

  const roots = resolveRequiredCapabilityRoots(
    ["idempotency.publisher"] as const,
    env,
    mode,
  );

  let repositoryRoot: string;
  try {
    repositoryRoot = fs.realpathSync(repositoryRootRaw);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "publication storage/repository roots unavailable",
    );
  }
  let repoStat: fs.Stats;
  try {
    repoStat = fs.statSync(repositoryRoot);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_REPOSITORY_ROOT unavailable",
    );
  }
  if (!repoStat.isDirectory()) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_REPOSITORY_ROOT must be a directory",
    );
  }
  if (!fs.existsSync(path.join(repositoryRoot, ".git"))) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_REPOSITORY_ROOT must be a Git repository",
    );
  }

  return {
    capabilities: {
      idempotencyRoot: roots["idempotency.publisher"],
      repository: {
        repositoryKey: repositoryKeyRaw,
        repositoryRoot,
      },
    },
    publicationMode: publicationModeRaw,
    localRef,
    remoteUrl,
    remoteRef,
    ssh: {
      kind: "ssh",
      privateKeyPath,
      knownHostsPath,
    },
    ...(github !== undefined ? { github } : {}),
  };
}
