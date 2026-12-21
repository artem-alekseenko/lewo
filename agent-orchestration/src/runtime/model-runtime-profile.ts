/**
 * Canonical serialization, digest, and atomic persistence for
 * model-runtime-profile/1 (TA029).
 *
 * Persistence lives under LEWO_STORAGE_ROOT (operator-local). The file is
 * not a credential store. Corrupt existing bytes are never overwritten.
 */

import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import {
  MODEL_RUNTIME_PROFILE_SCHEMA_VERSION,
  brandModelRuntimeProfileDigest,
  type ModelRuntimeProfile,
  type ModelRuntimeProfileDigest,
  type ModelRuntimeRoleSelection,
} from "../contracts/model-runtime-profile.js";
import { decodeModelRuntimeProfile } from "../decode/model-runtime-profile.js";
import { DecodeError } from "../decode/errors.js";
import { failBoundary } from "../storage/errors.js";
import {
  ensureDirContained,
  isInsideRoot,
  lookupContainedPath,
  readContainedFileBytes,
  resolveContainedPath,
} from "../storage/safe-path.js";

export const MODEL_RUNTIME_PROFILE_RELATIVE_SEGMENTS = [
  "model-runtime-profile",
  "profile.json",
] as const;

export const MODEL_RUNTIME_PROFILE_FILE_MODE = 0o440;
export const MODEL_RUNTIME_PROFILE_DIR_MODE = 0o700;

export type ModelRuntimeProfileConfigurationSource =
  | "model-runtime-profile"
  | "absent";

export interface LoadedModelRuntimeProfile {
  readonly profile: ModelRuntimeProfile;
  readonly digest: ModelRuntimeProfileDigest;
  readonly canonicalJson: string;
  readonly path: string;
  readonly configurationSource: "model-runtime-profile";
}

/**
 * Deterministic canonical JSON (explicit key order, trailing newline).
 */
export function canonicalizeModelRuntimeProfile(
  profile: ModelRuntimeProfile,
): string {
  const roleJson = (role: ModelRuntimeRoleSelection): string =>
    `{"backend":${JSON.stringify(role.backend)},"model":${JSON.stringify(role.model)},"reasoningEffort":${JSON.stringify(role.reasoningEffort)}}`;
  return (
    `{"schemaVersion":${JSON.stringify(MODEL_RUNTIME_PROFILE_SCHEMA_VERSION)},` +
    `"roles":{"executor":${roleJson(profile.roles.executor)},` +
    `"reviewer":${roleJson(profile.roles.reviewer)}}}\n`
  );
}

export function digestModelRuntimeProfile(
  profile: ModelRuntimeProfile,
): ModelRuntimeProfileDigest {
  const canonical = canonicalizeModelRuntimeProfile(profile);
  const hex = createHash("sha256").update(canonical, "utf8").digest("hex");
  return brandModelRuntimeProfileDigest(
    `${MODEL_RUNTIME_PROFILE_SCHEMA_VERSION}:sha256:${hex}`,
  );
}

export function modelRuntimeProfilePath(storageRoot: string): string {
  return resolveContainedPath(storageRoot, [
    ...MODEL_RUNTIME_PROFILE_RELATIVE_SEGMENTS,
  ]);
}

export type ReadModelRuntimeProfileResult =
  | { readonly kind: "loaded"; readonly loaded: LoadedModelRuntimeProfile }
  | { readonly kind: "absent" }
  | {
      readonly kind: "corrupt";
      readonly path: string;
      readonly reason: "invalid_json" | "decode_failed" | "unreadable";
    };

export function readModelRuntimeProfile(
  storageRoot: string,
): ReadModelRuntimeProfileResult {
  const lookup = lookupContainedPath(storageRoot, [
    ...MODEL_RUNTIME_PROFILE_RELATIVE_SEGMENTS,
  ]);
  if (lookup.kind === "missing") {
    return { kind: "absent" };
  }
  let bytes: Uint8Array;
  try {
    bytes = readContainedFileBytes(lookup.value, storageRoot);
  } catch {
    return { kind: "corrupt", path: lookup.value, reason: "unreadable" };
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(Buffer.from(bytes).toString("utf8"));
  } catch {
    return { kind: "corrupt", path: lookup.value, reason: "invalid_json" };
  }
  try {
    const profile = decodeModelRuntimeProfile(parsed);
    const canonicalJson = canonicalizeModelRuntimeProfile(profile);
    return {
      kind: "loaded",
      loaded: {
        profile,
        digest: digestModelRuntimeProfile(profile),
        canonicalJson,
        path: lookup.value,
        configurationSource: "model-runtime-profile",
      },
    };
  } catch (error) {
    if (error instanceof DecodeError) {
      return { kind: "corrupt", path: lookup.value, reason: "decode_failed" };
    }
    return { kind: "corrupt", path: lookup.value, reason: "decode_failed" };
  }
}

export function loadRequiredModelRuntimeProfile(
  storageRoot: string,
): LoadedModelRuntimeProfile {
  const result = readModelRuntimeProfile(storageRoot);
  if (result.kind === "absent") {
    failBoundary(
      "orchestration_invariant_failed",
      "model-runtime-profile missing; run development:models init",
    );
  }
  if (result.kind === "corrupt") {
    failBoundary(
      "orchestration_invariant_failed",
      `model-runtime-profile corrupt (${result.reason}); refusing to use or overwrite`,
    );
  }
  return result.loaded;
}

function writeAllSync(fd: number, bytes: Uint8Array): void {
  fs.writeFileSync(fd, bytes);
}

function fsyncParentDir(parentDir: string): void {
  let dirFd: number | undefined;
  try {
    dirFd = fs.openSync(parentDir, fs.constants.O_RDONLY);
    fs.fsyncSync(dirFd);
  } catch {
    // best-effort
  } finally {
    if (dirFd !== undefined) {
      try {
        fs.closeSync(dirFd);
      } catch {
        // ignore
      }
    }
  }
}

function unlinkQuiet(target: string): void {
  try {
    fs.unlinkSync(target);
  } catch {
    // ignore
  }
}

/**
 * Atomic persist. If an existing file is corrupt, refuse to overwrite.
 * Valid existing files may be replaced (operator `set`).
 */
export function persistModelRuntimeProfile(input: {
  storageRoot: string;
  profile: ModelRuntimeProfile;
}): LoadedModelRuntimeProfile {
  const decoded = decodeModelRuntimeProfile(input.profile);
  const canonicalJson = canonicalizeModelRuntimeProfile(decoded);
  const digest = digestModelRuntimeProfile(decoded);
  const bytes = Buffer.from(canonicalJson, "utf8");

  const existing = readModelRuntimeProfile(input.storageRoot);
  if (existing.kind === "corrupt") {
    failBoundary(
      "orchestration_invariant_failed",
      "refusing to overwrite corrupt model-runtime-profile",
    );
  }
  if (
    existing.kind === "loaded" &&
    existing.loaded.digest === digest &&
    existing.loaded.canonicalJson === canonicalJson
  ) {
    return existing.loaded;
  }

  ensureDirContained(input.storageRoot, ["model-runtime-profile"]);
  try {
    fs.chmodSync(
      resolveContainedPath(input.storageRoot, ["model-runtime-profile"], {
        mustExist: true,
      }),
      MODEL_RUNTIME_PROFILE_DIR_MODE,
    );
  } catch {
    // best-effort on filesystems that ignore mode
  }

  const finalAbs = resolveContainedPath(input.storageRoot, [
    ...MODEL_RUNTIME_PROFILE_RELATIVE_SEGMENTS,
  ]);
  const parentDir = path.dirname(finalAbs);
  const rootReal = fs.realpathSync(input.storageRoot);
  const tmpName = `.tmp-profile-${process.pid}-${Date.now()}-${Math.random().toString(16).slice(2)}`;
  const tmpAbs = path.join(parentDir, tmpName);
  if (!isInsideRoot(tmpAbs, rootReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "model-runtime-profile temp path escapes storage root",
    );
  }

  let fd: number | undefined;
  try {
    fd = fs.openSync(
      tmpAbs,
      fs.constants.O_WRONLY | fs.constants.O_CREAT | fs.constants.O_EXCL,
      0o600,
    );
    writeAllSync(fd, bytes);
    fs.fchmodSync(fd, MODEL_RUNTIME_PROFILE_FILE_MODE);
    fs.fsyncSync(fd);
    fs.closeSync(fd);
    fd = undefined;
    fs.renameSync(tmpAbs, finalAbs);
    fsyncParentDir(parentDir);
  } catch (error) {
    if (fd !== undefined) {
      try {
        fs.closeSync(fd);
      } catch {
        // ignore
      }
    }
    unlinkQuiet(tmpAbs);
    if (
      error instanceof Error &&
      error.name === "OrchestrationBoundaryError"
    ) {
      throw error;
    }
    failBoundary(
      "orchestration_invariant_failed",
      "model-runtime-profile persist failed",
    );
  }

  return {
    profile: decoded,
    digest,
    canonicalJson,
    path: finalAbs,
    configurationSource: "model-runtime-profile",
  };
}

/**
 * Inject profile authority into Worker/config env. Does not write secrets.
 * Logical Cursor model stays grok-4.6; invocation catalog id is separate.
 */
export function applyModelRuntimeProfileToEnv(
  env: NodeJS.ProcessEnv,
  profile: ModelRuntimeProfile,
  invocation: {
    readonly executorInvocationModel: string;
    readonly reviewerInvocationModel: string;
    readonly cursorCliProtocol?: "cursor" | "grok";
  },
): NodeJS.ProcessEnv {
  const executor = profile.roles.executor;
  const reviewer = profile.roles.reviewer;
  env.LEWO_EXECUTOR_BACKEND = executor.backend;
  env.LEWO_REVIEWER_BACKEND = reviewer.backend;
  env.LEWO_EXECUTOR_REASONING_EFFORT = executor.reasoningEffort;
  env.LEWO_REVIEWER_REASONING_EFFORT = reviewer.reasoningEffort;
  env.LEWO_EXECUTOR_INVOCATION_MODEL = invocation.executorInvocationModel;
  env.LEWO_REVIEWER_INVOCATION_MODEL = invocation.reviewerInvocationModel;
  if (invocation.cursorCliProtocol) env.LEWO_CURSOR_CLI_PROTOCOL = invocation.cursorCliProtocol;
  else delete env.LEWO_CURSOR_CLI_PROTOCOL;
  env.LEWO_MODEL_RUNTIME_PROFILE_DIGEST = digestModelRuntimeProfile(profile);
  applyRoleModelEnv(env, "EXECUTOR", executor.backend, executor.model);
  applyRoleModelEnv(env, "REVIEWER", reviewer.backend, reviewer.model);
  return env;
}

/** Exactly one LEWO_<ROLE>_<BACKEND>_MODEL key is set per role. */
function applyRoleModelEnv(
  env: NodeJS.ProcessEnv,
  role: "EXECUTOR" | "REVIEWER",
  backend: ModelRuntimeRoleSelection["backend"],
  model: string,
): void {
  const keys = {
    codex: `LEWO_${role}_CODEX_MODEL`,
    cursor: `LEWO_${role}_CURSOR_MODEL`,
    claude: `LEWO_${role}_CLAUDE_MODEL`,
  } as const;
  for (const [candidate, key] of Object.entries(keys)) {
    if (candidate === backend) {
      env[key] = model;
    } else {
      delete env[key];
    }
  }
}

export function resolveModelRuntimeStorageRoot(
  env: NodeJS.ProcessEnv,
): string {
  const raw = env.LEWO_STORAGE_ROOT?.trim();
  if (raw === undefined || raw.length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_STORAGE_ROOT must be set to load model-runtime-profile",
    );
  }
  if (!path.isAbsolute(raw)) {
    failBoundary(
      "orchestration_invariant_failed",
      "LEWO_STORAGE_ROOT must be an absolute path",
    );
  }
  return raw;
}
