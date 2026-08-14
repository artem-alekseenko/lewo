import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { failPublication } from "./errors.js";
import type { PublisherSshCredentials } from "./config.js";

const MAX_GIT_BUFFER = 16 * 1024 * 1024;
const COMMIT_OID_PATTERN = /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/;

/** Restricted Git and SSH environment for publisher child processes. */
export function buildPublisherGitEnv(input: {
  ssh: PublisherSshCredentials;
  extra?: NodeJS.ProcessEnv;
}): NodeJS.ProcessEnv {
  // Strict host verification; IdentityFile + UserKnownHostsFile only.
  // Never StrictHostKeyChecking=no. Never BatchMode=no.
  const sshCommand = [
    "ssh",
    "-oBatchMode=yes",
    "-oIdentitiesOnly=yes",
    "-oStrictHostKeyChecking=yes",
    `-oUserKnownHostsFile=${input.ssh.knownHostsPath}`,
    `-oIdentityFile=${input.ssh.privateKeyPath}`,
    "-oPreferredAuthentications=publickey",
    "-oPasswordAuthentication=no",
    "-oKbdInteractiveAuthentication=no",
  ].join(" ");

  const env: NodeJS.ProcessEnv = {
    PATH: process.env.PATH,
    LANG: "C",
    LC_ALL: "C",
    GIT_TERMINAL_PROMPT: "0",
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: "/dev/null",
    GIT_CONFIG_SYSTEM: "/dev/null",
    GIT_SSH_COMMAND: sshCommand,
    // Explicit empty HOME avoids ~/.gitconfig / credential.helper inheritance.
    HOME: "/var/empty",
    ...input.extra,
  };

  // Explicitly ensure ambient credential authority is absent.
  delete env.SSH_AUTH_SOCK;
  delete env.SSH_AGENT_PID;
  delete env.GIT_ASKPASS;
  delete env.SSH_ASKPASS;
  delete env.GIT_SSH;
  // GIT_SSH_COMMAND is set explicitly above.
  delete env.GIT_CONFIG_COUNT;
  delete env.GIT_CREDENTIAL_HELPER;
  delete env.GCM_INTERACTIVE;

  return env;
}

function classifyGitTransportFailure(status: number | null): never {
  // Do not persist raw stderr (may contain credential-bearing transport data).
  if (status === 128 || status === 1) {
    failPublication(
      "publication_remote_unavailable",
      "remote git transport failed",
    );
  }
  failPublication(
    "publication_failed_technical",
    "remote git command failed",
  );
}

function runPublisherGit(input: {
  args: readonly string[];
  cwd?: string;
  env: NodeJS.ProcessEnv;
  allowFailure?: boolean;
}): {
  stdout: string;
  status: number | null;
} {
  const result = spawnSync("git", ["-c", "core.hooksPath=/dev/null", ...input.args], {
    cwd: input.cwd,
    env: input.env,
    encoding: "utf8",
    maxBuffer: MAX_GIT_BUFFER,
  });
  if (result.error) {
    failPublication(
      "publication_failed_technical",
      "git invocation failed",
    );
  }
  const status = result.status;
  const stdout = (result.stdout ?? "").trim();
  if (status !== 0 && input.allowFailure !== true) {
    const stderr = (result.stderr ?? "").toLowerCase();
    if (
      stderr.includes("permission denied") ||
      stderr.includes("authentication") ||
      stderr.includes("publickey") ||
      stderr.includes("could not read username")
    ) {
      failPublication(
        "publication_authentication_failed",
        "remote git authentication failed",
      );
    }
    if (
      stderr.includes("non-fast-forward") ||
      stderr.includes("failed to push some refs") ||
      stderr.includes("rejected")
    ) {
      failPublication(
        "publication_remote_ref_conflict",
        "remote ref rejected non-fast-forward update",
      );
    }
    classifyGitTransportFailure(status);
  }
  return { stdout, status };
}

/**
 * Resolve the authoritative repository common objects directory for use as a
 * read-only alternate. Never inherits ambient caller-controlled alternates.
 */
export function resolveTrustedObjectsDirectory(repositoryRoot: string): string {
  const env = {
    PATH: process.env.PATH,
    HOME: "/var/empty",
    LANG: "C",
    LC_ALL: "C",
    GIT_TERMINAL_PROMPT: "0",
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: "/dev/null",
    GIT_CONFIG_SYSTEM: "/dev/null",
  };
  const result = spawnSync(
    "git",
    ["-c", "core.hooksPath=/dev/null", "rev-parse", "--path-format=absolute", "--git-common-dir"],
    {
      cwd: repositoryRoot,
      env,
      encoding: "utf8",
      maxBuffer: MAX_GIT_BUFFER,
    },
  );
  if (result.error || result.status !== 0) {
    failPublication(
      "publication_failed_technical",
      "trusted git common dir unavailable",
    );
  }
  const common = (result.stdout ?? "").trim();
  let objectsAbs: string;
  try {
    objectsAbs = fs.realpathSync(path.join(common, "objects"));
  } catch {
    failPublication(
      "publication_failed_technical",
      "trusted git object directory unavailable",
    );
  }
  if (!fs.statSync(objectsAbs).isDirectory()) {
    failPublication(
      "publication_failed_technical",
      "trusted git object directory unavailable",
    );
  }
  return objectsAbs;
}

/**
 * Prove the exact revision exists locally as a commit object.
 */
export function proveLocalCommitExists(
  repositoryRoot: string,
  revision: string,
): void {
  if (!COMMIT_OID_PATTERN.test(revision)) {
    failPublication(
      "publication_revision_mismatch",
      "publication revision grammar invalid",
    );
  }
  const env = {
    PATH: process.env.PATH,
    HOME: "/var/empty",
    LANG: "C",
    LC_ALL: "C",
    GIT_TERMINAL_PROMPT: "0",
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: "/dev/null",
    GIT_CONFIG_SYSTEM: "/dev/null",
  };
  const result = spawnSync(
    "git",
    ["-c", "core.hooksPath=/dev/null", "cat-file", "-t", revision],
    {
      cwd: repositoryRoot,
      env,
      encoding: "utf8",
      maxBuffer: MAX_GIT_BUFFER,
    },
  );
  if (result.error || result.status !== 0) {
    failPublication(
      "publication_revision_mismatch",
      "publication revision is not a local commit",
    );
  }
  if ((result.stdout ?? "").trim() !== "commit") {
    failPublication(
      "publication_revision_mismatch",
      "publication revision is not a commit object",
    );
  }
}

/**
 * Read the commit OID currently pointed to by a local fully-qualified ref.
 * Returns null when the ref is missing.
 */
export function readLocalRefCommit(
  repositoryRoot: string,
  ref: string,
): string | null {
  const env = {
    PATH: process.env.PATH,
    HOME: "/var/empty",
    LANG: "C",
    LC_ALL: "C",
    GIT_TERMINAL_PROMPT: "0",
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: "/dev/null",
    GIT_CONFIG_SYSTEM: "/dev/null",
  };
  const result = spawnSync(
    "git",
    [
      "-c",
      "core.hooksPath=/dev/null",
      "rev-parse",
      "--verify",
      "--quiet",
      `${ref}^{commit}`,
    ],
    {
      cwd: repositoryRoot,
      env,
      encoding: "utf8",
      maxBuffer: MAX_GIT_BUFFER,
    },
  );
  if (result.error) {
    failPublication(
      "publication_failed_technical",
      "local ref read failed",
    );
  }
  if (result.status !== 0) {
    return null;
  }
  const oid = (result.stdout ?? "").trim();
  if (!COMMIT_OID_PATTERN.test(oid)) {
    failPublication(
      "publication_local_ref_conflict",
      "local ref resolved to unexpected object id",
    );
  }
  return oid;
}

export type RemoteRefObservation =
  | { kind: "absent" }
  | { kind: "present"; oid: string }
  | { kind: "ambiguous" };

/**
 * Observe the exact configured remote ref via ls-remote.
 * Never mutates local authoritative repository state.
 */
export function observeRemoteRef(input: {
  remoteUrl: string;
  remoteRef: string;
  ssh: PublisherSshCredentials;
}): RemoteRefObservation {
  const env = buildPublisherGitEnv({ ssh: input.ssh });
  const result = spawnSync(
    "git",
    [
      "-c",
      "core.hooksPath=/dev/null",
      "ls-remote",
      "--exit-code",
      input.remoteUrl,
      input.remoteRef,
    ],
    {
      env,
      encoding: "utf8",
      maxBuffer: MAX_GIT_BUFFER,
    },
  );
  if (result.error) {
    failPublication(
      "publication_remote_unavailable",
      "remote observation invocation failed",
    );
  }
  // exit-code 2 = connection/error; 1/0 handled below when --exit-code used
  // Without matching refs, git ls-remote --exit-code returns 2 in some versions
  // and 0 with empty stdout in others. Treat empty as absent when status 0/2
  // without stderr authentication failures.
  const status = result.status;
  const stdout = (result.stdout ?? "").trim();
  const stderr = (result.stderr ?? "").toLowerCase();

  if (
    stderr.includes("permission denied") ||
    stderr.includes("authentication") ||
    stderr.includes("publickey")
  ) {
    failPublication(
      "publication_authentication_failed",
      "remote observation authentication failed",
    );
  }

  if (status !== 0 && status !== 2 && status !== 1) {
    failPublication(
      "publication_remote_unavailable",
      "remote observation failed",
    );
  }

  if (stdout.length === 0) {
    return { kind: "absent" };
  }

  const lines = stdout.split(/\r?\n/).filter((l) => l.length > 0);
  if (lines.length !== 1) {
    return { kind: "ambiguous" };
  }
  const parts = lines[0]!.split(/\s+/);
  if (parts.length < 2) {
    return { kind: "ambiguous" };
  }
  const oid = parts[0]!;
  const name = parts[1]!;
  if (!COMMIT_OID_PATTERN.test(oid) || name !== input.remoteRef) {
    return { kind: "ambiguous" };
  }
  return { kind: "present", oid };
}

export interface PrivatePublishContext {
  readonly gitDir: string;
  readonly env: NodeJS.ProcessEnv;
  readonly cleanup: () => void;
}

/**
 * Open a temporary private bare Git context that can read the trusted
 * repository object database via alternates without mutating the authoritative
 * local repository (no local ref/index/worktree/config/ODB writes).
 */
export function openPrivatePublishContext(input: {
  repositoryRoot: string;
  ssh: PublisherSshCredentials;
}): PrivatePublishContext {
  const trustedObjects = resolveTrustedObjectsDirectory(input.repositoryRoot);
  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-publish-"));
  const gitDir = path.join(tmpRoot, "bare.git");
  const initEnv = buildPublisherGitEnv({ ssh: input.ssh });
  const init = spawnSync(
    "git",
    ["-c", "core.hooksPath=/dev/null", "init", "--bare", gitDir],
    {
      env: initEnv,
      encoding: "utf8",
      maxBuffer: MAX_GIT_BUFFER,
    },
  );
  if (init.error || init.status !== 0) {
    try {
      fs.rmSync(tmpRoot, { recursive: true, force: true });
    } catch {
      // ignore
    }
    failPublication(
      "publication_failed_technical",
      "private publish context init failed",
    );
  }
  const alternatesPath = path.join(gitDir, "objects", "info", "alternates");
  fs.mkdirSync(path.dirname(alternatesPath), { recursive: true, mode: 0o700 });
  fs.writeFileSync(alternatesPath, `${trustedObjects}\n`, { mode: 0o600 });

  const env = buildPublisherGitEnv({
    ssh: input.ssh,
    extra: {
      GIT_DIR: gitDir,
    },
  });

  return {
    gitDir,
    env,
    cleanup: () => {
      try {
        fs.rmSync(tmpRoot, { recursive: true, force: true });
      } catch {
        // Best-effort cleanup of ephemeral publish storage.
      }
    },
  };
}

/**
 * Push exactly `<publicationRevision>:<remoteRef>` with no force flags.
 * Must be invoked only after local-ref proof and authority binding.
 */
export function pushExactRevision(input: {
  context: PrivatePublishContext;
  remoteUrl: string;
  publicationRevision: string;
  remoteRef: string;
}): void {
  const refspec = `${input.publicationRevision}:${input.remoteRef}`;
  // Explicit argv only — never --force / --force-with-lease / + / --mirror /
  // --all / --tags / wildcard / deletion / implicit push.default.
  runPublisherGit({
    args: ["push", input.remoteUrl, refspec],
    env: input.context.env,
  });
}

/**
 * Snapshot of authoritative repository identity used to prove publisher
 * did not mutate local refs / index / config / ODB.
 */
export function snapshotAuthoritativeRepositoryState(
  repositoryRoot: string,
): {
  head: string | null;
  indexHash: string | null;
  configHash: string | null;
  objectsCount: number;
} {
  const env = {
    PATH: process.env.PATH,
    HOME: "/var/empty",
    LANG: "C",
    LC_ALL: "C",
    GIT_TERMINAL_PROMPT: "0",
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: "/dev/null",
    GIT_CONFIG_SYSTEM: "/dev/null",
  };
  const headResult = spawnSync(
    "git",
    ["-c", "core.hooksPath=/dev/null", "rev-parse", "HEAD"],
    { cwd: repositoryRoot, env, encoding: "utf8", maxBuffer: MAX_GIT_BUFFER },
  );
  const head =
    headResult.status === 0 ? (headResult.stdout ?? "").trim() : null;

  const gitDirResult = spawnSync(
    "git",
    ["-c", "core.hooksPath=/dev/null", "rev-parse", "--path-format=absolute", "--git-dir"],
    { cwd: repositoryRoot, env, encoding: "utf8", maxBuffer: MAX_GIT_BUFFER },
  );
  const gitDir = (gitDirResult.stdout ?? "").trim();
  let indexHash: string | null = null;
  let configHash: string | null = null;
  let objectsCount = 0;
  if (gitDir.length > 0) {
    const indexPath = path.join(gitDir, "index");
    const configPath = path.join(gitDir, "config");
    try {
      if (fs.existsSync(indexPath)) {
        indexHash = fs.statSync(indexPath).mtimeMs.toString() + ":" +
          fs.statSync(indexPath).size.toString();
      }
    } catch {
      indexHash = null;
    }
    try {
      if (fs.existsSync(configPath)) {
        configHash = fs.readFileSync(configPath, "utf8");
      }
    } catch {
      configHash = null;
    }
    try {
      const objects = resolveTrustedObjectsDirectory(repositoryRoot);
      objectsCount = countFilesRecursive(objects);
    } catch {
      objectsCount = -1;
    }
  }
  return { head, indexHash, configHash, objectsCount };
}

function countFilesRecursive(root: string): number {
  let count = 0;
  const stack = [root];
  while (stack.length > 0) {
    const current = stack.pop()!;
    let entries: fs.Dirent[];
    try {
      entries = fs.readdirSync(current, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const entry of entries) {
      const full = path.join(current, entry.name);
      if (entry.isDirectory()) {
        stack.push(full);
      } else if (entry.isFile()) {
        count += 1;
      }
    }
  }
  return count;
}
