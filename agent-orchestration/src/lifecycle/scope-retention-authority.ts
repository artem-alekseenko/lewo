/**
 * Durable ScopeRetentionAuthorityLedger (TA013.3).
 *
 * Bridges Temporal namespace retention (30d) to local closed-scope retention
 * (37d). After Event History disappears from Temporal, this ledger remains the
 * sole authority for close time, commit-hold, and SnapshotObject GC marking.
 *
 * Updates are permitted ONLY from a successfully complete, authenticated
 * Temporal enumeration + successfully decoded canonical histories.
 * Disappearance from Temporal must never delete or weaken ledger authority.
 */

import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import {
  applyCommitAuthorityEvidence,
  type CommitAuthorityEvidence,
} from "./commit-authority.js";
import { LOCAL_CLOSED_SCOPE_RETENTION_DAYS } from "./recovery-model.js";
import { assertNotSymlink } from "./retention.js";

export const SCOPE_RETENTION_LEDGER_SCHEMA_VERSION =
  "lewo-scope-retention-authority-ledger/v1" as const;
export const SCOPE_RETENTION_RECORD_SCHEMA_VERSION =
  "lewo-scope-retention-authority/v1" as const;

/** Relative path under the backup stage root (durable backup capability set). */
export const SCOPE_RETENTION_LEDGER_BACKUP_MEMBER =
  "deployment/scope-retention-authority-ledger.json";

export interface ScopeRetentionAuthorityRecord {
  readonly schemaVersion: typeof SCOPE_RETENTION_RECORD_SCHEMA_VERSION;
  readonly namespace: string;
  readonly scopeKey: string;
  readonly sourceWorkflowId: string;
  /** Canonical source identity (RunTask first-execution run id or equivalent). */
  readonly sourceFirstExecutionRunId: string;
  readonly latestClosedAtUtc: string | null;
  readonly isOpen: boolean;
  readonly commitHoldRequired: boolean;
  /** Temporal workflowId/runId identities last observed for this scope. */
  readonly observedExecutionIdentities: readonly string[];
  readonly lastAuthoritativelyObservedAtUtc: string;
  readonly authorityDigest: string;
}

export interface ScopeRetentionAuthorityLedger {
  readonly schemaVersion: typeof SCOPE_RETENTION_LEDGER_SCHEMA_VERSION;
  readonly namespace: string;
  readonly updatedAtUtc: string;
  readonly ledgerDigest: string;
  readonly scopes: Readonly<Record<string, ScopeRetentionAuthorityRecord>>;
}

export interface AuthoritativeScopeObservation {
  readonly namespace: string;
  readonly scopeKey: string;
  readonly sourceWorkflowId: string;
  readonly sourceFirstExecutionRunId: string;
  readonly isOpen: boolean;
  readonly closedAtUtc: string | null;
  /**
   * Discriminated commit-authority evidence for this observation.
   * `none` preserves prior durable hold; never treat absence as clearance.
   */
  readonly commitAuthorityEvidence: CommitAuthorityEvidence;
  readonly observedExecutionIdentities: readonly string[];
}

export type LedgerIntegrityResult =
  | { ok: true; ledger: ScopeRetentionAuthorityLedger }
  | { ok: false; reason: string };

export type LedgerUpdateResult =
  | { ok: true; ledger: ScopeRetentionAuthorityLedger; mutated: boolean }
  | { ok: false; reason: string };

function stableStringify(value: unknown): string {
  return `${JSON.stringify(value)}\n`;
}

function digestHex(payload: string): string {
  return createHash("sha256").update(payload, "utf8").digest("hex");
}

/** Canonical digest of a record excluding authorityDigest itself. */
export function computeRecordAuthorityDigest(
  record: Omit<ScopeRetentionAuthorityRecord, "authorityDigest">,
): string {
  const body = {
    schemaVersion: record.schemaVersion,
    namespace: record.namespace,
    scopeKey: record.scopeKey,
    sourceWorkflowId: record.sourceWorkflowId,
    sourceFirstExecutionRunId: record.sourceFirstExecutionRunId,
    latestClosedAtUtc: record.latestClosedAtUtc,
    isOpen: record.isOpen,
    commitHoldRequired: record.commitHoldRequired,
    observedExecutionIdentities: [...record.observedExecutionIdentities].sort(),
    lastAuthoritativelyObservedAtUtc: record.lastAuthoritativelyObservedAtUtc,
  };
  return digestHex(stableStringify(body));
}

export function computeLedgerDigest(
  ledger: Omit<ScopeRetentionAuthorityLedger, "ledgerDigest">,
): string {
  const scopeKeys = Object.keys(ledger.scopes).sort();
  const body = {
    schemaVersion: ledger.schemaVersion,
    namespace: ledger.namespace,
    updatedAtUtc: ledger.updatedAtUtc,
    scopes: scopeKeys.map((k) => ledger.scopes[k]),
  };
  return digestHex(stableStringify(body));
}

function buildRecord(
  observation: AuthoritativeScopeObservation,
  observedAtUtc: string,
  previous: ScopeRetentionAuthorityRecord | undefined,
): ScopeRetentionAuthorityRecord | { ok: false; reason: string } {
  if (!observation.scopeKey || !observation.namespace) {
    return { ok: false, reason: "scope observation missing namespace/scopeKey" };
  }
  if (!observation.sourceWorkflowId || !observation.sourceFirstExecutionRunId) {
    return {
      ok: false,
      reason: `scope ${observation.scopeKey} missing source identity`,
    };
  }
  if (previous && previous.sourceWorkflowId !== observation.sourceWorkflowId) {
    return {
      ok: false,
      reason: `contradictory sourceWorkflowId for scope ${observation.scopeKey}`,
    };
  }
  if (
    previous &&
    previous.sourceFirstExecutionRunId !== observation.sourceFirstExecutionRunId
  ) {
    return {
      ok: false,
      reason: `contradictory sourceFirstExecutionRunId for scope ${observation.scopeKey}`,
    };
  }

  let latestClosedAtUtc: string | null = previous?.latestClosedAtUtc ?? null;
  if (observation.isOpen) {
    // Open remains protected; preserve prior close fence if any.
  } else {
    if (
      !observation.closedAtUtc ||
      !Number.isFinite(Date.parse(observation.closedAtUtc))
    ) {
      return {
        ok: false,
        reason: `closed observation for ${observation.scopeKey} missing closedAtUtc`,
      };
    }
    if (!latestClosedAtUtc) {
      latestClosedAtUtc = observation.closedAtUtc;
    } else {
      const prevMs = Date.parse(latestClosedAtUtc);
      const nextMs = Date.parse(observation.closedAtUtc);
      if (!Number.isFinite(prevMs) || !Number.isFinite(nextMs)) {
        return {
          ok: false,
          reason: `unparseable close times for ${observation.scopeKey}`,
        };
      }
      latestClosedAtUtc =
        nextMs > prevMs ? observation.closedAtUtc : latestClosedAtUtc;
    }
  }

  // Commit hold: apply discriminated evidence. `none` preserves prior durable
  // hold — absence from Temporal must never clear or invent clearance.
  const commitHoldRequired = applyCommitAuthorityEvidence(
    previous?.commitHoldRequired ?? false,
    observation.commitAuthorityEvidence,
  );

  const identities = new Set<string>([
    ...(previous?.observedExecutionIdentities ?? []),
    ...observation.observedExecutionIdentities,
  ]);

  const base: Omit<ScopeRetentionAuthorityRecord, "authorityDigest"> = {
    schemaVersion: SCOPE_RETENTION_RECORD_SCHEMA_VERSION,
    namespace: observation.namespace,
    scopeKey: observation.scopeKey,
    sourceWorkflowId: observation.sourceWorkflowId,
    sourceFirstExecutionRunId: observation.sourceFirstExecutionRunId,
    latestClosedAtUtc: observation.isOpen
      ? latestClosedAtUtc
      : latestClosedAtUtc,
    isOpen: observation.isOpen,
    commitHoldRequired,
    observedExecutionIdentities: [...identities].sort(),
    lastAuthoritativelyObservedAtUtc: observedAtUtc,
  };
  return {
    ...base,
    authorityDigest: computeRecordAuthorityDigest(base),
  };
}

export function emptyScopeRetentionLedger(input: {
  namespace: string;
  updatedAtUtc: string;
}): ScopeRetentionAuthorityLedger {
  const base = {
    schemaVersion: SCOPE_RETENTION_LEDGER_SCHEMA_VERSION,
    namespace: input.namespace,
    updatedAtUtc: input.updatedAtUtc,
    scopes: {} as Record<string, ScopeRetentionAuthorityRecord>,
  };
  return { ...base, ledgerDigest: computeLedgerDigest(base) };
}

export function verifyScopeRetentionLedger(
  raw: unknown,
): LedgerIntegrityResult {
  if (!raw || typeof raw !== "object") {
    return { ok: false, reason: "ledger is not an object" };
  }
  const doc = raw as Partial<ScopeRetentionAuthorityLedger>;
  if (doc.schemaVersion !== SCOPE_RETENTION_LEDGER_SCHEMA_VERSION) {
    return { ok: false, reason: "unsupported ledger schemaVersion" };
  }
  if (typeof doc.namespace !== "string" || !doc.namespace) {
    return { ok: false, reason: "ledger missing namespace" };
  }
  if (typeof doc.updatedAtUtc !== "string" || !doc.updatedAtUtc) {
    return { ok: false, reason: "ledger missing updatedAtUtc" };
  }
  if (typeof doc.ledgerDigest !== "string" || !/^[0-9a-f]{64}$/.test(doc.ledgerDigest)) {
    return { ok: false, reason: "ledger missing/malformed ledgerDigest" };
  }
  if (!doc.scopes || typeof doc.scopes !== "object" || Array.isArray(doc.scopes)) {
    return { ok: false, reason: "ledger missing scopes map" };
  }

  const scopes: Record<string, ScopeRetentionAuthorityRecord> = {};
  for (const [key, value] of Object.entries(doc.scopes)) {
    if (!value || typeof value !== "object") {
      return { ok: false, reason: `malformed scope record at ${key}` };
    }
    const r = value as Partial<ScopeRetentionAuthorityRecord>;
    if (r.schemaVersion !== SCOPE_RETENTION_RECORD_SCHEMA_VERSION) {
      return { ok: false, reason: `unsupported record schema at ${key}` };
    }
    if (r.scopeKey !== key) {
      return { ok: false, reason: `scopeKey mismatch at map key ${key}` };
    }
    if (r.namespace !== doc.namespace) {
      return { ok: false, reason: `namespace mismatch at ${key}` };
    }
    if (
      typeof r.sourceWorkflowId !== "string" ||
      typeof r.sourceFirstExecutionRunId !== "string" ||
      typeof r.commitHoldRequired !== "boolean" ||
      typeof r.isOpen !== "boolean" ||
      typeof r.lastAuthoritativelyObservedAtUtc !== "string" ||
      typeof r.authorityDigest !== "string" ||
      !Array.isArray(r.observedExecutionIdentities)
    ) {
      return { ok: false, reason: `incomplete authority record at ${key}` };
    }
    if (
      r.latestClosedAtUtc != null &&
      (typeof r.latestClosedAtUtc !== "string" ||
        !Number.isFinite(Date.parse(r.latestClosedAtUtc)))
    ) {
      return { ok: false, reason: `malformed latestClosedAtUtc at ${key}` };
    }
    const expected = computeRecordAuthorityDigest({
      schemaVersion: r.schemaVersion,
      namespace: r.namespace,
      scopeKey: r.scopeKey,
      sourceWorkflowId: r.sourceWorkflowId,
      sourceFirstExecutionRunId: r.sourceFirstExecutionRunId,
      latestClosedAtUtc: r.latestClosedAtUtc ?? null,
      isOpen: r.isOpen,
      commitHoldRequired: r.commitHoldRequired,
      observedExecutionIdentities: r.observedExecutionIdentities,
      lastAuthoritativelyObservedAtUtc: r.lastAuthoritativelyObservedAtUtc,
    });
    if (expected !== r.authorityDigest) {
      return { ok: false, reason: `authorityDigest mismatch at ${key}` };
    }
    scopes[key] = r as ScopeRetentionAuthorityRecord;
  }

  const ledger: ScopeRetentionAuthorityLedger = {
    schemaVersion: SCOPE_RETENTION_LEDGER_SCHEMA_VERSION,
    namespace: doc.namespace,
    updatedAtUtc: doc.updatedAtUtc,
    ledgerDigest: doc.ledgerDigest,
    scopes,
  };
  const expectedLedger = computeLedgerDigest({
    schemaVersion: ledger.schemaVersion,
    namespace: ledger.namespace,
    updatedAtUtc: ledger.updatedAtUtc,
    scopes: ledger.scopes,
  });
  if (expectedLedger !== ledger.ledgerDigest) {
    return { ok: false, reason: "ledgerDigest mismatch" };
  }
  return { ok: true, ledger };
}

/**
 * Apply authoritative Temporal observations. Never deletes absent scopes.
 * Malformed/contradictory input ⇒ fail closed with zero mutations.
 */
export function updateLedgerFromAuthoritativeObservations(input: {
  previous: ScopeRetentionAuthorityLedger | null;
  namespace: string;
  observedAtUtc: string;
  observations: readonly AuthoritativeScopeObservation[];
}): LedgerUpdateResult {
  for (const o of input.observations) {
    if (o.namespace !== input.namespace) {
      return {
        ok: false,
        reason: `observation namespace mismatch for ${o.scopeKey}`,
      };
    }
  }

  const previous =
    input.previous ??
    emptyScopeRetentionLedger({
      namespace: input.namespace,
      updatedAtUtc: input.observedAtUtc,
    });
  if (previous.namespace !== input.namespace) {
    return { ok: false, reason: "ledger namespace mismatch" };
  }
  const verified = verifyScopeRetentionLedger(previous);
  if (!verified.ok) {
    return { ok: false, reason: verified.reason };
  }

  const nextScopes: Record<string, ScopeRetentionAuthorityRecord> = {
    ...verified.ledger.scopes,
  };
  let mutated = false;

  // Aggregate observations per scopeKey first (open wins; MAX close; OR hold).
  const byScope = new Map<string, AuthoritativeScopeObservation[]>();
  for (const o of input.observations) {
    const list = byScope.get(o.scopeKey) ?? [];
    list.push(o);
    byScope.set(o.scopeKey, list);
  }

  for (const [scopeKey, list] of byScope) {
    const prev = nextScopes[scopeKey];
    let isOpen = false;
    let closedAtUtc: string | null = null;
    let sourceWorkflowId: string | null = null;
    let sourceFirstExecutionRunId: string | null = null;
    const identities = new Set<string>();
    // Fold evidence onto prior durable hold — start from previous, not false.
    let commitHoldRequired = prev?.commitHoldRequired ?? false;
    for (const o of list) {
      if (sourceWorkflowId == null) sourceWorkflowId = o.sourceWorkflowId;
      if (sourceFirstExecutionRunId == null) {
        sourceFirstExecutionRunId = o.sourceFirstExecutionRunId;
      }
      if (o.sourceWorkflowId !== sourceWorkflowId) {
        return {
          ok: false,
          reason: `contradictory sourceWorkflowId for scope ${scopeKey}`,
        };
      }
      if (o.sourceFirstExecutionRunId !== sourceFirstExecutionRunId) {
        return {
          ok: false,
          reason: `contradictory sourceFirstExecutionRunId for scope ${scopeKey}`,
        };
      }
      if (o.isOpen) isOpen = true;
      commitHoldRequired = applyCommitAuthorityEvidence(
        commitHoldRequired,
        o.commitAuthorityEvidence,
      );
      for (const id of o.observedExecutionIdentities) identities.add(id);
      if (!o.isOpen && o.closedAtUtc) {
        if (
          !closedAtUtc ||
          Date.parse(o.closedAtUtc) > Date.parse(closedAtUtc)
        ) {
          closedAtUtc = o.closedAtUtc;
        }
      }
    }

    const built = buildRecord(
      {
        namespace: input.namespace,
        scopeKey,
        sourceWorkflowId: sourceWorkflowId!,
        sourceFirstExecutionRunId: sourceFirstExecutionRunId!,
        isOpen,
        closedAtUtc,
        // Hold already folded below via force; none here avoids double-clear.
        commitAuthorityEvidence: "none",
        observedExecutionIdentities: [...identities],
      },
      input.observedAtUtc,
      prev,
    );
    if ("ok" in built && built.ok === false) {
      return { ok: false, reason: built.reason };
    }
    const record = built as ScopeRetentionAuthorityRecord;
    // Force the folded commitHoldRequired (buildRecord folds again onto prev;
    // keep the batch-aggregated bit authoritative).
    const forcedBase: Omit<ScopeRetentionAuthorityRecord, "authorityDigest"> = {
      schemaVersion: SCOPE_RETENTION_RECORD_SCHEMA_VERSION,
      namespace: record.namespace,
      scopeKey: record.scopeKey,
      sourceWorkflowId: record.sourceWorkflowId,
      sourceFirstExecutionRunId: record.sourceFirstExecutionRunId,
      latestClosedAtUtc: record.latestClosedAtUtc,
      isOpen: record.isOpen,
      commitHoldRequired,
      observedExecutionIdentities: record.observedExecutionIdentities,
      lastAuthoritativelyObservedAtUtc: record.lastAuthoritativelyObservedAtUtc,
    };
    const forced: ScopeRetentionAuthorityRecord = {
      ...forcedBase,
      authorityDigest: computeRecordAuthorityDigest(forcedBase),
    };
    if (
      !prev ||
      prev.authorityDigest !== forced.authorityDigest ||
      prev.lastAuthoritativelyObservedAtUtc !==
        forced.lastAuthoritativelyObservedAtUtc
    ) {
      mutated = true;
    }
    nextScopes[scopeKey] = forced;
  }

  const base = {
    schemaVersion: SCOPE_RETENTION_LEDGER_SCHEMA_VERSION,
    namespace: input.namespace,
    updatedAtUtc: input.observedAtUtc,
    scopes: nextScopes,
  };
  const ledger: ScopeRetentionAuthorityLedger = {
    ...base,
    ledgerDigest: computeLedgerDigest(base),
  };
  return { ok: true, ledger, mutated };
}

/**
 * Merge current Temporal protected scopes with durable ledger authority.
 * Ledger-only closed scopes (Temporal history expired) remain protected until
 * local 37d + commitHold clear eligibility.
 */
export function mergeProtectedScopesWithLedger(input: {
  namespace: string;
  nowUtc: string;
  temporalOpenScopes: readonly string[];
  temporalClosedScopes: readonly {
    scopeKey: string;
    closedAtUtc: string;
    commitAuthorityRequired?: boolean;
  }[];
  ledger: ScopeRetentionAuthorityLedger;
}):
  | {
      ok: true;
      openScopes: string[];
      closedScopes: {
        scopeKey: string;
        closedAtUtc: string;
        commitAuthorityRequired?: boolean;
      }[];
      retainedScopeKeysForGc: string[];
    }
  | { ok: false; reason: string } {
  const verified = verifyScopeRetentionLedger(input.ledger);
  if (!verified.ok) {
    return { ok: false, reason: verified.reason };
  }
  if (verified.ledger.namespace !== input.namespace) {
    return { ok: false, reason: "ledger namespace mismatch during merge" };
  }

  const open = new Set(input.temporalOpenScopes);
  const closed = new Map<
    string,
    { closedAtUtc: string; commitAuthorityRequired: boolean }
  >();

  for (const c of input.temporalClosedScopes) {
    if (open.has(c.scopeKey)) continue;
    closed.set(c.scopeKey, {
      closedAtUtc: c.closedAtUtc,
      commitAuthorityRequired: Boolean(c.commitAuthorityRequired),
    });
  }

  // Ledger scopes absent from current Temporal remain authority.
  for (const [scopeKey, rec] of Object.entries(verified.ledger.scopes)) {
    if (open.has(scopeKey)) continue;
    if (rec.isOpen) {
      // Last authoritative observation was open and Temporal no longer lists it
      // — do NOT treat disappearance as closed/commit success; keep protected.
      open.add(scopeKey);
      closed.delete(scopeKey);
      continue;
    }
    if (closed.has(scopeKey)) {
      const cur = closed.get(scopeKey)!;
      const ledgerMs = rec.latestClosedAtUtc
        ? Date.parse(rec.latestClosedAtUtc)
        : Number.NaN;
      const curMs = Date.parse(cur.closedAtUtc);
      const newer =
        Number.isFinite(ledgerMs) && ledgerMs > curMs
          ? rec.latestClosedAtUtc!
          : cur.closedAtUtc;
      closed.set(scopeKey, {
        closedAtUtc: newer,
        commitAuthorityRequired:
          cur.commitAuthorityRequired || rec.commitHoldRequired,
      });
      continue;
    }
    // Temporal disappeared — ledger is sole close/hold authority.
    if (!rec.latestClosedAtUtc) {
      return {
        ok: false,
        reason: `ledger scope ${scopeKey} closed without latestClosedAtUtc`,
      };
    }
    if (
      !rec.sourceWorkflowId ||
      !rec.sourceFirstExecutionRunId ||
      rec.observedExecutionIdentities.length === 0
    ) {
      return {
        ok: false,
        reason: `ledger scope ${scopeKey} has ambiguous source identity`,
      };
    }
    closed.set(scopeKey, {
      closedAtUtc: rec.latestClosedAtUtc,
      commitAuthorityRequired: rec.commitHoldRequired,
    });
  }

  const closedScopes = [...closed.entries()]
    .filter(([k]) => !open.has(k))
    .map(([scopeKey, v]) => ({
      scopeKey,
      closedAtUtc: v.closedAtUtc,
      ...(v.commitAuthorityRequired
        ? { commitAuthorityRequired: true as const }
        : {}),
    }))
    .sort((a, b) =>
      a.scopeKey < b.scopeKey ? -1 : a.scopeKey > b.scopeKey ? 1 : 0,
    );

  const openScopes = [...open].sort();
  const retainedScopeKeysForGc = [
    ...openScopes,
    ...closedScopes.map((c) => c.scopeKey),
  ].sort();

  return {
    ok: true,
    openScopes,
    closedScopes,
    retainedScopeKeysForGc,
  };
}

/**
 * Fail closed when a local run scope lacks both current Temporal mapping and
 * valid durable ledger authority.
 */
export function assertLocalScopesCoveredByAuthority(input: {
  localScopeKeys: readonly string[];
  openScopes: ReadonlySet<string>;
  closedScopeKeys: ReadonlySet<string>;
  ledger: ScopeRetentionAuthorityLedger;
}): { ok: true } | { ok: false; reason: string } {
  const verified = verifyScopeRetentionLedger(input.ledger);
  if (!verified.ok) {
    return { ok: false, reason: verified.reason };
  }
  for (const scopeKey of input.localScopeKeys) {
    if (input.openScopes.has(scopeKey)) continue;
    if (input.closedScopeKeys.has(scopeKey)) continue;
    if (verified.ledger.scopes[scopeKey]) continue;
    return {
      ok: false,
      reason: `local scope ${scopeKey} lacks Temporal mapping and durable ledger authority; retain/fail closed`,
    };
  }
  return { ok: true };
}

export function loadScopeRetentionLedger(ledgerPath: string): LedgerIntegrityResult {
  if (!fs.existsSync(ledgerPath)) {
    return { ok: false, reason: `ledger missing: ${ledgerPath}` };
  }
  assertNotSymlink(ledgerPath);
  let raw: unknown;
  try {
    raw = JSON.parse(fs.readFileSync(ledgerPath, "utf8"));
  } catch {
    return { ok: false, reason: "ledger JSON parse failed" };
  }
  return verifyScopeRetentionLedger(raw);
}

export function loadScopeRetentionLedgerOrEmpty(input: {
  ledgerPath: string;
  namespace: string;
  nowUtc: string;
}): LedgerIntegrityResult {
  if (!fs.existsSync(input.ledgerPath)) {
    return {
      ok: true,
      ledger: emptyScopeRetentionLedger({
        namespace: input.namespace,
        updatedAtUtc: input.nowUtc,
      }),
    };
  }
  return loadScopeRetentionLedger(input.ledgerPath);
}

/** Atomic durable write (temp + rename). Rejects symlink destinations. */
export function saveScopeRetentionLedger(input: {
  ledgerPath: string;
  ledger: ScopeRetentionAuthorityLedger;
}): { ok: true } | { ok: false; reason: string } {
  const verified = verifyScopeRetentionLedger(input.ledger);
  if (!verified.ok) {
    return { ok: false, reason: verified.reason };
  }
  const dir = path.dirname(input.ledgerPath);
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  if (fs.existsSync(input.ledgerPath)) {
    assertNotSymlink(input.ledgerPath);
  }
  const tmp = `${input.ledgerPath}.tmp.${process.pid}`;
  fs.writeFileSync(tmp, `${JSON.stringify(verified.ledger, null, 2)}\n`, {
    mode: 0o600,
  });
  fs.renameSync(tmp, input.ledgerPath);
  return { ok: true };
}

/**
 * Observations derived from protected-scope build mappings (post commit-authority).
 */
export function observationsFromProtectedBuild(input: {
  namespace: string;
  openScopes: readonly string[];
  closedScopes: readonly {
    scopeKey: string;
    closedAtUtc: string;
    commitAuthorityRequired?: boolean;
  }[];
  /** scopeKey → source identity from successful mappings */
  sourceByScope: ReadonlyMap<
    string,
    {
      sourceWorkflowId: string;
      sourceFirstExecutionRunId: string;
      observedExecutionIdentities: readonly string[];
    }
  >;
  /** scopeKey → discriminated commit evidence from current corpus */
  evidenceByScope: ReadonlyMap<string, CommitAuthorityEvidence>;
}):
  | { ok: true; observations: AuthoritativeScopeObservation[] }
  | { ok: false; reason: string } {
  const observations: AuthoritativeScopeObservation[] = [];
  for (const scopeKey of input.openScopes) {
    const src = input.sourceByScope.get(scopeKey);
    if (!src) {
      return {
        ok: false,
        reason: `open scope ${scopeKey} missing source identity for ledger`,
      };
    }
    observations.push({
      namespace: input.namespace,
      scopeKey,
      sourceWorkflowId: src.sourceWorkflowId,
      sourceFirstExecutionRunId: src.sourceFirstExecutionRunId,
      isOpen: true,
      closedAtUtc: null,
      commitAuthorityEvidence: input.evidenceByScope.get(scopeKey) ?? "none",
      observedExecutionIdentities: src.observedExecutionIdentities,
    });
  }
  for (const c of input.closedScopes) {
    const src = input.sourceByScope.get(c.scopeKey);
    if (!src) {
      return {
        ok: false,
        reason: `closed scope ${c.scopeKey} missing source identity for ledger`,
      };
    }
    observations.push({
      namespace: input.namespace,
      scopeKey: c.scopeKey,
      sourceWorkflowId: src.sourceWorkflowId,
      sourceFirstExecutionRunId: src.sourceFirstExecutionRunId,
      isOpen: false,
      closedAtUtc: c.closedAtUtc,
      commitAuthorityEvidence: input.evidenceByScope.get(c.scopeKey) ?? "none",
      observedExecutionIdentities: src.observedExecutionIdentities,
    });
  }
  return { ok: true, observations };
}

export type LedgerPruneResult =
  | {
      ok: true;
      prunedScopeKeys: string[];
      ledger: ScopeRetentionAuthorityLedger;
      mutated: boolean;
    }
  | { ok: false; reason: string };

/**
 * Remove ledger records that are no longer needed as durable retention authority.
 *
 * A record may be removed ONLY when all of the following hold in one
 * maintenance-locked retention execution:
 *   - current exhaustive Temporal authority does not list the source as open
 *   - scope age >= local retention boundary (37d)
 *   - commit hold == false
 *   - all local per-scope capability directories selected for deletion are absent
 *     after the operation (caller proves via terminalDeletedScopeKeys)
 *   - SnapshotAuthorization state no longer needs the record
 *   - SnapshotObject mark/sweep completed without failure (retentionOpsFailed=false)
 *
 * Dry-run MUST NOT mutate. Any deletion/GC failure ⇒ do not prune.
 * Missing directories alone do NOT imply eligibility — scope must be a successful
 * terminal retention candidate with valid Temporal+ledger authority.
 */
export function pruneTerminalScopeRetentionRecords(input: {
  previous: ScopeRetentionAuthorityLedger;
  nowUtc: string;
  temporalOpenScopeKeys: ReadonlySet<string>;
  /**
   * Scopes that were delete_candidates AND whose selected per-scope capability
   * directories are absent after a successful execute (not merely pre-missing).
   */
  terminalDeletedScopeKeys: ReadonlySet<string>;
  /** Scopes whose SnapshotAuthorization still requires ledger authority. */
  scopesNeedingAuthorizationAuthority: ReadonlySet<string>;
  dryRun: boolean;
  /** True when any filesystem/GC operation failed in this retention execution. */
  retentionOpsFailed: boolean;
  closedRetentionDays?: number;
}): LedgerPruneResult {
  const verified = verifyScopeRetentionLedger(input.previous);
  if (!verified.ok) {
    return { ok: false, reason: verified.reason };
  }
  if (input.dryRun) {
    return {
      ok: true,
      prunedScopeKeys: [],
      ledger: verified.ledger,
      mutated: false,
    };
  }
  if (input.retentionOpsFailed) {
    return {
      ok: true,
      prunedScopeKeys: [],
      ledger: verified.ledger,
      mutated: false,
    };
  }

  const retentionDays =
    input.closedRetentionDays ?? LOCAL_CLOSED_SCOPE_RETENTION_DAYS;
  const nowMs = Date.parse(input.nowUtc);
  if (!Number.isFinite(nowMs)) {
    return { ok: false, reason: "unparseable nowUtc for ledger prune" };
  }

  const nextScopes: Record<string, ScopeRetentionAuthorityRecord> = {
    ...verified.ledger.scopes,
  };
  const prunedScopeKeys: string[] = [];

  for (const [scopeKey, rec] of Object.entries(verified.ledger.scopes)) {
    if (input.temporalOpenScopeKeys.has(scopeKey) || rec.isOpen) {
      continue;
    }
    if (rec.commitHoldRequired) {
      continue;
    }
    if (!input.terminalDeletedScopeKeys.has(scopeKey)) {
      continue;
    }
    if (input.scopesNeedingAuthorizationAuthority.has(scopeKey)) {
      continue;
    }
    if (!rec.latestClosedAtUtc) {
      continue;
    }
    const closedMs = Date.parse(rec.latestClosedAtUtc);
    if (!Number.isFinite(closedMs)) {
      return {
        ok: false,
        reason: `unparseable latestClosedAtUtc for ledger prune of ${scopeKey}`,
      };
    }
    const ageDays = (nowMs - closedMs) / (24 * 60 * 60 * 1000);
    if (ageDays < retentionDays) {
      continue;
    }
    delete nextScopes[scopeKey];
    prunedScopeKeys.push(scopeKey);
  }

  if (prunedScopeKeys.length === 0) {
    return {
      ok: true,
      prunedScopeKeys: [],
      ledger: verified.ledger,
      mutated: false,
    };
  }

  const base = {
    schemaVersion: SCOPE_RETENTION_LEDGER_SCHEMA_VERSION,
    namespace: verified.ledger.namespace,
    updatedAtUtc: input.nowUtc,
    scopes: nextScopes,
  };
  const ledger: ScopeRetentionAuthorityLedger = {
    ...base,
    ledgerDigest: computeLedgerDigest(base),
  };
  const check = verifyScopeRetentionLedger(ledger);
  if (!check.ok) {
    return { ok: false, reason: check.reason };
  }
  return {
    ok: true,
    prunedScopeKeys: prunedScopeKeys.sort(),
    ledger,
    mutated: true,
  };
}
