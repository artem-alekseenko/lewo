/**
 * Restore runtime compatibility validator (TA013.3).
 *
 * `runtime-images.env exists` is NOT compatibility proof.
 * Authority evidence must carry the validator's bounded result and digests.
 */

import { createHash } from "node:crypto";
import type { BackupManifestV1 } from "./backup-manifest.js";
import { parseRuntimeImagesEnv } from "./temporal-upgrade.js";

export const RESTORE_COMPATIBILITY_SCHEMA_VERSION =
  "lewo-restore-compatibility/v1" as const;

export const DATA_RESTORE_EVIDENCE_SCHEMA_VERSION =
  "lewo-data-restore-evidence/v1" as const;

export const AUTHORITY_REAPPLICATION_SCHEMA_VERSION =
  "lewo-restore-authority-reapplication/v1" as const;

export interface RuntimeAuthoritySelection {
  readonly temporalServerVersion: string;
  readonly temporalServerImageRef: string;
  readonly adminToolsImage: string;
  readonly postgresImage: string;
  readonly postgresMajor: number;
}

export interface RestoreCompatibilityResult {
  readonly schemaVersion: typeof RESTORE_COMPATIBILITY_SCHEMA_VERSION;
  readonly compatible: boolean;
  readonly reason?: string;
  readonly backupTemporalServerVersion: string;
  readonly backupTemporalServerImageRef: string;
  readonly backupPostgresImage: string;
  readonly backupPostgresMajor: number;
  readonly selectedTemporalServerVersion: string;
  readonly selectedTemporalServerImageRef: string;
  readonly selectedAdminToolsImage: string;
  readonly selectedPostgresImage: string;
  readonly selectedPostgresMajor: number;
  readonly schemaDirection: "none" | "forward_or_same" | "downgrade_forbidden";
  readonly evidenceDigest: string;
}

function imageMajor(postgresImage: string): number | null {
  // postgres:16.9-alpine@sha256:... or postgres:16
  const m = postgresImage.match(/(?:^|\/)postgres:(\d+)/i);
  if (!m) return null;
  const n = Number(m[1]);
  return Number.isInteger(n) ? n : null;
}

function normalizeVersion(v: string): string {
  return v.trim().replace(/^v/i, "");
}

function digestOf(value: unknown): string {
  return createHash("sha256")
    .update(JSON.stringify(value), "utf8")
    .digest("hex");
}

/**
 * Strict TA013.3 restore compatibility: exact Temporal version/image match;
 * PostgreSQL major must match; no automatic downgrade.
 */
export function validateRestoreCompatibility(input: {
  manifest: Pick<
    BackupManifestV1,
    | "temporalServerVersion"
    | "temporalServerImageRef"
    | "postgresImage"
  >;
  selected: RuntimeAuthoritySelection;
}): RestoreCompatibilityResult {
  const backupTemporalServerVersion = normalizeVersion(
    input.manifest.temporalServerVersion,
  );
  const selectedTemporalServerVersion = normalizeVersion(
    input.selected.temporalServerVersion,
  );
  const backupPostgresMajor =
    imageMajor(input.manifest.postgresImage) ??
    imageMajor(input.selected.postgresImage);
  const selectedPostgresMajor = input.selected.postgresMajor;

  const base = {
    schemaVersion: RESTORE_COMPATIBILITY_SCHEMA_VERSION,
    backupTemporalServerVersion,
    backupTemporalServerImageRef: input.manifest.temporalServerImageRef,
    backupPostgresImage: input.manifest.postgresImage,
    backupPostgresMajor: backupPostgresMajor ?? -1,
    selectedTemporalServerVersion,
    selectedTemporalServerImageRef: input.selected.temporalServerImageRef,
    selectedAdminToolsImage: input.selected.adminToolsImage,
    selectedPostgresImage: input.selected.postgresImage,
    selectedPostgresMajor,
  };

  const fail = (reason: string, schemaDirection: RestoreCompatibilityResult["schemaDirection"]): RestoreCompatibilityResult => {
    const body = { ...base, compatible: false, reason, schemaDirection };
    return { ...body, evidenceDigest: digestOf(body) };
  };

  if (!backupTemporalServerVersion || !selectedTemporalServerVersion) {
    return fail("missing Temporal server version identity", "none");
  }
  if (backupTemporalServerVersion !== selectedTemporalServerVersion) {
    return fail(
      `Temporal version mismatch backup=${backupTemporalServerVersion} selected=${selectedTemporalServerVersion}`,
      selectedTemporalServerVersion < backupTemporalServerVersion
        ? "downgrade_forbidden"
        : "forward_or_same",
    );
  }
  if (
    !input.manifest.temporalServerImageRef ||
    input.manifest.temporalServerImageRef !==
      input.selected.temporalServerImageRef
  ) {
    return fail("Temporal server image identity mismatch", "none");
  }
  if (!input.selected.adminToolsImage) {
    return fail("selected admin-tools identity missing", "none");
  }
  if (backupPostgresMajor == null || backupPostgresMajor < 0) {
    return fail("backup PostgreSQL major unparseable", "none");
  }
  if (
    !Number.isInteger(selectedPostgresMajor) ||
    selectedPostgresMajor !== backupPostgresMajor
  ) {
    if (selectedPostgresMajor < backupPostgresMajor) {
      return fail(
        `PostgreSQL major downgrade forbidden backup=${backupPostgresMajor} selected=${selectedPostgresMajor}`,
        "downgrade_forbidden",
      );
    }
    return fail(
      `PostgreSQL major mismatch backup=${backupPostgresMajor} selected=${selectedPostgresMajor}`,
      "none",
    );
  }

  const okBody = {
    ...base,
    compatible: true as const,
    schemaDirection: "forward_or_same" as const,
  };
  return { ...okBody, evidenceDigest: digestOf(okBody) };
}

export function runtimeAuthorityFromImagesEnv(input: {
  runtimeImagesEnvRaw: string;
  postgresImage: string;
  temporalServerVersion: string;
}): RuntimeAuthoritySelection | { ok: false; reason: string } {
  let parsed: ReturnType<typeof parseRuntimeImagesEnv>;
  try {
    parsed = parseRuntimeImagesEnv(input.runtimeImagesEnvRaw);
  } catch (e) {
    return {
      ok: false,
      reason: `runtime-images.env parse failed: ${
        e instanceof Error ? e.message : String(e)
      }`,
    };
  }
  const major = imageMajor(input.postgresImage);
  if (major == null) {
    return { ok: false, reason: "selected PostgreSQL image major unparseable" };
  }
  return {
    temporalServerVersion: input.temporalServerVersion,
    temporalServerImageRef: parsed.serverImageRef,
    adminToolsImage: parsed.adminToolsImage,
    postgresImage: input.postgresImage,
    postgresMajor: major,
  };
}

export interface DataRestoreEvidenceV1 {
  readonly schemaVersion: typeof DATA_RESTORE_EVIDENCE_SCHEMA_VERSION;
  readonly restoreOperationId: string;
  readonly backupId: string;
  readonly resticSnapshotId: string;
  readonly manifestDigest: string;
  readonly recoverySetDigest: string;
  readonly repositoryIdentity: string;
  readonly capabilityRootIdentity: string;
  readonly completedAtUtc: string;
  readonly result: "data_restored_awaiting_authority";
}

export function parseDataRestoreEvidence(
  raw: unknown,
): DataRestoreEvidenceV1 | { ok: false; reason: string } {
  if (!raw || typeof raw !== "object") {
    return { ok: false, reason: "data-restore evidence not an object" };
  }
  const e = raw as Record<string, unknown>;
  if (e.schemaVersion !== DATA_RESTORE_EVIDENCE_SCHEMA_VERSION) {
    return { ok: false, reason: "unsupported data-restore evidence schema" };
  }
  const req = [
    "restoreOperationId",
    "backupId",
    "resticSnapshotId",
    "manifestDigest",
    "recoverySetDigest",
    "repositoryIdentity",
    "capabilityRootIdentity",
    "completedAtUtc",
  ] as const;
  for (const k of req) {
    if (typeof e[k] !== "string" || !(e[k] as string).trim()) {
      return { ok: false, reason: `data-restore evidence missing ${k}` };
    }
  }
  if (e.result !== "data_restored_awaiting_authority") {
    return { ok: false, reason: "data-restore evidence result invalid" };
  }
  return {
    schemaVersion: DATA_RESTORE_EVIDENCE_SCHEMA_VERSION,
    restoreOperationId: e.restoreOperationId as string,
    backupId: e.backupId as string,
    resticSnapshotId: e.resticSnapshotId as string,
    manifestDigest: e.manifestDigest as string,
    recoverySetDigest: e.recoverySetDigest as string,
    repositoryIdentity: e.repositoryIdentity as string,
    capabilityRootIdentity: e.capabilityRootIdentity as string,
    completedAtUtc: e.completedAtUtc as string,
    result: "data_restored_awaiting_authority",
  };
}

export interface AuthorityReapplicationEvidenceV1 {
  readonly schemaVersion: typeof AUTHORITY_REAPPLICATION_SCHEMA_VERSION;
  readonly restoreOperationId: string;
  readonly backupId: string;
  readonly manifestDigest: string;
  readonly recoverySetDigest: string;
  readonly generatedAtUtc: string;
  readonly ansibleOwnershipReapplied: boolean;
  readonly tlsProvisionedFromVault: boolean;
  readonly secretsNotRestoredFromBackup: boolean;
  readonly secretsProvisionedFromVault: boolean;
  readonly capabilityValidator: { exitCode: number; path: string };
  readonly gitValidator: { exitCode: number; path: string };
  readonly runtimeCompatibility: RestoreCompatibilityResult;
}

export function validateAuthorityReapplicationEvidence(input: {
  evidence: unknown;
  phase1: DataRestoreEvidenceV1;
}): { ok: true; evidence: AuthorityReapplicationEvidenceV1 } | { ok: false; reason: string } {
  if (!input.evidence || typeof input.evidence !== "object") {
    return { ok: false, reason: "authority evidence not an object" };
  }
  const e = input.evidence as Record<string, unknown>;
  if (e.schemaVersion !== AUTHORITY_REAPPLICATION_SCHEMA_VERSION) {
    return { ok: false, reason: "unsupported authority evidence schema" };
  }
  for (const k of [
    "restoreOperationId",
    "backupId",
    "manifestDigest",
    "recoverySetDigest",
  ] as const) {
    if (typeof e[k] !== "string" || !(e[k] as string).trim()) {
      return { ok: false, reason: `authority evidence missing ${k}` };
    }
  }
  if (e.restoreOperationId !== input.phase1.restoreOperationId) {
    return {
      ok: false,
      reason: "authority evidence restoreOperationId mismatch (stale/other restore)",
    };
  }
  if (e.backupId !== input.phase1.backupId) {
    return { ok: false, reason: "authority evidence backupId mismatch" };
  }
  if (e.manifestDigest !== input.phase1.manifestDigest) {
    return { ok: false, reason: "authority evidence manifestDigest mismatch" };
  }
  if (e.recoverySetDigest !== input.phase1.recoverySetDigest) {
    return {
      ok: false,
      reason: "authority evidence recoverySetDigest mismatch",
    };
  }
  if (
    !e.ansibleOwnershipReapplied ||
    !e.tlsProvisionedFromVault ||
    !e.secretsNotRestoredFromBackup ||
    !e.secretsProvisionedFromVault
  ) {
    return { ok: false, reason: "authority checklist incomplete" };
  }
  const cap = e.capabilityValidator as { exitCode?: number } | undefined;
  const git = e.gitValidator as { exitCode?: number } | undefined;
  if (!cap || cap.exitCode !== 0 || !git || git.exitCode !== 0) {
    return { ok: false, reason: "validator exit codes not successful" };
  }
  const compat = e.runtimeCompatibility as RestoreCompatibilityResult | undefined;
  if (
    !compat ||
    compat.schemaVersion !== RESTORE_COMPATIBILITY_SCHEMA_VERSION ||
    compat.compatible !== true ||
    typeof compat.evidenceDigest !== "string"
  ) {
    return {
      ok: false,
      reason: "runtimeCompatibility not established by typed validator",
    };
  }
  return { ok: true, evidence: e as unknown as AuthorityReapplicationEvidenceV1 };
}

export function sha256HexOfFileBytes(bytes: Buffer | string): string {
  return createHash("sha256").update(bytes).digest("hex");
}
