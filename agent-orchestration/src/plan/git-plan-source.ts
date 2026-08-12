/**
 * Trusted read-only Git seam for exact-revision plan bytes (TA015).
 *
 * Reads `<planSourceRevision>:<sourcePlanLocator>` as a blob via argv-based
 * `git` invocation. Does not check out the working tree and does not accept
 * caller-controlled Git option injection.
 *
 * Exact-revision authority invariants (uniform for every trusted Git call):
 * - `GIT_NO_REPLACE_OBJECTS=1` — `refs/replace` cannot rewrite named objects
 * - `GIT_NO_LAZY_FETCH=1` — missing promisor objects fail closed (no remote fetch)
 * - `GIT_OPTIONAL_LOCKS=0` — read-only seam avoids optional lock acquisition
 */

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { decodeTreeRevision } from "../decode/stages.js";
import type { TreeRevision } from "../contracts/identifiers.js";
import { PLAN_MAX_SOURCE_FILE_BYTES } from "./bounds.js";
import { failPlan } from "./errors.js";
import { assertValidSourcePlanLocator } from "./locator.js";

const MAX_GIT_BUFFER = PLAN_MAX_SOURCE_FILE_BYTES + 64 * 1024;

/**
 * Fixed env overlay applied to every trusted plan Git invocation.
 * Exported for focused regression that the seam disables replace + lazy fetch.
 */
export const TRUSTED_PLAN_GIT_ENV = {
  LANG: "C",
  LC_ALL: "C",
  GIT_TERMINAL_PROMPT: "0",
  GIT_CONFIG_NOSYSTEM: "1",
  GIT_CONFIG_GLOBAL: "/dev/null",
  GIT_CONFIG_SYSTEM: "/dev/null",
  GIT_NO_REPLACE_OBJECTS: "1",
  GIT_NO_LAZY_FETCH: "1",
  GIT_OPTIONAL_LOCKS: "0",
} as const;

function baseTrustedGitEnv(): NodeJS.ProcessEnv {
  return {
    PATH: process.env.PATH,
    HOME: process.env.HOME,
    ...TRUSTED_PLAN_GIT_ENV,
  };
}

function runGitTrusted(
  args: readonly string[],
  options: {
    cwd: string;
    encoding?: "utf8" | "buffer";
    trimOutput?: boolean;
  },
): {
  stdout: string | Buffer;
  stderr: string;
  status: number | null;
  error: Error | undefined;
} {
  const encoding = options.encoding ?? "utf8";
  const result = spawnSync(
    "git",
    ["-c", "core.hooksPath=/dev/null", ...args],
    {
      cwd: options.cwd,
      env: baseTrustedGitEnv(),
      encoding,
      maxBuffer: MAX_GIT_BUFFER,
    },
  );
  const trim = options.trimOutput !== false;
  if (encoding === "buffer") {
    return {
      stdout: (result.stdout as Buffer | null) ?? Buffer.alloc(0),
      stderr: String(result.stderr ?? ""),
      status: result.status,
      error: result.error,
    };
  }
  const stdoutRaw = String(result.stdout ?? "");
  return {
    stdout: trim ? stdoutRaw.trim() : stdoutRaw,
    stderr: String(result.stderr ?? "").trim(),
    status: result.status,
    error: result.error,
  };
}

/**
 * Resolve and freeze an exact full commit id. Rejects abbreviated / non-commit.
 */
export function resolveExactPlanSourceRevision(
  repositoryRoot: string,
  revision: string,
): TreeRevision {
  if (typeof revision !== "string" || revision.length === 0) {
    failPlan(
      "invalid_plan_source_revision",
      "planSourceRevision must be a non-empty string",
    );
  }
  if (revision.includes("\0") || revision.includes(":")) {
    failPlan(
      "invalid_plan_source_revision",
      "planSourceRevision contains forbidden characters",
    );
  }
  // Require caller to already present a full hex id before Git round-trip.
  try {
    decodeTreeRevision(revision, "planSourceRevision");
  } catch {
    failPlan(
      "invalid_plan_source_revision",
      "planSourceRevision must be a full lowercase Git commit id",
    );
  }

  let repoReal: string;
  try {
    repoReal = fs.realpathSync(repositoryRoot);
  } catch {
    failPlan("invalid_bind_request", "repository root unavailable");
  }
  if (!fs.existsSync(path.join(repoReal, ".git"))) {
    failPlan("invalid_bind_request", "repository root is not a Git repository");
  }

  const verified = runGitTrusted(
    ["rev-parse", "--verify", `${revision}^{commit}`],
    { cwd: repoReal },
  );
  if (verified.error || verified.status !== 0) {
    failPlan(
      "invalid_plan_source_revision",
      "planSourceRevision does not resolve to a commit",
    );
  }
  const oid = String(verified.stdout);
  if (oid !== revision) {
    // Full id must round-trip exactly (no abbreviation expansion surprises).
    failPlan(
      "invalid_plan_source_revision",
      "planSourceRevision is not the exact full commit id",
    );
  }
  return decodeTreeRevision(oid, "planSourceRevision");
}

/**
 * Read plan file bytes from the exact commit:path object.
 * Working-tree content is never consulted.
 */
export function readPlanBlobAtRevision(input: {
  repositoryRoot: string;
  planSourceRevision: TreeRevision;
  sourcePlanLocator: string;
}): string {
  assertValidSourcePlanLocator(input.sourcePlanLocator);
  const revision = resolveExactPlanSourceRevision(
    input.repositoryRoot,
    input.planSourceRevision,
  );

  let repoReal: string;
  try {
    repoReal = fs.realpathSync(input.repositoryRoot);
  } catch {
    failPlan("invalid_bind_request", "repository root unavailable");
  }

  // Object name is commit:path — locator already forbids ':' and traversal.
  const objectName = `${revision}:${input.sourcePlanLocator}`;

  const typeResult = runGitTrusted(["cat-file", "-t", objectName], {
    cwd: repoReal,
  });
  if (typeResult.error) {
    failPlan("plan_blob_missing", "git cat-file type invocation failed");
  }
  if (typeResult.status !== 0) {
    failPlan(
      "plan_blob_missing",
      "plan path is missing at planSourceRevision",
    );
  }
  const objectType = String(typeResult.stdout);
  if (objectType !== "blob") {
    failPlan(
      "plan_object_not_blob",
      "plan path at revision is not a blob object",
    );
  }

  const sizeResult = runGitTrusted(["cat-file", "-s", objectName], {
    cwd: repoReal,
  });
  if (sizeResult.error || sizeResult.status !== 0) {
    failPlan("plan_blob_missing", "git cat-file size invocation failed");
  }
  const size = Number.parseInt(String(sizeResult.stdout), 10);
  if (!Number.isFinite(size) || size < 0) {
    failPlan("plan_blob_missing", "git cat-file returned invalid size");
  }
  if (size > PLAN_MAX_SOURCE_FILE_BYTES) {
    failPlan("plan_file_too_large", "plan source file exceeds maximum bytes");
  }

  const contentResult = runGitTrusted(["cat-file", "-p", objectName], {
    cwd: repoReal,
    encoding: "buffer",
    trimOutput: false,
  });
  if (contentResult.error || contentResult.status !== 0) {
    failPlan("plan_blob_missing", "git cat-file content invocation failed");
  }
  const bytes = contentResult.stdout as Buffer;
  if (bytes.byteLength !== size) {
    failPlan("plan_blob_missing", "git cat-file content size mismatch");
  }
  if (bytes.includes(0)) {
    failPlan("plan_parse_failed", "plan blob contains NUL");
  }
  // Strict/fatal UTF-8: plan authority must not silently normalize malformed
  // sequences (Node Buffer.toString("utf8") replaces them).
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    failPlan(
      "plan_invalid_utf8",
      "plan blob is not valid UTF-8",
    );
  }
}
