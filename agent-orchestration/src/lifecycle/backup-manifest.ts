/**
 * Canonical backup manifest (TA013.3).
 * Integrity is checkable independently of filenames (sha256 of sorted members).
 * Verification MUST re-hash actual member bytes — not only the digest metadata.
 */

import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { STORAGE_CAPABILITY_IDS } from "../runtime/capability-ids.js";
import { BACKUP_MANIFEST_SCHEMA_VERSION } from "./recovery-model.js";

export const BACKUP_SET_CAPABILITY_IDS = STORAGE_CAPABILITY_IDS;

/** Capability ids that are intentionally reconstructible (none for baseline). */
export const RECONSTRUCTIBLE_EXCLUSIONS: readonly string[] = [];

export interface BackupMemberDigest {
  readonly relativePath: string;
  readonly sha256: string;
  readonly bytes: number;
  /** Optional capability identity when member is under filesystem/cap/<id>/. */
  readonly capabilityId?: string;
}

export interface BackupManifestV1 {
  readonly schemaVersion: typeof BACKUP_MANIFEST_SCHEMA_VERSION;
  readonly createdAtUtc: string;
  readonly backupId: string;
  readonly consistencyBoundary: "workers-and-temporal-quiesced";
  readonly applicationReleaseSha: string;
  readonly temporalServerVersion: string;
  readonly temporalServerImageRef: string;
  readonly postgresImage: string;
  readonly temporalNamespace: string;
  readonly repositoryKey: string;
  readonly commitTargetRef: string;
  readonly pinsChecksum: string;
  readonly capabilityRoots: readonly string[];
  readonly members: readonly BackupMemberDigest[];
  /** sha256 of canonical member list JSON (paths + digests + bytes). */
  readonly membersDigest: string;
}

const FORBIDDEN_MANIFEST_KEY =
  /password|secret|credential|api[_-]?key|token|private[_-]?key/i;

export function assertManifestHasNoSecrets(value: unknown, path = "$"): void {
  if (value === null || value === undefined) return;
  if (typeof value === "string") {
    if (
      /-----BEGIN [A-Z ]+PRIVATE KEY-----/.test(value) ||
      /postgres:\/\/[^:]+:[^@]+@/i.test(value)
    ) {
      throw new Error(`forbidden secret material at ${path}`);
    }
    return;
  }
  if (typeof value !== "object") return;
  if (Array.isArray(value)) {
    value.forEach((v, i) => assertManifestHasNoSecrets(v, `${path}[${i}]`));
    return;
  }
  for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
    if (FORBIDDEN_MANIFEST_KEY.test(k)) {
      throw new Error(`forbidden secret key ${k} at ${path}`);
    }
    assertManifestHasNoSecrets(v, `${path}.${k}`);
  }
}

export function canonicalMembersJson(
  members: readonly BackupMemberDigest[],
): string {
  const sorted = [...members].sort((a, b) =>
    a.relativePath < b.relativePath
      ? -1
      : a.relativePath > b.relativePath
        ? 1
        : 0,
  );
  return `${JSON.stringify(sorted)}\n`;
}

export function digestMembers(
  members: readonly BackupMemberDigest[],
): string {
  return createHash("sha256")
    .update(canonicalMembersJson(members))
    .digest("hex");
}

export function canonicalizeManifest(manifest: BackupManifestV1): string {
  const body = {
    schemaVersion: manifest.schemaVersion,
    createdAtUtc: manifest.createdAtUtc,
    backupId: manifest.backupId,
    consistencyBoundary: manifest.consistencyBoundary,
    applicationReleaseSha: manifest.applicationReleaseSha,
    temporalServerVersion: manifest.temporalServerVersion,
    temporalServerImageRef: manifest.temporalServerImageRef,
    postgresImage: manifest.postgresImage,
    temporalNamespace: manifest.temporalNamespace,
    repositoryKey: manifest.repositoryKey,
    commitTargetRef: manifest.commitTargetRef,
    pinsChecksum: manifest.pinsChecksum,
    capabilityRoots: [...manifest.capabilityRoots].sort(),
    members: [...manifest.members].sort((a, b) =>
      a.relativePath < b.relativePath
        ? -1
        : a.relativePath > b.relativePath
          ? 1
          : 0,
    ),
    membersDigest: manifest.membersDigest,
  };
  assertManifestHasNoSecrets(body);
  return `${JSON.stringify(body)}\n`;
}

/** Required recovery-set member classes (path prefixes under stage root). */
export const REQUIRED_BACKUP_MEMBER_CLASSES = [
  "temporal/temporal.sql",
  "temporal/temporal_visibility.sql",
  "temporal/cluster-meta.json",
  "git/",
  "deployment/meta.json",
  "deployment/scope-retention-authority-ledger.json",
] as const;

/** Capability root representation path under the staged tree. */
export function capabilityMemberPrefix(capabilityId: string): string {
  return `filesystem/cap/${capabilityId}/`;
}

export function requiredCapabilityMemberPrefixes(
  capabilityIds: readonly string[] = BACKUP_SET_CAPABILITY_IDS,
): string[] {
  return [...capabilityIds]
    .filter((id) => !RECONSTRUCTIBLE_EXCLUSIONS.includes(id))
    .map(capabilityMemberPrefix)
    .sort();
}

export type RecoverySetCheck =
  | { ok: true }
  | { ok: false; reason: string };

/**
 * Enforce complete required recovery-set contract before a manifest may succeed.
 * Staged member paths and capability identities must agree.
 */
export function assertCompleteRecoverySet(input: {
  members: readonly BackupMemberDigest[];
  capabilityRoots?: readonly string[];
}): RecoverySetCheck {
  const paths = input.members.map((m) => m.relativePath);
  const pathSet = new Set(paths);
  if (pathSet.size !== paths.length) {
    return { ok: false, reason: "duplicate member paths" };
  }
  for (const p of paths) {
    if (p.startsWith("/") || p.includes("\\") || p.split("/").includes("..")) {
      return { ok: false, reason: `illegal member path: ${p}` };
    }
  }

  for (const req of REQUIRED_BACKUP_MEMBER_CLASSES) {
    if (req.endsWith("/")) {
      if (!paths.some((p) => p === req.slice(0, -1) || p.startsWith(req))) {
        return { ok: false, reason: `missing required class ${req}` };
      }
    } else if (!pathSet.has(req) && !paths.some((p) => p === req)) {
      return { ok: false, reason: `missing required member ${req}` };
    }
  }

  // Git authority evidence
  const hasGit =
    paths.some((p) => p.startsWith("git/") && p.includes("git-dir.tar")) ||
    paths.some((p) => p.startsWith("git/") && p.includes("repository.tar"));
  if (!hasGit) {
    return { ok: false, reason: "missing Git authority archive under git/" };
  }

  const caps = [
    ...(input.capabilityRoots ?? BACKUP_SET_CAPABILITY_IDS),
  ].filter((id) => !RECONSTRUCTIBLE_EXCLUSIONS.includes(id));
  for (const id of caps) {
    const prefix = capabilityMemberPrefix(id);
    const matching = input.members.filter((m) =>
      m.relativePath.startsWith(prefix),
    );
    if (matching.length === 0) {
      return {
        ok: false,
        reason: `missing capability class representation: ${id}`,
      };
    }
    for (const m of matching) {
      if (m.capabilityId && m.capabilityId !== id) {
        return {
          ok: false,
          reason: `capability identity mismatch for ${m.relativePath}`,
        };
      }
    }
  }

  // Reject legacy mismatched layout
  if (paths.some((p) => p.startsWith("filesystem/cap-tree/"))) {
    return {
      ok: false,
      reason:
        "legacy filesystem/cap-tree/ layout forbidden; use filesystem/cap/<id>/",
    };
  }

  // Temporal database dumps (Model B: schema/data only — no global role/password authority)
  for (const dumpPath of [
    "temporal/temporal.sql",
    "temporal/temporal_visibility.sql",
  ] as const) {
    const dump = input.members.find((m) => m.relativePath === dumpPath);
    if (!dump || dump.bytes <= 0) {
      return { ok: false, reason: `${dumpPath} missing or empty` };
    }
  }

  // Durable retention ledger (30d→37d authority bridge)
  const ledger = input.members.find(
    (m) =>
      m.relativePath === "deployment/scope-retention-authority-ledger.json",
  );
  if (!ledger || ledger.bytes <= 0) {
    return {
      ok: false,
      reason: "deployment/scope-retention-authority-ledger.json missing or empty",
    };
  }

  return { ok: true };
}

export function buildBackupManifest(input: {
  createdAtUtc: string;
  backupId: string;
  applicationReleaseSha: string;
  temporalServerVersion: string;
  temporalServerImageRef: string;
  postgresImage: string;
  temporalNamespace: string;
  repositoryKey: string;
  commitTargetRef: string;
  pinsChecksum: string;
  members: readonly BackupMemberDigest[];
  capabilityRoots?: readonly string[];
}): BackupManifestV1 {
  if (!/^[0-9a-f]{7,64}$/.test(input.applicationReleaseSha)) {
    throw new Error("applicationReleaseSha must be hex git sha");
  }
  if (!input.backupId || input.backupId.includes("..")) {
    throw new Error("invalid backupId");
  }
  const capabilityRoots = [
    ...(input.capabilityRoots ?? BACKUP_SET_CAPABILITY_IDS),
  ].sort();
  const complete = assertCompleteRecoverySet({
    members: input.members,
    capabilityRoots,
  });
  if (!complete.ok) {
    throw new Error(`incomplete recovery set: ${complete.reason}`);
  }
  const membersDigest = digestMembers(input.members);
  const manifest: BackupManifestV1 = {
    schemaVersion: BACKUP_MANIFEST_SCHEMA_VERSION,
    createdAtUtc: input.createdAtUtc,
    backupId: input.backupId,
    consistencyBoundary: "workers-and-temporal-quiesced",
    applicationReleaseSha: input.applicationReleaseSha,
    temporalServerVersion: input.temporalServerVersion,
    temporalServerImageRef: input.temporalServerImageRef,
    postgresImage: input.postgresImage,
    temporalNamespace: input.temporalNamespace,
    repositoryKey: input.repositoryKey,
    commitTargetRef: input.commitTargetRef,
    pinsChecksum: input.pinsChecksum,
    capabilityRoots,
    members: [...input.members].sort((a, b) =>
      a.relativePath < b.relativePath
        ? -1
        : a.relativePath > b.relativePath
          ? 1
          : 0,
    ),
    membersDigest,
  };
  assertManifestHasNoSecrets(manifest);
  return manifest;
}

/** Metadata-only check (digest of digests). Prefer verifyManifestAgainstTree. */
export function verifyManifestMembers(
  manifest: BackupManifestV1,
): { ok: true } | { ok: false; reason: string } {
  const expected = digestMembers(manifest.members);
  if (expected !== manifest.membersDigest) {
    return { ok: false, reason: "membersDigest mismatch" };
  }
  try {
    assertManifestHasNoSecrets(manifest);
  } catch (e) {
    return {
      ok: false,
      reason: e instanceof Error ? e.message : "secret check failed",
    };
  }
  const complete = assertCompleteRecoverySet({
    members: manifest.members,
    capabilityRoots: manifest.capabilityRoots,
  });
  if (!complete.ok) return complete;
  return { ok: true };
}

/**
 * Full restore/staging verification: decode, reject illegal paths, require
 * mandatory classes, re-open every member, SHA-256 actual bytes, compare size
 * and digest, verify aggregate membersDigest.
 */
export function verifyManifestAgainstTree(input: {
  manifest: BackupManifestV1;
  stageRoot: string;
}): { ok: true } | { ok: false; reason: string } {
  const meta = verifyManifestMembers(input.manifest);
  if (!meta.ok) return meta;

  const seen = new Set<string>();
  for (const member of input.manifest.members) {
    if (seen.has(member.relativePath)) {
      return { ok: false, reason: `duplicate member ${member.relativePath}` };
    }
    seen.add(member.relativePath);
    if (
      member.relativePath.startsWith("/") ||
      member.relativePath.includes("..") ||
      path.isAbsolute(member.relativePath)
    ) {
      return {
        ok: false,
        reason: `absolute/traversal member path: ${member.relativePath}`,
      };
    }
    const abs = path.join(input.stageRoot, member.relativePath);
    let st: fs.Stats;
    try {
      st = fs.lstatSync(abs);
    } catch {
      return { ok: false, reason: `member missing on disk: ${member.relativePath}` };
    }
    if (st.isSymbolicLink()) {
      return { ok: false, reason: `member is symlink: ${member.relativePath}` };
    }
    if (!st.isFile()) {
      return { ok: false, reason: `member not a file: ${member.relativePath}` };
    }
    const buf = fs.readFileSync(abs);
    if (buf.length !== member.bytes) {
      return {
        ok: false,
        reason: `byte size mismatch for ${member.relativePath}`,
      };
    }
    const actual = createHash("sha256").update(buf).digest("hex");
    if (actual !== member.sha256) {
      return {
        ok: false,
        reason: `sha256 mismatch for ${member.relativePath}`,
      };
    }
  }

  const aggregate = digestMembers(input.manifest.members);
  if (aggregate !== input.manifest.membersDigest) {
    return { ok: false, reason: "aggregate membersDigest mismatch" };
  }
  return { ok: true };
}

/** @deprecated use REQUIRED_BACKUP_MEMBER_CLASSES + capability prefixes */
export const REQUIRED_BACKUP_MEMBER_PREFIXES = [
  "temporal/temporal.sql",
  "temporal/temporal_visibility.sql",
  "temporal/cluster-meta.json",
  "filesystem/cap/",
  "git/",
  "deployment/meta.json",
  "deployment/scope-retention-authority-ledger.json",
  "MANIFEST.json",
] as const;

export function annotateCapabilityMembers(
  members: readonly BackupMemberDigest[],
): BackupMemberDigest[] {
  return members.map((m) => {
    const match = /^filesystem\/cap\/([^/]+)\//.exec(m.relativePath);
    if (!match) return m;
    return { ...m, capabilityId: match[1]! };
  });
}
