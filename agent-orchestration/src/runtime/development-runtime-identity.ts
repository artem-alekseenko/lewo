/**
 * Deterministic development runtime implementation identity (TA026).
 *
 * Proves which control-plane implementation a live runtime loaded — not file
 * mtimes, not process start timestamps, and not product-only Git HEAD.
 *
 * Boundary (inputs that change identity) — final preimage:
 *   - agent-orchestration/package.json (complete raw file bytes)
 *   - agent-orchestration/package-lock.json (dependency authority)
 *   - agent-orchestration/tsconfig.json (production `tsc -p tsconfig.json` build)
 *   - all regular files under agent-orchestration/src/ (runtime/workflow/
 *     activity/client implementation); walk is fail-closed
 *   - canonical core role → task-queue manifest
 *   - Node process.versions.node (behaviorally relevant runtime)
 *   - repositoryKey + realpath(repositoryRoot)
 *   - realpath(packageRoot)
 *
 * Explicitly NOT bound (product-only / operator noise):
 *   - repository HEAD / product commits under backend/
 *   - specs product plans / development-baseline.json
 *   - agent-orchestration/test/** and documentation markdown
 *   - tsconfig.test.json / tsconfig.type-tests.json (not production build)
 *   - dist/ contents alone (src + tsconfig are implementation authority;
 *     supervisor always rebuilds before Workers start)
 *
 * Conservatism: a test-only or comment-only change under src/ still changes
 * identity (false stale > false fresh). Symlinks and unreadable nodes under
 * the authority tree fail closed (never silently omitted).
 *
 * `runtimeInstanceId` is correlational / diagnostic only — not execution
 * authority. Execution authority is `runtimeIdentity` (+ live fencing).
 *
 * Wire grammar lives in `contracts/development-runtime-identity.ts` (Workflow-
 * safe). This module only computes digests from the filesystem.
 */

import fs from "node:fs";
import path from "node:path";
import { createHash } from "node:crypto";
import {
  DEVELOPMENT_RUNTIME_IDENTITY_SCHEMA,
  brandDevelopmentRuntimeIdentityDigest,
  type DevelopmentRuntimeIdentityDigest,
} from "../contracts/development-runtime-identity.js";
import {
  DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES,
} from "./development-runtime-roles.js";

export {
  DEVELOPMENT_RUNTIME_IDENTITY_SCHEMA,
  DEVELOPMENT_RUNTIME_IDENTITY_DIGEST_CHARS,
  DEVELOPMENT_RUNTIME_IDENTITY_DIGEST_PATTERN,
  brandDevelopmentRuntimeIdentityDigest,
  isDevelopmentRuntimeIdentityDigest,
  type DevelopmentRuntimeIdentityDigest,
} from "../contracts/development-runtime-identity.js";

/** @deprecated Prefer DEVELOPMENT_RUNTIME_IDENTITY_DIGEST_CHARS (same value). */
export const DEVELOPMENT_RUNTIME_IDENTITY_DIGEST_MAX_CHARS =
  `${DEVELOPMENT_RUNTIME_IDENTITY_SCHEMA}:sha256:`.length + 64;

/** Env injected into supervised Worker children; Activity assert reads this. */
export const LEWO_RUNTIME_IDENTITY_ENV = "LEWO_RUNTIME_IDENTITY";
export const LEWO_RUNTIME_INSTANCE_ID_ENV = "LEWO_RUNTIME_INSTANCE_ID";
export type DevelopmentRuntimeIdentityErrorCode =
  | "identity_source_unreadable"
  | "identity_source_symlink"
  | "identity_source_unexpected_node"
  | "identity_authority_missing"
  | "identity_bindings_invalid";

/**
 * Typed fail-closed identity computation error.
 * Messages are bounded labels — do not embed raw file contents.
 */
export class DevelopmentRuntimeIdentityError extends Error {
  override readonly name = "DevelopmentRuntimeIdentityError";
  readonly code: DevelopmentRuntimeIdentityErrorCode;

  constructor(code: DevelopmentRuntimeIdentityErrorCode, detail?: string) {
    super(detail === undefined ? code : `${code}: ${detail}`);
    this.code = code;
  }
}

export function isDevelopmentRuntimeIdentityError(
  error: unknown,
): error is DevelopmentRuntimeIdentityError {
  return error instanceof DevelopmentRuntimeIdentityError;
}

export interface DevelopmentRuntimeIdentityBindings {
  readonly repositoryKey: string;
  readonly repositoryRoot: string;
  readonly packageRoot: string;
  readonly nodeVersion: string;
}

export interface DevelopmentRuntimeIdentity {
  readonly schemaVersion: typeof DEVELOPMENT_RUNTIME_IDENTITY_SCHEMA;
  readonly runtimeIdentity: DevelopmentRuntimeIdentityDigest;
  readonly bindings: DevelopmentRuntimeIdentityBindings;
}

export interface ComputeDevelopmentRuntimeIdentityInput {
  readonly packageRoot: string;
  readonly repositoryKey: string;
  /** Must already be canonical (realpath). */
  readonly repositoryRoot: string;
  readonly nodeVersion?: string;
  /**
   * Canonical model-runtime-profile digest (TA029). Required — model
   * backend/model/effort participate in runtime identity. Credentials must
   * never be passed here.
   */
  readonly modelRuntimeProfileDigest: string;
}

function isDeniedRelativePath(relativePosix: string): boolean {
  return relativePosix === "" || relativePosix.startsWith("..");
}

function failIdentity(
  code: DevelopmentRuntimeIdentityErrorCode,
  detail?: string,
): never {
  throw new DevelopmentRuntimeIdentityError(code, detail);
}

/**
 * Recursively list regular files under src/, returning paths relative to src
 * with POSIX separators, sorted for digest stability.
 *
 * Fail-closed: readdir/lstat failures, symlinks, and unexpected node types
 * reject identity computation. Never silently omit a path build tooling could
 * consume.
 */
export function listIdentitySourceFiles(packageRoot: string): readonly string[] {
  const srcRoot = path.join(packageRoot, "src");
  let srcStat: fs.Stats;
  try {
    srcStat = fs.lstatSync(srcRoot);
  } catch {
    failIdentity("identity_authority_missing", "src");
  }
  if (srcStat.isSymbolicLink()) {
    failIdentity("identity_source_symlink", "src");
  }
  if (!srcStat.isDirectory()) {
    failIdentity("identity_source_unexpected_node", "src");
  }

  const out: string[] = [];

  const walk = (absDir: string, relPosix: string): void => {
    let entries: fs.Dirent[];
    try {
      entries = fs.readdirSync(absDir, { withFileTypes: true });
    } catch {
      failIdentity(
        "identity_source_unreadable",
        relPosix.length === 0 ? "src" : `src/${relPosix}`,
      );
    }
    entries.sort((a, b) => a.name.localeCompare(b.name));
    for (const entry of entries) {
      const childRel =
        relPosix.length === 0 ? entry.name : `${relPosix}/${entry.name}`;
      if (isDeniedRelativePath(childRel)) {
        failIdentity("identity_source_unexpected_node", `src/${childRel}`);
      }
      const childAbs = path.join(absDir, entry.name);
      let stat: fs.Stats;
      try {
        // lstat: do not follow symlinks.
        stat = fs.lstatSync(childAbs);
      } catch {
        failIdentity("identity_source_unreadable", `src/${childRel}`);
      }
      if (stat.isSymbolicLink()) {
        failIdentity("identity_source_symlink", `src/${childRel}`);
      }
      if (stat.isDirectory()) {
        walk(childAbs, childRel);
        continue;
      }
      if (stat.isFile()) {
        out.push(childRel);
        continue;
      }
      failIdentity("identity_source_unexpected_node", `src/${childRel}`);
    }
  };

  walk(srcRoot, "");
  out.sort((a, b) => a.localeCompare(b));
  return out;
}

function readRequiredAuthorityFile(
  packageRoot: string,
  relativeName: string,
  label: string,
): Buffer {
  const abs = path.join(packageRoot, relativeName);
  let stat: fs.Stats;
  try {
    stat = fs.lstatSync(abs);
  } catch {
    failIdentity("identity_authority_missing", label);
  }
  if (stat.isSymbolicLink()) {
    failIdentity("identity_source_symlink", label);
  }
  if (!stat.isFile()) {
    failIdentity("identity_source_unexpected_node", label);
  }
  try {
    return fs.readFileSync(abs);
  } catch {
    failIdentity("identity_source_unreadable", label);
  }
}

function canonicalCoreRoleManifest(): string {
  const rows = DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES.map((role) => ({
    role: role.role,
    taskQueue: role.taskQueue,
    requiredForCampaign: role.requiredForCampaign,
  }));
  return `${JSON.stringify(rows)}\n`;
}

function updateFile(
  hash: ReturnType<typeof createHash>,
  label: string,
  bytes: Buffer | string,
): void {
  hash.update(label);
  hash.update("\0");
  if (typeof bytes === "string") {
    hash.update(Buffer.from(bytes, "utf8"));
  } else {
    hash.update(bytes);
  }
  hash.update("\0");
}

/**
 * Compute the deterministic implementation identity for the local package.
 * Fail closed when required authority files are missing/unreadable/symlinked.
 */
export function computeDevelopmentRuntimeIdentity(
  input: ComputeDevelopmentRuntimeIdentityInput,
): DevelopmentRuntimeIdentity {
  let packageRoot: string;
  let repositoryRoot: string;
  try {
    packageRoot = fs.realpathSync(input.packageRoot);
    repositoryRoot = fs.realpathSync(input.repositoryRoot);
  } catch {
    failIdentity(
      "identity_bindings_invalid",
      "packageRoot/repositoryRoot realpath failed",
    );
  }

  if (input.repositoryKey.trim().length === 0) {
    failIdentity("identity_bindings_invalid", "repositoryKey required");
  }
  const profileDigest = input.modelRuntimeProfileDigest.trim();
  if (profileDigest.length === 0) {
    failIdentity("identity_bindings_invalid", "modelRuntimeProfileDigest required");
  }
  if (
    profileDigest.includes("\0") ||
    profileDigest.includes("\n") ||
    profileDigest.includes("\r")
  ) {
    failIdentity("identity_bindings_invalid", "modelRuntimeProfileDigest invalid");
  }

  const nodeVersion = input.nodeVersion ?? process.versions.node;
  const hash = createHash("sha256");
  hash.update(`${DEVELOPMENT_RUNTIME_IDENTITY_SCHEMA}\0`);

  updateFile(hash, "bindings.repositoryKey", input.repositoryKey);
  updateFile(hash, "bindings.repositoryRoot", repositoryRoot);
  updateFile(hash, "bindings.packageRoot", packageRoot);
  updateFile(hash, "bindings.nodeVersion", nodeVersion);
  updateFile(hash, "manifest.coreRoles", canonicalCoreRoleManifest());
  updateFile(hash, "modelRuntimeProfile.digest", profileDigest);

  // Complete package.json (raw bytes — not semantic JSON canonicalization).
  updateFile(
    hash,
    "package.json",
    readRequiredAuthorityFile(packageRoot, "package.json", "package.json"),
  );
  updateFile(
    hash,
    "package-lock.json",
    readRequiredAuthorityFile(
      packageRoot,
      "package-lock.json",
      "package-lock.json",
    ),
  );
  // Production build: `tsc -p tsconfig.json` (see package.json "build").
  updateFile(
    hash,
    "tsconfig.json",
    readRequiredAuthorityFile(packageRoot, "tsconfig.json", "tsconfig.json"),
  );

  const relativeFiles = listIdentitySourceFiles(packageRoot);
  if (relativeFiles.length === 0) {
    failIdentity("identity_authority_missing", "src has no hashable files");
  }
  for (const relative of relativeFiles) {
    const abs = path.join(packageRoot, "src", ...relative.split("/"));
    let stat: fs.Stats;
    try {
      stat = fs.lstatSync(abs);
    } catch {
      failIdentity("identity_source_unreadable", `src/${relative}`);
    }
    if (stat.isSymbolicLink()) {
      failIdentity("identity_source_symlink", `src/${relative}`);
    }
    if (!stat.isFile()) {
      failIdentity("identity_source_unexpected_node", `src/${relative}`);
    }
    let bytes: Buffer;
    try {
      bytes = fs.readFileSync(abs);
    } catch {
      failIdentity("identity_source_unreadable", `src/${relative}`);
    }
    updateFile(hash, `src/${relative}`, bytes);
  }

  const digest = hash.digest("hex");
  if (!/^[0-9a-f]{64}$/.test(digest)) {
    failIdentity("identity_bindings_invalid", "digest generation failed");
  }

  const runtimeIdentity = brandDevelopmentRuntimeIdentityDigest(
    `${DEVELOPMENT_RUNTIME_IDENTITY_SCHEMA}:sha256:${digest}`,
  );

  return {
    schemaVersion: DEVELOPMENT_RUNTIME_IDENTITY_SCHEMA,
    runtimeIdentity,
    bindings: {
      repositoryKey: input.repositoryKey,
      repositoryRoot,
      packageRoot,
      nodeVersion,
    },
  };
}

/**
 * Read the Worker-injected live identity from env (Activity-side check).
 */
export function readInjectedRuntimeIdentity(
  env: NodeJS.ProcessEnv = process.env,
): string | null {
  const raw = env[LEWO_RUNTIME_IDENTITY_ENV]?.trim();
  if (raw === undefined || raw.length === 0) {
    return null;
  }
  return raw;
}
