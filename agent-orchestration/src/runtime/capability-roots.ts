import fs from "node:fs";
import path from "node:path";
import { failBoundary } from "../storage/errors.js";
import { assertSafeStorageDirectory } from "../storage/safe-path.js";
import {
  CAPABILITY_ENV_KEYS,
  DEV_CAPABILITY_SEGMENTS,
  type StorageCapabilityId,
} from "./capability-ids.js";
import { loadRuntimeMode, type LewoRuntimeMode } from "./mode.js";

/**
 * Validated absolute realpath of an independently mountable capability root.
 * Opaque to Workflow/Event History — Activity/runtime only.
 */
export type CapabilityRoot = string;

export type CapabilityRootMap = Readonly<
  Partial<Record<StorageCapabilityId, CapabilityRoot>>
>;

export type RequiredCapabilityRoots<I extends StorageCapabilityId> = Readonly<
  Record<I, CapabilityRoot>
>;

/**
 * Shared production capability-root validator (TA013.1).
 *
 * Production:
 * - every configured root must be absolute
 * - must already exist (Worker MUST NOT create production capability roots)
 * - final target must be a real directory
 * - reject symlink capability roots
 * - reject paths whose canonical resolution changes via symlink traversal
 * - retain safe ownership/mode assumptions (no group/world write)
 * - reject forbidden aliases between distinct capabilities
 * - reject ancestor/descendant relationships that collapse independent mounts
 * - errors must not leak absolute infrastructure paths or secret material
 *
 * Development:
 * - may create directories under the local LEWO_STORAGE_ROOT derivation
 */
export function validateProductionCapabilityRoot(
  rawPath: string,
  label: string,
): CapabilityRoot {
  const trimmed = rawPath.trim();
  if (!trimmed || !path.isAbsolute(trimmed)) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} must be an absolute path`,
    );
  }

  let lst: fs.Stats;
  try {
    lst = fs.lstatSync(trimmed);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} must exist; production Workers do not create capability roots`,
    );
  }

  if (lst.isSymbolicLink()) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} must not be a symbolic link`,
    );
  }
  if (!lst.isDirectory()) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} must be a directory`,
    );
  }

  let real: string;
  try {
    real = fs.realpathSync(trimmed);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} unavailable`,
    );
  }

  // Lexical abs vs realpath must agree once symlink roots are rejected —
  // any residual mismatch indicates unexpected symlink traversal in parents.
  const lexical = path.resolve(trimmed);
  if (lexical !== real) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} canonical path diverges from configured path`,
    );
  }

  assertSafeStorageDirectory(real);
  return real;
}

/**
 * Development capability root: create if missing, then validate safety.
 * Still rejects symlink roots and unsafe modes.
 */
export function ensureDevelopmentCapabilityRoot(
  rawPath: string,
  label: string,
): CapabilityRoot {
  const trimmed = rawPath.trim();
  if (!trimmed || !path.isAbsolute(trimmed)) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} must be an absolute path`,
    );
  }

  try {
    fs.mkdirSync(trimmed, { recursive: true, mode: 0o750 });
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} unavailable`,
    );
  }

  let lst: fs.Stats;
  try {
    lst = fs.lstatSync(trimmed);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} unavailable`,
    );
  }
  if (lst.isSymbolicLink()) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} must not be a symbolic link`,
    );
  }
  if (!lst.isDirectory()) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} must be a directory`,
    );
  }

  let real: string;
  try {
    real = fs.realpathSync(trimmed);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} unavailable`,
    );
  }
  assertSafeStorageDirectory(real);
  return real;
}

function isPathPrefix(ancestor: string, descendant: string): boolean {
  if (ancestor === descendant) {
    return true;
  }
  const prefix = ancestor.endsWith(path.sep) ? ancestor : `${ancestor}${path.sep}`;
  return descendant.startsWith(prefix);
}

/**
 * Reject aliases and ancestor/descendant collapses among required capabilities.
 */
export function assertIndependentCapabilityRoots(
  roots: ReadonlyArray<{ id: StorageCapabilityId; root: CapabilityRoot }>,
): void {
  for (let i = 0; i < roots.length; i += 1) {
    for (let j = i + 1; j < roots.length; j += 1) {
      const a = roots[i]!;
      const b = roots[j]!;
      if (a.root === b.root) {
        failBoundary(
          "orchestration_invariant_failed",
          `capability roots ${a.id} and ${b.id} must not share the same path`,
        );
      }
      if (isPathPrefix(a.root, b.root) || isPathPrefix(b.root, a.root)) {
        failBoundary(
          "orchestration_invariant_failed",
          `capability roots ${a.id} and ${b.id} must not be ancestor/descendant`,
        );
      }
    }
  }
}

/**
 * Resolve a required set of capability roots for the current runtime mode.
 *
 * Production: each capability MUST be supplied via its LEWO_CAP_* env var.
 * LEWO_STORAGE_ROOT alone is rejected (not production authority).
 *
 * Development: LEWO_STORAGE_ROOT derives capability roots under `<root>/cap/…`
 * and creates them. Explicit LEWO_CAP_* overrides are allowed in development.
 */
export function resolveRequiredCapabilityRoots<I extends StorageCapabilityId>(
  required: readonly I[],
  env: NodeJS.ProcessEnv = process.env,
  mode: LewoRuntimeMode = loadRuntimeMode(env),
): RequiredCapabilityRoots<I> {
  if (required.length === 0) {
    return {} as RequiredCapabilityRoots<I>;
  }

  if (mode === "production") {
    return resolveProductionCapabilityRoots(required, env);
  }
  return resolveDevelopmentCapabilityRoots(required, env);
}

function resolveProductionCapabilityRoots<I extends StorageCapabilityId>(
  required: readonly I[],
  env: NodeJS.ProcessEnv,
): RequiredCapabilityRoots<I> {
  const legacy = env.LEWO_STORAGE_ROOT?.trim();
  const anyExplicit = required.some((id) => {
    const key = CAPABILITY_ENV_KEYS[id];
    const v = env[key]?.trim();
    return v !== undefined && v.length > 0;
  });

  if (legacy && !anyExplicit) {
    failBoundary(
      "orchestration_invariant_failed",
      "production mode rejects LEWO_STORAGE_ROOT as filesystem authority; configure explicit LEWO_CAP_* capability roots",
    );
  }

  const pairs: { id: StorageCapabilityId; root: CapabilityRoot }[] = [];
  const out = {} as Record<I, CapabilityRoot>;

  for (const id of required) {
    const envKey = CAPABILITY_ENV_KEYS[id];
    const raw = env[envKey]?.trim();
    if (!raw) {
      failBoundary(
        "orchestration_invariant_failed",
        `${envKey} must be set in production mode`,
      );
    }
    const root = validateProductionCapabilityRoot(raw, envKey);
    out[id] = root;
    pairs.push({ id, root });
  }

  assertIndependentCapabilityRoots(pairs);
  return out as RequiredCapabilityRoots<I>;
}

function resolveDevelopmentCapabilityRoots<I extends StorageCapabilityId>(
  required: readonly I[],
  env: NodeJS.ProcessEnv,
): RequiredCapabilityRoots<I> {
  const legacyRaw = env.LEWO_STORAGE_ROOT?.trim();
  let legacyRoot: string | undefined;
  if (legacyRaw) {
    if (!path.isAbsolute(legacyRaw)) {
      failBoundary(
        "orchestration_invariant_failed",
        "LEWO_STORAGE_ROOT must be an absolute path",
      );
    }
    try {
      fs.mkdirSync(legacyRaw, { recursive: true, mode: 0o750 });
      legacyRoot = fs.realpathSync(legacyRaw);
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        "LEWO_STORAGE_ROOT unavailable",
      );
    }
    assertSafeStorageDirectory(legacyRoot);
  }

  const pairs: { id: StorageCapabilityId; root: CapabilityRoot }[] = [];
  const out = {} as Record<I, CapabilityRoot>;

  for (const id of required) {
    const envKey = CAPABILITY_ENV_KEYS[id];
    const explicit = env[envKey]?.trim();
    let candidate: string;
    if (explicit && explicit.length > 0) {
      candidate = explicit;
    } else if (legacyRoot !== undefined) {
      candidate = path.join(legacyRoot, ...DEV_CAPABILITY_SEGMENTS[id]);
    } else {
      failBoundary(
        "orchestration_invariant_failed",
        `development mode requires LEWO_STORAGE_ROOT or ${envKey}`,
      );
    }
    const root = ensureDevelopmentCapabilityRoot(candidate, envKey);
    out[id] = root;
    pairs.push({ id, root });
  }

  assertIndependentCapabilityRoots(pairs);
  return out as RequiredCapabilityRoots<I>;
}

/**
 * Test/helper: materialize a full development capability layout under a base root.
 */
export function materializeDevelopmentCapabilityLayout(
  baseRoot: string,
  ids: readonly StorageCapabilityId[] = Object.keys(
    DEV_CAPABILITY_SEGMENTS,
  ) as StorageCapabilityId[],
): RequiredCapabilityRoots<StorageCapabilityId> {
  const env: NodeJS.ProcessEnv = {
    LEWO_RUNTIME_MODE: "development",
    LEWO_STORAGE_ROOT: baseRoot,
  };
  return resolveRequiredCapabilityRoots(ids, env, "development");
}
