/**
 * Local durable-state retention + SnapshotObject mark-and-sweep (TA013.3).
 *
 * Run scopes are NEVER pruned by filename age alone.
 * Closed-scope baseline: Temporal retention (30d) + 7d grace = 37d.
 * Ambiguous Temporal lookup ⇒ retain / fail closed.
 *
 * Filesystem deletion authority MUST be derived:
 *   trusted capability root + validated logical identity → contained path
 * Never: input JSON → arbitrary filesystem path
 */

import fs from "node:fs";
import path from "node:path";
import { STORAGE_CAPABILITY_IDS } from "../runtime/capability-ids.js";
import { hashToSafeFileStem } from "../storage/opaque-id.js";
import {
  assertSafePathSegment,
  resolveContainedPath,
} from "../storage/safe-path.js";
import {
  LOCAL_CLOSED_SCOPE_RETENTION_DAYS,
  TEMPORAL_NAMESPACE_RETENTION_DAYS,
} from "./recovery-model.js";

export {
  LOCAL_CLOSED_SCOPE_RETENTION_DAYS,
  TEMPORAL_NAMESPACE_RETENTION_DAYS,
};

export const RESTIC_KEEP_DAILY = 7;
export const RESTIC_KEEP_WEEKLY = 5;
export const RESTIC_KEEP_MONTHLY = 12;

export const RELEASE_KEEP_MINIMUM = 3;

/** Capability classes covered by run-scope retention deletion. */
export const RUN_SCOPE_RETENTION_CAPABILITIES = [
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
  "executor-attempts",
  "reviewer-attempts",
  "reviewer-protocol-diagnostics",
  "reviewer-views",
  "reviewer-provider-state",
] as const;

export const SNAPSHOT_OBJECTS_CAPABILITY = "snapshot-objects" as const;
export const IMMUTABLE_RELEASES_CLASS = "immutable-releases" as const;

export type ScopeRetentionDecision =
  | { action: "retain"; reason: string }
  | { action: "delete_candidate"; reason: string }
  | { action: "fail_closed"; reason: string };

export interface ScopeRetentionInput {
  readonly scopeKey: string;
  readonly closedAtUtc: string | null;
  readonly isOpen: boolean | null;
  readonly nowUtc: string;
  /** True when Temporal visibility/history lookup could not prove closed. */
  readonly temporalLookupAmbiguous: boolean;
  /** ReadyForCommit / commit authority still required for this scope. */
  readonly commitAuthorityRequired: boolean;
  readonly closedRetentionDays?: number;
}

export function decideScopeRetention(
  input: ScopeRetentionInput,
): ScopeRetentionDecision {
  if (input.temporalLookupAmbiguous) {
    return {
      action: "fail_closed",
      reason: "ambiguous Temporal lookup; retain",
    };
  }
  if (input.isOpen === null) {
    return {
      action: "fail_closed",
      reason: "open/closed status unknown; retain",
    };
  }
  if (input.isOpen) {
    return { action: "retain", reason: "open Workflow Execution" };
  }
  if (input.commitAuthorityRequired) {
    return {
      action: "retain",
      reason: "commit authority / ReadyForCommit source still required",
    };
  }
  if (!input.closedAtUtc) {
    return {
      action: "fail_closed",
      reason: "closed scope missing closedAtUtc; retain",
    };
  }
  const closedMs = Date.parse(input.closedAtUtc);
  const nowMs = Date.parse(input.nowUtc);
  if (!Number.isFinite(closedMs) || !Number.isFinite(nowMs)) {
    return {
      action: "fail_closed",
      reason: "unparseable timestamps; retain",
    };
  }
  const days =
    input.closedRetentionDays ?? LOCAL_CLOSED_SCOPE_RETENTION_DAYS;
  const ageDays = (nowMs - closedMs) / (24 * 60 * 60 * 1000);
  if (ageDays < days) {
    return {
      action: "retain",
      reason: `closed age ${ageDays.toFixed(2)}d < ${days}d baseline`,
    };
  }
  return {
    action: "delete_candidate",
    reason: `closed age ${ageDays.toFixed(2)}d >= ${days}d baseline`,
  };
}

export interface SnapshotGcObject {
  readonly objectId: string;
  readonly mtimeUtc: string;
}

export interface SnapshotGcAuthRecord {
  readonly path: string;
  readonly referencedObjectIds: readonly string[];
  /**
   * Structural/cryptographic validity established by the caller after reading
   * canonical storage. Never trust a caller-supplied boolean without validation.
   */
  readonly structurallyValid: boolean;
}

export type SnapshotGcDecision =
  | {
      action: "delete";
      objectId: string;
      reason: string;
    }
  | {
      action: "retain";
      objectId: string;
      reason: string;
    }
  | {
      action: "abort";
      reason: string;
    };

/**
 * Mark-and-sweep SnapshotObject GC.
 * Corrupt/ambiguous authorization ⇒ abort entire sweep (fail closed).
 * Never follow symlinks (caller must pre-filter).
 */
export function planSnapshotObjectGc(input: {
  objects: readonly SnapshotGcObject[];
  authorizations: readonly SnapshotGcAuthRecord[];
  nowUtc: string;
  graceDays: number;
}): SnapshotGcDecision[] {
  for (const auth of input.authorizations) {
    if (!auth.structurallyValid) {
      return [
        {
          action: "abort",
          reason: `corrupt/ambiguous authorization at ${auth.path}`,
        },
      ];
    }
  }

  const marked = new Set<string>();
  for (const auth of input.authorizations) {
    for (const id of auth.referencedObjectIds) {
      marked.add(id);
    }
  }

  const nowMs = Date.parse(input.nowUtc);
  const out: SnapshotGcDecision[] = [];
  for (const obj of input.objects) {
    if (marked.has(obj.objectId)) {
      out.push({
        action: "retain",
        objectId: obj.objectId,
        reason: "referenced by retained authorization",
      });
      continue;
    }
    const mtimeMs = Date.parse(obj.mtimeUtc);
    if (!Number.isFinite(mtimeMs) || !Number.isFinite(nowMs)) {
      out.push({
        action: "retain",
        objectId: obj.objectId,
        reason: "unparseable mtime; retain",
      });
      continue;
    }
    const ageDays = (nowMs - mtimeMs) / (24 * 60 * 60 * 1000);
    if (ageDays < input.graceDays) {
      out.push({
        action: "retain",
        objectId: obj.objectId,
        reason: `unreferenced but within ${input.graceDays}d grace`,
      });
      continue;
    }
    out.push({
      action: "delete",
      objectId: obj.objectId,
      reason: `unreferenced and age ${ageDays.toFixed(2)}d >= grace`,
    });
  }
  return out;
}

/** Reject symlink traversal for retention paths. */
export function assertNotSymlink(absPath: string): void {
  const st = fs.lstatSync(absPath);
  if (st.isSymbolicLink()) {
    throw new Error(`symlink rejected: ${absPath}`);
  }
}

/**
 * Validate SnapshotObjectId and derive its contained leaf under the canonical
 * snapshot-objects capability root. Rejects .., separators, alternate roots,
 * and symlinks at every ancestor boundary.
 */
export function assertValidSnapshotObjectId(objectId: string): void {
  if (
    !objectId ||
    objectId.includes("/") ||
    objectId.includes("\\") ||
    objectId.includes("..") ||
    path.isAbsolute(objectId)
  ) {
    throw new Error("malformed SnapshotObjectId");
  }
  assertSafePathSegment(objectId, "SnapshotObjectId");
  if (!/^so1\.[0-9a-f]{64}$/.test(objectId)) {
    throw new Error("malformed SnapshotObjectId format");
  }
}

/**
 * Derive SnapshotObject leaf path. NEVER accepts an absolute delete path.
 */
export function deriveSnapshotObjectPath(input: {
  snapshotObjectsRoot: string;
  objectId: string;
}): string {
  assertValidSnapshotObjectId(input.objectId);
  assertNotSymlink(input.snapshotObjectsRoot);
  // Existing layout: <cap-root>/snapshots/objects/<objectId>
  return resolveContainedPath(
    input.snapshotObjectsRoot,
    ["snapshots", "objects", input.objectId],
    { mustExist: false },
  );
}

/**
 * Delete a SnapshotObject by derived path only. Verifies regular file and
 * rejects symlinks at root, ancestors, and leaf.
 */
export function deleteSnapshotObjectContained(input: {
  snapshotObjectsRoot: string;
  objectId: string;
  dryRun: boolean;
}): { deleted: boolean; path: string } {
  const leaf = deriveSnapshotObjectPath(input);
  // Prove every existing ancestor is non-symlink and contained.
  const rootReal = fs.realpathSync(input.snapshotObjectsRoot);
  const segments = ["snapshots", "objects", input.objectId];
  let cur = rootReal;
  assertNotSymlink(cur);
  for (let i = 0; i < segments.length; i++) {
    cur = path.join(cur, segments[i]!);
    if (!fs.existsSync(cur)) {
      return { deleted: false, path: leaf };
    }
    assertNotSymlink(cur);
    if (i < segments.length - 1) {
      const st = fs.lstatSync(cur);
      if (!st.isDirectory()) {
        throw new Error(`expected directory ancestor: ${cur}`);
      }
    }
  }
  const st = fs.lstatSync(leaf);
  if (!st.isFile() || st.isSymbolicLink()) {
    throw new Error(`SnapshotObject leaf must be regular file: ${leaf}`);
  }
  // Containment: resolved realpath must stay under root
  const leafReal = fs.realpathSync(leaf);
  const rootPrefix = rootReal.endsWith(path.sep)
    ? rootReal
    : `${rootReal}${path.sep}`;
  if (leafReal !== rootReal && !leafReal.startsWith(rootPrefix)) {
    throw new Error("SnapshotObject path escapes capability root");
  }
  if (input.dryRun) return { deleted: false, path: leaf };
  fs.unlinkSync(leaf);
  return { deleted: true, path: leaf };
}

export function resolveRunScopeDirName(scopeKey: string): string {
  if (
    scopeKey.includes("/") ||
    scopeKey.includes("\\") ||
    scopeKey.includes("..") ||
    scopeKey.length === 0
  ) {
    throw new Error("invalid scope key for retention");
  }
  assertSafePathSegment(scopeKey, "ExecutionScopeKey");
  return scopeKey;
}

/**
 * Derive run-scope directory under a capability root.
 * Layout: <cap-root>/runs/<scopeKey>/…
 */
export function deriveRunScopePath(input: {
  capabilityRoot: string;
  scopeKey: string;
}): string {
  const scope = resolveRunScopeDirName(input.scopeKey);
  assertNotSymlink(input.capabilityRoot);
  return resolveContainedPath(input.capabilityRoot, ["runs", scope], {
    mustExist: false,
  });
}

/**
 * Bounded deletion of an eligible closed run scope under one capability root.
 * Never uses filename age as authority — caller supplies Temporal decision.
 */
export function deleteRunScopeUnderCapability(input: {
  capabilityRoot: string;
  scopeKey: string;
  dryRun: boolean;
}): { deleted: boolean; path: string } {
  const scopePath = deriveRunScopePath(input);
  if (!fs.existsSync(scopePath)) {
    return { deleted: false, path: scopePath };
  }
  assertNotSymlink(scopePath);
  // Reject if any symlink in tree (shallow check of top + immediate children)
  const walkRejectSymlinks = (dir: string) => {
    assertNotSymlink(dir);
    for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
      const abs = path.join(dir, ent.name);
      if (ent.isSymbolicLink()) {
        throw new Error(`symlink rejected under run scope: ${abs}`);
      }
      if (ent.isDirectory()) walkRejectSymlinks(abs);
    }
  };
  walkRejectSymlinks(scopePath);
  if (input.dryRun) return { deleted: false, path: scopePath };
  fs.rmSync(scopePath, { recursive: true, force: false });
  return { deleted: true, path: scopePath };
}

export interface ReleasePruneChronologyEntry {
  readonly sha: string;
  /** Trusted install / deploy timestamp (ISO). Required for chronology. */
  readonly installedAtUtc: string;
  readonly successfullyDeployedAtUtc?: string;
  readonly operationSequence?: number;
}

/**
 * Release prune planner.
 *
 * `releaseShas` MUST already be ordered newest-first by trusted chronology
 * (installedAt / successfullyDeployedAt / operation sequence) — NEVER by
 * SHA lexical sort. Callers should use orderReleasesByChronology().
 *
 * Always protects: current, previous rollback candidate, in-progress deploy,
 * and the configured minimum number of genuinely newest releases.
 */
export function listReleaseCandidatesForPrune(input: {
  releaseShas: readonly string[];
  currentSha: string;
  previousRollbackSha: string | null;
  inProgressDeploySha: string | null;
  keepMinimum?: number;
  /** Optional chronology entries — when provided, re-order newest-first. */
  chronology?: readonly ReleasePruneChronologyEntry[];
}): { retain: string[]; prune: string[] } {
  const keep = new Set<string>();
  keep.add(input.currentSha);
  if (input.previousRollbackSha) keep.add(input.previousRollbackSha);
  if (input.inProgressDeploySha) keep.add(input.inProgressDeploySha);

  let ordered = [...input.releaseShas];
  if (input.chronology && input.chronology.length > 0) {
    const bySha = new Map(input.chronology.map((c) => [c.sha, c]));
    const scored = ordered.map((sha) => {
      const c = bySha.get(sha);
      const deployed = c?.successfullyDeployedAtUtc
        ? Date.parse(c.successfullyDeployedAtUtc)
        : Number.NaN;
      const installed = c ? Date.parse(c.installedAtUtc) : Number.NaN;
      return {
        sha,
        deployedMs: Number.isFinite(deployed) ? deployed : -1,
        installedMs: Number.isFinite(installed) ? installed : -1,
        seq: c?.operationSequence ?? -1,
      };
    });
    scored.sort((a, b) => {
      if (a.deployedMs !== b.deployedMs) return b.deployedMs - a.deployedMs;
      if (a.seq !== b.seq) return b.seq - a.seq;
      if (a.installedMs !== b.installedMs) return b.installedMs - a.installedMs;
      // Deterministic tie-break only — never primary ordering authority.
      return a.sha < b.sha ? -1 : a.sha > b.sha ? 1 : 0;
    });
    ordered = scored.map((s) => s.sha);
  }

  const min = input.keepMinimum ?? RELEASE_KEEP_MINIMUM;
  for (const sha of ordered.slice(0, min)) {
    keep.add(sha);
  }

  const retain: string[] = [];
  const prune: string[] = [];
  for (const sha of ordered) {
    if (keep.has(sha)) retain.push(sha);
    else prune.push(sha);
  }
  return { retain, prune };
}

export function deriveReleasePath(input: {
  releasesRoot: string;
  releaseSha: string;
}): string {
  if (!/^[0-9a-f]{7,64}$/.test(input.releaseSha)) {
    throw new Error("invalid release sha");
  }
  assertNotSymlink(input.releasesRoot);
  return resolveContainedPath(input.releasesRoot, [input.releaseSha], {
    mustExist: false,
  });
}

export function resticForgetArgs(input?: {
  keepDaily?: number;
  keepWeekly?: number;
  keepMonthly?: number;
}): string[] {
  return [
    "forget",
    "--keep-daily",
    String(input?.keepDaily ?? RESTIC_KEEP_DAILY),
    "--keep-weekly",
    String(input?.keepWeekly ?? RESTIC_KEEP_WEEKLY),
    "--keep-monthly",
    String(input?.keepMonthly ?? RESTIC_KEEP_MONTHLY),
    "--prune",
  ];
}

export type ResticPruneGate =
  | { allowed: true }
  | { allowed: false; reason: string };

/**
 * Prerequisites before destructive restic forget --prune.
 */
export function mayResticForgetPrune(input: {
  repositoryConfigured: boolean;
  passwordConfigured: boolean;
  maintenanceLockHeld: boolean;
  repositoryIntegrityOk: boolean;
  successfulBackupExists: boolean;
}): ResticPruneGate {
  if (!input.repositoryConfigured) {
    return { allowed: false, reason: "restic repository not configured" };
  }
  if (!input.passwordConfigured) {
    return { allowed: false, reason: "restic password not configured" };
  }
  if (!input.maintenanceLockHeld) {
    return { allowed: false, reason: "maintenance lock not held" };
  }
  if (!input.repositoryIntegrityOk) {
    return {
      allowed: false,
      reason: "repository integrity check failed; no forget/prune",
    };
  }
  if (!input.successfulBackupExists) {
    return {
      allowed: false,
      reason: "no successful backup exists; no forget/prune",
    };
  }
  return { allowed: true };
}

/** Dry-run report: never mutates; returns deterministic JSON lines. */
export function formatDeletionReport(
  deletions: readonly { path: string; reason: string }[],
  dryRun: boolean,
  extra?: Record<string, unknown>,
): string {
  const lines = deletions
    .map((d) => ({ path: d.path, reason: d.reason }))
    .sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
  return `${JSON.stringify({ dryRun, deletions: lines, ...extra }, null, 2)}\n`;
}

/**
 * @deprecated Prefer deleteSnapshotObjectContained / deleteRunScopeUnderCapability.
 * Kept for callers that already hold a derived contained absolute path.
 */
export function safeUnlinkFile(
  absPath: string,
  dryRun: boolean,
  options?: { mustBeUnderRoot?: string },
): boolean {
  if (options?.mustBeUnderRoot) {
    const rootReal = fs.realpathSync(options.mustBeUnderRoot);
    assertNotSymlink(absPath);
    const parent = path.dirname(absPath);
    assertNotSymlink(parent);
    const leafReal = fs.existsSync(absPath)
      ? fs.realpathSync(absPath)
      : absPath;
    const rootPrefix = rootReal.endsWith(path.sep)
      ? rootReal
      : `${rootReal}${path.sep}`;
    if (leafReal !== rootReal && !leafReal.startsWith(rootPrefix)) {
      throw new Error("unlink path escapes capability root");
    }
  } else {
    assertNotSymlink(absPath);
    const parent = path.dirname(absPath);
    assertNotSymlink(parent);
  }
  if (dryRun) return false;
  fs.unlinkSync(absPath);
  return true;
}

export function scopeStem(scopeKey: string): string {
  return hashToSafeFileStem(scopeKey);
}

export function documentedRetentionCapabilityClasses(): readonly string[] {
  return [
    ...RUN_SCOPE_RETENTION_CAPABILITIES,
    SNAPSHOT_OBJECTS_CAPABILITY,
    IMMUTABLE_RELEASES_CLASS,
  ];
}

export function allStorageCapabilityIds(): readonly string[] {
  return STORAGE_CAPABILITY_IDS;
}

/** Protected-scopes intermediate file schema. */
export const PROTECTED_SCOPES_SCHEMA_VERSION = "lewo-protected-scopes/v1";

export interface ProtectedScopesDocumentV1 {
  readonly schemaVersion: typeof PROTECTED_SCOPES_SCHEMA_VERSION;
  readonly generatedAtUtc: string;
  readonly namespace: string;
  readonly authority: "temporal-enumeration";
  readonly openScopes: readonly string[];
  readonly closedScopes: readonly {
    scopeKey: string;
    closedAtUtc: string;
    commitAuthorityRequired?: boolean;
  }[];
  readonly temporalLookupAmbiguous: boolean;
  readonly nowUtc: string;
  /**
   * Optional retained-scope filter for SnapshotObject GC. When present, only
   * authorizations under these scopes are treated as retained references.
   * MUST NOT carry structurallyValid / snapshotObjectIds as GC authority.
   */
  readonly retainedScopeKeysForGc?: readonly string[];
}

/**
 * Enumerate canonical snapshot-objects leaf ids under capability storage.
 * Derives SnapshotObjectId from leaf names; rejects symlinks / malformed ids.
 */
export function enumerateCanonicalSnapshotObjects(input: {
  snapshotObjectsRoot: string;
}): SnapshotGcObject[] {
  assertNotSymlink(input.snapshotObjectsRoot);
  const objectsDir = path.join(
    input.snapshotObjectsRoot,
    "snapshots",
    "objects",
  );
  if (!fs.existsSync(objectsDir)) return [];
  assertNotSymlink(objectsDir);
  const out: SnapshotGcObject[] = [];
  for (const name of fs.readdirSync(objectsDir).sort()) {
    const abs = path.join(objectsDir, name);
    const st = fs.lstatSync(abs);
    if (st.isSymbolicLink()) {
      throw new Error(`symlink rejected in snapshot-objects: ${name}`);
    }
    if (!st.isFile()) continue;
    assertValidSnapshotObjectId(name);
    out.push({
      objectId: name,
      mtimeUtc: new Date(st.mtimeMs).toISOString(),
    });
  }
  return out;
}

export type CanonicalAuthEnumeration =
  | {
      ok: true;
      authorizations: SnapshotGcAuthRecord[];
    }
  | { ok: false; reason: string };

/**
 * Enumerate canonical snapshot-authorizations storage, decode with the
 * provided decoder, verify integrity, and derive referenced SnapshotObjectIds.
 * Any corrupt/ambiguous authorization aborts the entire sweep.
 */
export function enumerateCanonicalSnapshotAuthorizations(input: {
  snapshotAuthorizationsRoot: string;
  /**
   * When set, only authorizations under these ExecutionScopeKey run dirs are
   * treated as retained references. Other auth files are ignored for marking
   * but still validated if under retained scopes.
   */
  retainedScopeKeys: ReadonlySet<string> | null;
  decodeAndVerify: (raw: unknown, scopeKey: string) =>
    | { ok: true; referencedObjectIds: readonly string[] }
    | { ok: false; reason: string };
}): CanonicalAuthEnumeration {
  assertNotSymlink(input.snapshotAuthorizationsRoot);
  const runsDir = path.join(input.snapshotAuthorizationsRoot, "runs");
  if (!fs.existsSync(runsDir)) {
    return { ok: true, authorizations: [] };
  }
  assertNotSymlink(runsDir);

  const authorizations: SnapshotGcAuthRecord[] = [];
  for (const scopeKey of fs.readdirSync(runsDir).sort()) {
    const scopeDir = path.join(runsDir, scopeKey);
    const st = fs.lstatSync(scopeDir);
    if (st.isSymbolicLink()) {
      return { ok: false, reason: `symlink rejected under auth runs: ${scopeKey}` };
    }
    if (!st.isDirectory()) continue;
    if (input.retainedScopeKeys && !input.retainedScopeKeys.has(scopeKey)) {
      continue;
    }
    const authDir = path.join(scopeDir, "snapshot-authorizations");
    if (!fs.existsSync(authDir)) continue;
    assertNotSymlink(authDir);
    for (const name of fs.readdirSync(authDir).sort()) {
      if (!name.endsWith(".json")) continue;
      const abs = path.join(authDir, name);
      const lst = fs.lstatSync(abs);
      if (lst.isSymbolicLink()) {
        return {
          ok: false,
          reason: `symlink rejected in authorization leaf: ${scopeKey}/${name}`,
        };
      }
      if (!lst.isFile()) continue;
      let raw: unknown;
      try {
        raw = JSON.parse(fs.readFileSync(abs, "utf8"));
      } catch {
        return {
          ok: false,
          reason: `corrupt authorization JSON at ${scopeKey}/${name}`,
        };
      }
      const decoded = input.decodeAndVerify(raw, scopeKey);
      if (!decoded.ok) {
        return {
          ok: false,
          reason: `authorization decode/verify failed at ${scopeKey}/${name}: ${decoded.reason}`,
        };
      }
      authorizations.push({
        path: `${scopeKey}/${name}`,
        referencedObjectIds: decoded.referencedObjectIds,
        structurallyValid: true,
      });
    }
  }
  return { ok: true, authorizations };
}
