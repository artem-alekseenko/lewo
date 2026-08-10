/**
 * Host-local maintenance ownership (TA013.3).
 *
 * ONE atomic O_EXCL ownership point: maintenance.lock
 * Discriminated holderKind:
 *   - process            (bootId + pid + operation)
 *   - operator_transaction (restore lease spanning process exits)
 *
 * There is no separate .transaction file — process and transaction cannot
 * both succeed. Stale clear uses inode/dev + record identity (TOCTOU-safe)
 * for BOTH holder kinds.
 */

import { createHash, randomBytes } from "node:crypto";
import fs from "node:fs";
import path from "node:path";

export const MAINTENANCE_LOCK_SCHEMA_VERSION = "lewo-maintenance-lock/v2";

export type MaintenanceOperation =
  | "backup"
  | "restore"
  | "retention"
  | "deploy-switch"
  | "rollback"
  | "temporal-upgrade";

export interface ProcessMaintenanceLockRecord {
  readonly schemaVersion: typeof MAINTENANCE_LOCK_SCHEMA_VERSION;
  readonly holderKind: "process";
  readonly bootId: string;
  readonly pid: number;
  readonly startedAtUtc: string;
  readonly operation: MaintenanceOperation;
  readonly holder: string;
}

export interface OperatorTransactionLockRecord {
  readonly schemaVersion: typeof MAINTENANCE_LOCK_SCHEMA_VERSION;
  readonly holderKind: "operator_transaction";
  readonly bootId: string;
  readonly operation: "restore";
  readonly operationId: string;
  /** sha256 hex of the secret token — never store the raw token. */
  readonly tokenFingerprint: string;
  readonly createdAtUtc: string;
  readonly renewedAtUtc: string;
  readonly expiresAtUtc: string;
}

export type MaintenanceOwnershipRecord =
  | ProcessMaintenanceLockRecord
  | OperatorTransactionLockRecord;

/** @deprecated Use ProcessMaintenanceLockRecord (holderKind=process). */
export type MaintenanceLockRecord = ProcessMaintenanceLockRecord;

/** @deprecated Use OperatorTransactionLockRecord (same path as process lock). */
export type MaintenanceTransactionLease = OperatorTransactionLockRecord;

export type LockAcquireResult =
  | { ok: true; record: ProcessMaintenanceLockRecord }
  | { ok: false; reason: string; existing?: MaintenanceOwnershipRecord };

export type TransactionAcquireResult =
  | { ok: true; lease: OperatorTransactionLockRecord }
  | { ok: false; reason: string };

export type LockStatus =
  | { state: "unlocked" }
  | {
      state: "held";
      record: ProcessMaintenanceLockRecord;
      holderAlive: boolean;
    }
  | {
      state: "stale";
      record: ProcessMaintenanceLockRecord;
      reason: string;
    }
  | {
      state: "held_transaction";
      lease: OperatorTransactionLockRecord;
      reason: string;
    }
  | {
      state: "stale_transaction";
      lease: OperatorTransactionLockRecord;
      reason: string;
    };

/** Bounded lease covering explicit restore (RTO window) with checkpoint renewals. */
export const DEFAULT_TRANSACTION_LEASE_TTL_SECONDS = 4 * 60 * 60;

/** @deprecated Legacy schema — rejected on read (force re-acquire). */
export const MAINTENANCE_TRANSACTION_SCHEMA_VERSION =
  "lewo-maintenance-transaction/v1";

function readBootId(bootIdPath = "/proc/sys/kernel/random/boot_id"): string {
  return fs.readFileSync(bootIdPath, "utf8").trim();
}

function pidAlive(pid: number): boolean {
  if (!Number.isInteger(pid) || pid <= 0) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

export function fingerprintTransactionToken(token: string): string {
  return createHash("sha256").update(token, "utf8").digest("hex");
}

export function generateTransactionToken(): string {
  return randomBytes(32).toString("hex");
}

export function parseOwnershipRecord(raw: string): MaintenanceOwnershipRecord {
  const parsed = JSON.parse(raw) as Partial<MaintenanceOwnershipRecord> & {
    schemaVersion?: string;
    holderKind?: string;
  };
  if (parsed.schemaVersion !== MAINTENANCE_LOCK_SCHEMA_VERSION) {
    // Migrate readable v1 process locks lacking holderKind.
    if (
      parsed.schemaVersion === "lewo-maintenance-lock/v1" &&
      typeof (parsed as { bootId?: string }).bootId === "string" &&
      Number.isInteger((parsed as { pid?: number }).pid)
    ) {
      const v1 = parsed as {
        bootId: string;
        pid: number;
        startedAtUtc: string;
        operation: MaintenanceOperation;
        holder: string;
      };
      return {
        schemaVersion: MAINTENANCE_LOCK_SCHEMA_VERSION,
        holderKind: "process",
        bootId: v1.bootId,
        pid: v1.pid,
        startedAtUtc: v1.startedAtUtc,
        operation: v1.operation,
        holder: v1.holder,
      };
    }
    throw new Error("unsupported lock schema");
  }
  if (parsed.holderKind === "process") {
    const p = parsed as ProcessMaintenanceLockRecord;
    if (
      typeof p.bootId !== "string" ||
      !Number.isInteger(p.pid) ||
      typeof p.operation !== "string"
    ) {
      throw new Error("invalid process lock record");
    }
    return p;
  }
  if (parsed.holderKind === "operator_transaction") {
    const t = parsed as OperatorTransactionLockRecord;
    if (
      t.operation !== "restore" ||
      typeof t.operationId !== "string" ||
      typeof t.bootId !== "string" ||
      typeof t.tokenFingerprint !== "string" ||
      typeof t.expiresAtUtc !== "string"
    ) {
      throw new Error("invalid transaction lock record");
    }
    return t;
  }
  throw new Error("invalid lock holderKind");
}

/** @deprecated Prefer parseOwnershipRecord. */
export function parseLockRecord(raw: string): ProcessMaintenanceLockRecord {
  const rec = parseOwnershipRecord(raw);
  if (rec.holderKind !== "process") {
    throw new Error("expected process lock record");
  }
  return rec;
}

/** @deprecated Prefer parseOwnershipRecord. */
export function parseTransactionLease(
  raw: string,
): OperatorTransactionLockRecord {
  const rec = parseOwnershipRecord(raw);
  if (rec.holderKind !== "operator_transaction") {
    throw new Error("expected operator_transaction lock record");
  }
  return rec;
}

export function classifyProcessLock(input: {
  record: ProcessMaintenanceLockRecord;
  currentBootId: string;
  isAlive?: (pid: number) => boolean;
}): LockStatus {
  const alive = (input.isAlive ?? pidAlive)(input.record.pid);
  if (input.record.bootId !== input.currentBootId) {
    return {
      state: "stale",
      record: input.record,
      reason: "boot_id mismatch (reboot invalidated lock)",
    };
  }
  if (!alive) {
    return {
      state: "stale",
      record: input.record,
      reason: "holder pid not alive on current boot",
    };
  }
  return { state: "held", record: input.record, holderAlive: true };
}

/** @deprecated Prefer classifyProcessLock. */
export function classifyLock(input: {
  record: ProcessMaintenanceLockRecord;
  currentBootId: string;
  isAlive?: (pid: number) => boolean;
}): LockStatus {
  return classifyProcessLock(input);
}

export function classifyTransactionLease(input: {
  lease: OperatorTransactionLockRecord;
  currentBootId: string;
  nowUtc?: string;
}):
  | {
      state: "held_transaction";
      lease: OperatorTransactionLockRecord;
      reason: string;
    }
  | {
      state: "stale_transaction";
      lease: OperatorTransactionLockRecord;
      reason: string;
    } {
  if (input.lease.bootId !== input.currentBootId) {
    return {
      state: "stale_transaction",
      lease: input.lease,
      reason: "boot_id mismatch (reboot invalidated transaction lease)",
    };
  }
  const now = Date.parse(input.nowUtc ?? new Date().toISOString());
  const exp = Date.parse(input.lease.expiresAtUtc);
  if (!Number.isFinite(now) || !Number.isFinite(exp) || now > exp) {
    return {
      state: "stale_transaction",
      lease: input.lease,
      reason: "transaction lease expired",
    };
  }
  return {
    state: "held_transaction",
    lease: input.lease,
    reason: `operator transaction ${input.lease.operation} op=${input.lease.operationId}`,
  };
}

function lockIdentity(lockPath: string): {
  dev: number;
  ino: number;
  raw: string;
} {
  const st = fs.lstatSync(lockPath);
  if (st.isSymbolicLink()) {
    throw new Error("maintenance lock path must not be a symlink");
  }
  const raw = fs.readFileSync(lockPath, "utf8");
  return { dev: st.dev, ino: st.ino, raw };
}

function recordsEqualForStaleClear(
  a: MaintenanceOwnershipRecord,
  b: MaintenanceOwnershipRecord,
): boolean {
  if (a.holderKind !== b.holderKind) return false;
  if (a.holderKind === "process" && b.holderKind === "process") {
    return (
      a.bootId === b.bootId &&
      a.pid === b.pid &&
      a.startedAtUtc === b.startedAtUtc &&
      a.operation === b.operation
    );
  }
  if (
    a.holderKind === "operator_transaction" &&
    b.holderKind === "operator_transaction"
  ) {
    return (
      a.bootId === b.bootId &&
      a.operationId === b.operationId &&
      a.tokenFingerprint === b.tokenFingerprint &&
      a.createdAtUtc === b.createdAtUtc &&
      a.renewedAtUtc === b.renewedAtUtc &&
      a.expiresAtUtc === b.expiresAtUtc
    );
  }
  return false;
}

function classifyOwnership(input: {
  record: MaintenanceOwnershipRecord;
  currentBootId: string;
  nowUtc?: string;
  isAlive?: (pid: number) => boolean;
}): LockStatus {
  if (input.record.holderKind === "process") {
    return classifyProcessLock({
      record: input.record,
      currentBootId: input.currentBootId,
      ...(input.isAlive ? { isAlive: input.isAlive } : {}),
    });
  }
  return classifyTransactionLease({
    lease: input.record,
    currentBootId: input.currentBootId,
    ...(input.nowUtc ? { nowUtc: input.nowUtc } : {}),
  });
}

/**
 * TOCTOU-safe stale clear for either holder kind.
 * Optional beforeStaleUnlink is a test seam for renew/replace races.
 */
export function clearStaleOwnershipIfProven(input: {
  lockPath: string;
  identity: { dev: number; ino: number; raw: string };
  existing: MaintenanceOwnershipRecord;
  beforeStaleUnlink?: () => void;
}): { ok: true } | { ok: false; reason: string } {
  try {
    if (input.beforeStaleUnlink) {
      input.beforeStaleUnlink();
    }
    const again = lockIdentity(input.lockPath);
    if (again.dev !== input.identity.dev || again.ino !== input.identity.ino) {
      return {
        ok: false,
        reason: "stale lock identity changed before unlink (TOCTOU)",
      };
    }
    const againRecord = parseOwnershipRecord(again.raw);
    if (!recordsEqualForStaleClear(againRecord, input.existing)) {
      return {
        ok: false,
        reason: "stale lock record changed before unlink (TOCTOU)",
      };
    }
    fs.unlinkSync(input.lockPath);
    return { ok: true };
  } catch (e) {
    return {
      ok: false,
      reason: `failed to clear stale lock safely: ${
        e instanceof Error ? e.message : String(e)
      }`,
    };
  }
}

function tryCreateExclusive(
  lockPath: string,
  payload: string,
  mode = 0o644,
): { ok: true } | { ok: false; code?: string; message: string } {
  try {
    const fd = fs.openSync(
      lockPath,
      fs.constants.O_WRONLY | fs.constants.O_CREAT | fs.constants.O_EXCL,
      mode,
    );
    try {
      fs.writeFileSync(fd, payload);
    } finally {
      fs.closeSync(fd);
    }
    return { ok: true };
  } catch (e) {
    const err = e as NodeJS.ErrnoException;
    return {
      ok: false,
      ...(err.code ? { code: err.code } : {}),
      message: err.message,
    };
  }
}

function acquireOwnershipExclusive(input: {
  lockPath: string;
  payload: string;
  mode?: number;
  bootId: string;
  nowUtc?: string;
  isAlive?: (pid: number) => boolean;
  beforeStaleUnlink?: () => void;
}):
  | { ok: true }
  | { ok: false; reason: string; existing?: MaintenanceOwnershipRecord } {
  fs.mkdirSync(path.dirname(input.lockPath), { recursive: true, mode: 0o755 });

  const created = tryCreateExclusive(
    input.lockPath,
    input.payload,
    input.mode ?? 0o644,
  );
  if (created.ok) return { ok: true };
  if (created.code !== "EEXIST") {
    return { ok: false, reason: created.message };
  }

  let identity: { dev: number; ino: number; raw: string };
  let existing: MaintenanceOwnershipRecord;
  try {
    identity = lockIdentity(input.lockPath);
    existing = parseOwnershipRecord(identity.raw);
  } catch (e) {
    return {
      ok: false,
      reason: `existing lock unreadable: ${
        e instanceof Error ? e.message : String(e)
      }`,
    };
  }

  const status = classifyOwnership({
    record: existing,
    currentBootId: input.bootId,
    ...(input.nowUtc ? { nowUtc: input.nowUtc } : {}),
    ...(input.isAlive ? { isAlive: input.isAlive } : {}),
  });
  if (status.state === "held" || status.state === "held_transaction") {
    return {
      ok: false,
      reason:
        status.state === "held"
          ? `maintenance lock held by ${status.record.operation} pid=${status.record.pid}`
          : status.reason,
      existing,
    };
  }

  const cleared = clearStaleOwnershipIfProven({
    lockPath: input.lockPath,
    identity,
    existing,
    ...(input.beforeStaleUnlink
      ? { beforeStaleUnlink: input.beforeStaleUnlink }
      : {}),
  });
  if (!cleared.ok) {
    return { ok: false, reason: cleared.reason, existing };
  }

  const retry = tryCreateExclusive(
    input.lockPath,
    input.payload,
    input.mode ?? 0o644,
  );
  if (retry.ok) return { ok: true };
  return {
    ok: false,
    reason: `failed to re-acquire after stale clear: ${retry.message}`,
    existing,
  };
}

/**
 * Atomic process-holder acquire via O_EXCL on maintenance.lock.
 */
export function acquireMaintenanceLock(input: {
  lockPath: string;
  operation: MaintenanceOperation;
  holder: string;
  bootIdPath?: string;
  nowUtc?: string;
  pid?: number;
  isAlive?: (pid: number) => boolean;
  /** Test seam: run between stale classification and unlink. */
  beforeStaleUnlink?: () => void;
}): LockAcquireResult {
  const bootId = readBootId(input.bootIdPath);
  const record: ProcessMaintenanceLockRecord = {
    schemaVersion: MAINTENANCE_LOCK_SCHEMA_VERSION,
    holderKind: "process",
    bootId,
    pid: input.pid ?? process.pid,
    startedAtUtc: input.nowUtc ?? new Date().toISOString(),
    operation: input.operation,
    holder: input.holder,
  };
  const payload = `${JSON.stringify(record)}\n`;
  const result = acquireOwnershipExclusive({
    lockPath: input.lockPath,
    payload,
    mode: 0o644,
    bootId,
    ...(input.nowUtc ? { nowUtc: input.nowUtc } : {}),
    ...(input.isAlive ? { isAlive: input.isAlive } : {}),
    ...(input.beforeStaleUnlink
      ? { beforeStaleUnlink: input.beforeStaleUnlink }
      : {}),
  });
  if (!result.ok) {
    return {
      ok: false,
      reason: result.reason,
      ...(result.existing ? { existing: result.existing } : {}),
    };
  }
  return { ok: true, record };
}

export function releaseMaintenanceLock(input: {
  lockPath: string;
  expectedPid?: number;
  bootIdPath?: string;
}): void {
  if (!fs.existsSync(input.lockPath)) return;
  const record = parseOwnershipRecord(fs.readFileSync(input.lockPath, "utf8"));
  if (record.holderKind !== "process") {
    throw new Error("refusing to release non-process maintenance ownership");
  }
  const bootId = readBootId(input.bootIdPath);
  if (record.bootId !== bootId) {
    fs.unlinkSync(input.lockPath);
    return;
  }
  const expected = input.expectedPid ?? process.pid;
  if (record.pid !== expected) {
    throw new Error(
      `refusing to release lock owned by pid=${record.pid} (expected ${expected})`,
    );
  }
  fs.unlinkSync(input.lockPath);
}

export function mayUseLockFallback(input: {
  runtimeMode: string | undefined;
  allowFallbackEnv: string | undefined;
}): { ok: true } | { ok: false; reason: string } {
  if (input.runtimeMode === "production") {
    return {
      ok: false,
      reason: "production forbids maintenance-lock fallback",
    };
  }
  if (input.allowFallbackEnv !== "true") {
    return {
      ok: false,
      reason: "lock CLI unavailable and fallback not explicitly enabled",
    };
  }
  return { ok: true };
}

/**
 * Acquire operator transaction on the SAME O_EXCL path as process locks.
 */
export function acquireMaintenanceTransaction(input: {
  lockPath: string;
  operationId: string;
  token: string;
  bootIdPath?: string;
  nowUtc?: string;
  ttlSeconds?: number;
  beforeStaleUnlink?: () => void;
}): TransactionAcquireResult {
  const bootId = readBootId(input.bootIdPath);
  const nowIso = input.nowUtc ?? new Date().toISOString();
  const ttl = input.ttlSeconds ?? DEFAULT_TRANSACTION_LEASE_TTL_SECONDS;
  const expires = new Date(Date.parse(nowIso) + ttl * 1000).toISOString();
  const lease: OperatorTransactionLockRecord = {
    schemaVersion: MAINTENANCE_LOCK_SCHEMA_VERSION,
    holderKind: "operator_transaction",
    operation: "restore",
    operationId: input.operationId,
    bootId,
    tokenFingerprint: fingerprintTransactionToken(input.token),
    createdAtUtc: nowIso,
    renewedAtUtc: nowIso,
    expiresAtUtc: expires,
  };
  const payload = `${JSON.stringify(lease)}\n`;
  const result = acquireOwnershipExclusive({
    lockPath: input.lockPath,
    payload,
    mode: 0o600,
    bootId,
    nowUtc: nowIso,
    ...(input.beforeStaleUnlink
      ? { beforeStaleUnlink: input.beforeStaleUnlink }
      : {}),
  });
  if (!result.ok) {
    return { ok: false, reason: result.reason };
  }
  return { ok: true, lease };
}

/**
 * Renew an existing transaction lease in place (tmp+rename).
 * Rejects expired leases — Phase 2 must not silently reacquire.
 */
export function renewMaintenanceTransaction(input: {
  lockPath: string;
  operationId: string;
  token: string;
  bootIdPath?: string;
  nowUtc?: string;
  ttlSeconds?: number;
}): TransactionAcquireResult {
  if (!fs.existsSync(input.lockPath)) {
    return { ok: false, reason: "transaction lease missing" };
  }
  let existing: MaintenanceOwnershipRecord;
  try {
    existing = parseOwnershipRecord(fs.readFileSync(input.lockPath, "utf8"));
  } catch (e) {
    return {
      ok: false,
      reason: `transaction lease unreadable: ${
        e instanceof Error ? e.message : String(e)
      }`,
    };
  }
  if (existing.holderKind !== "operator_transaction") {
    return { ok: false, reason: "lock is not an operator transaction" };
  }
  const bootId = readBootId(input.bootIdPath);
  if (existing.bootId !== bootId) {
    return { ok: false, reason: "boot_id mismatch; cannot renew" };
  }
  if (existing.operationId !== input.operationId) {
    return { ok: false, reason: "wrong operationId; cannot renew" };
  }
  if (
    existing.tokenFingerprint !== fingerprintTransactionToken(input.token)
  ) {
    return { ok: false, reason: "wrong token; cannot renew" };
  }
  const nowIso = input.nowUtc ?? new Date().toISOString();
  const nowMs = Date.parse(nowIso);
  const expMs = Date.parse(existing.expiresAtUtc);
  if (!Number.isFinite(nowMs) || !Number.isFinite(expMs) || nowMs > expMs) {
    return {
      ok: false,
      reason: "transaction lease expired; refusing renew (no silent reacquire)",
    };
  }
  const ttl = input.ttlSeconds ?? DEFAULT_TRANSACTION_LEASE_TTL_SECONDS;
  const renewed: OperatorTransactionLockRecord = {
    ...existing,
    renewedAtUtc: nowIso,
    expiresAtUtc: new Date(nowMs + ttl * 1000).toISOString(),
  };
  const tmp = `${input.lockPath}.tmp`;
  fs.writeFileSync(tmp, `${JSON.stringify(renewed)}\n`, { mode: 0o600 });
  fs.renameSync(tmp, input.lockPath);
  return { ok: true, lease: renewed };
}

export function releaseMaintenanceTransaction(input: {
  lockPath: string;
  operationId: string;
  token: string;
  bootIdPath?: string;
}): { ok: true } | { ok: false; reason: string } {
  if (!fs.existsSync(input.lockPath)) {
    return { ok: true };
  }
  let existing: MaintenanceOwnershipRecord;
  try {
    existing = parseOwnershipRecord(fs.readFileSync(input.lockPath, "utf8"));
  } catch (e) {
    return {
      ok: false,
      reason: `transaction lease unreadable: ${
        e instanceof Error ? e.message : String(e)
      }`,
    };
  }
  if (existing.holderKind !== "operator_transaction") {
    return { ok: false, reason: "lock is not an operator transaction" };
  }
  if (existing.operationId !== input.operationId) {
    return { ok: false, reason: "wrong operationId; cannot release" };
  }
  if (
    existing.tokenFingerprint !== fingerprintTransactionToken(input.token)
  ) {
    return { ok: false, reason: "wrong token; cannot release" };
  }
  fs.unlinkSync(input.lockPath);
  return { ok: true };
}

export function readMaintenanceLockStatus(input: {
  lockPath: string;
  bootIdPath?: string;
  isAlive?: (pid: number) => boolean;
  nowUtc?: string;
}): LockStatus {
  if (!fs.existsSync(input.lockPath)) {
    return { state: "unlocked" };
  }
  const bootId = readBootId(input.bootIdPath);
  try {
    const record = parseOwnershipRecord(fs.readFileSync(input.lockPath, "utf8"));
    return classifyOwnership({
      record,
      currentBootId: bootId,
      ...(input.nowUtc ? { nowUtc: input.nowUtc } : {}),
      ...(input.isAlive ? { isAlive: input.isAlive } : {}),
    });
  } catch (e) {
    return {
      state: "stale_transaction",
      lease: {
        schemaVersion: MAINTENANCE_LOCK_SCHEMA_VERSION,
        holderKind: "operator_transaction",
        operation: "restore",
        operationId: "unreadable",
        bootId: "",
        tokenFingerprint: "",
        createdAtUtc: "",
        renewedAtUtc: "",
        expiresAtUtc: "",
      },
      reason: `ownership record unreadable: ${
        e instanceof Error ? e.message : String(e)
      }`,
    };
  }
}
