/**
 * Immutable release identity + chronological retention ordering (TA013.3).
 *
 * Release SHA lexical order has no temporal meaning.
 * Operator-supplied expected SHA alone is not source validation when it equals
 * the same parameter used as candidateSha.
 */

import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

export const RELEASE_MANIFEST_SCHEMA_VERSION = "lewo-release-manifest/v1";

export interface ReleaseContentDigest {
  readonly relativePath: string;
  readonly sha256: string;
  readonly bytes: number;
}

export interface ReleaseManifestV1 {
  readonly schemaVersion: typeof RELEASE_MANIFEST_SCHEMA_VERSION;
  readonly releaseSha: string;
  readonly sourceIdentity: string;
  readonly installedAtUtc: string;
  readonly successfullyDeployedAtUtc?: string;
  readonly operationSequence?: number;
  readonly contentDigests: readonly ReleaseContentDigest[];
  readonly contentDigestRoot: string;
}

export type ReleaseIdentityProof =
  | { ok: true; sourceIdentity: string; method: "git-head" | "manifest" }
  | { ok: false; reason: string };

/**
 * Derive actual source identity from a staged tree (Git HEAD when available).
 */
export function deriveSourceReleaseIdentity(sourceRoot: string): ReleaseIdentityProof {
  if (!fs.existsSync(sourceRoot) || !fs.statSync(sourceRoot).isDirectory()) {
    return { ok: false, reason: "source root missing" };
  }
  const git = spawnSync(
    "git",
    ["-C", sourceRoot, "rev-parse", "HEAD"],
    { encoding: "utf8" },
  );
  if (git.status === 0) {
    const sha = git.stdout.trim().toLowerCase();
    if (/^[0-9a-f]{7,64}$/.test(sha)) {
      return { ok: true, sourceIdentity: sha, method: "git-head" };
    }
  }
  // Non-git stage: require an explicit source identity file written by the
  // trusted packaging boundary (not operator CLI echo of candidateSha).
  const identityFile = path.join(sourceRoot, ".lewo-source-identity");
  if (fs.existsSync(identityFile)) {
    const sha = fs.readFileSync(identityFile, "utf8").trim().toLowerCase();
    if (/^[0-9a-f]{7,64}$/.test(sha)) {
      return { ok: true, sourceIdentity: sha, method: "manifest" };
    }
    return { ok: false, reason: "invalid .lewo-source-identity" };
  }
  return {
    ok: false,
    reason:
      "cannot derive source identity (not a git tree and .lewo-source-identity missing)",
  };
}

/**
 * Prove requested candidateSha corresponds to staged source identity.
 * Rejects the anti-pattern of comparing LEWO_EXPECTED_SOURCE_SHA == CANDIDATE_SHA
 * when both originate from the same operator parameter.
 */
export function proveCandidateMatchesSource(input: {
  candidateSha: string;
  sourceRoot: string;
  /** Independent expected identity from a trusted packaging/CI boundary. */
  independentExpectedSha?: string;
}): { ok: true; sourceIdentity: string } | { ok: false; reason: string } {
  if (!/^[0-9a-f]{7,64}$/.test(input.candidateSha)) {
    return { ok: false, reason: "invalid candidateSha" };
  }
  const derived = deriveSourceReleaseIdentity(input.sourceRoot);
  if (!derived.ok) return derived;

  const full = derived.sourceIdentity;
  const cand = input.candidateSha.toLowerCase();
  const matches =
    full === cand ||
    (cand.length >= 7 && full.startsWith(cand)) ||
    (full.length >= 7 && cand.startsWith(full));
  if (!matches) {
    return {
      ok: false,
      reason: `candidateSha ${cand} does not match derived source identity ${full}`,
    };
  }
  if (input.independentExpectedSha) {
    const exp = input.independentExpectedSha.toLowerCase();
    const expMatches =
      full === exp ||
      (exp.length >= 7 && full.startsWith(exp)) ||
      (full.length >= 7 && exp.startsWith(full));
    if (!expMatches) {
      return {
        ok: false,
        reason: `independent expected SHA ${exp} does not match source ${full}`,
      };
    }
  }
  return { ok: true, sourceIdentity: full };
}

function walkReleaseFiles(
  dir: string,
  base: string,
): { relativePath: string; abs: string }[] {
  const out: { relativePath: string; abs: string }[] = [];
  if (!fs.existsSync(dir)) return out;
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const abs = path.join(dir, ent.name);
    if (ent.isSymbolicLink()) continue;
    if (ent.isDirectory()) {
      // Option B (TA013.3): node_modules is NOT part of the source/content
      // digest. Runtime dependencies are always reconstructed via
      // `npm ci --omit=dev` from package-lock.json under the pinned Node/npm
      // before check/replay/switch — never trust a pre-existing tree merely
      // because the directory exists. Skip .git similarly.
      if (ent.name === "node_modules" || ent.name === ".git") continue;
      out.push(...walkReleaseFiles(abs, base));
    } else if (ent.isFile()) {
      const rel = path.relative(base, abs).split(path.sep).join("/");
      if (rel === ".lewo-release-manifest.json") continue;
      out.push({ relativePath: rel, abs });
    }
  }
  return out;
}

export function computeReleaseContentDigests(
  releaseRoot: string,
): ReleaseContentDigest[] {
  const files = walkReleaseFiles(releaseRoot, releaseRoot).sort((a, b) =>
    a.relativePath < b.relativePath ? -1 : 1,
  );
  return files.map((f) => {
    const buf = fs.readFileSync(f.abs);
    return {
      relativePath: f.relativePath,
      sha256: createHash("sha256").update(buf).digest("hex"),
      bytes: buf.length,
    };
  });
}

export function contentDigestRootOf(
  digests: readonly ReleaseContentDigest[],
): string {
  const sorted = [...digests].sort((a, b) =>
    a.relativePath < b.relativePath ? -1 : 1,
  );
  return createHash("sha256")
    .update(
      `${JSON.stringify(
        sorted.map((d) => ({
          relativePath: d.relativePath,
          sha256: d.sha256,
          bytes: d.bytes,
        })),
      )}\n`,
    )
    .digest("hex");
}

export function buildReleaseManifest(input: {
  releaseSha: string;
  sourceIdentity: string;
  installedAtUtc: string;
  releaseRoot: string;
  successfullyDeployedAtUtc?: string;
  operationSequence?: number;
}): ReleaseManifestV1 {
  if (!/^[0-9a-f]{7,64}$/.test(input.releaseSha)) {
    throw new Error("invalid releaseSha");
  }
  const contentDigests = computeReleaseContentDigests(input.releaseRoot);
  return {
    schemaVersion: RELEASE_MANIFEST_SCHEMA_VERSION,
    releaseSha: input.releaseSha.toLowerCase(),
    sourceIdentity: input.sourceIdentity.toLowerCase(),
    installedAtUtc: input.installedAtUtc,
    ...(input.successfullyDeployedAtUtc
      ? { successfullyDeployedAtUtc: input.successfullyDeployedAtUtc }
      : {}),
    ...(input.operationSequence !== undefined
      ? { operationSequence: input.operationSequence }
      : {}),
    contentDigests,
    contentDigestRoot: contentDigestRootOf(contentDigests),
  };
}

export function writeReleaseManifest(
  releaseRoot: string,
  manifest: ReleaseManifestV1,
): string {
  const abs = path.join(releaseRoot, ".lewo-release-manifest.json");
  const tmp = `${abs}.tmp`;
  fs.writeFileSync(tmp, `${JSON.stringify(manifest, null, 2)}\n`, {
    mode: 0o644,
  });
  fs.renameSync(tmp, abs);
  return abs;
}

export function loadReleaseManifest(
  releaseRoot: string,
): { ok: true; manifest: ReleaseManifestV1 } | { ok: false; reason: string } {
  const abs = path.join(releaseRoot, ".lewo-release-manifest.json");
  if (!fs.existsSync(abs)) {
    return { ok: false, reason: "release manifest absent" };
  }
  let raw: unknown;
  try {
    raw = JSON.parse(fs.readFileSync(abs, "utf8"));
  } catch {
    return { ok: false, reason: "release manifest JSON parse failed" };
  }
  return validateReleaseManifest(raw);
}

export function validateReleaseManifest(
  raw: unknown,
): { ok: true; manifest: ReleaseManifestV1 } | { ok: false; reason: string } {
  if (!raw || typeof raw !== "object") {
    return { ok: false, reason: "manifest not an object" };
  }
  const m = raw as Partial<ReleaseManifestV1>;
  if (m.schemaVersion !== RELEASE_MANIFEST_SCHEMA_VERSION) {
    return { ok: false, reason: "unsupported release manifest schemaVersion" };
  }
  if (typeof m.releaseSha !== "string" || !/^[0-9a-f]{7,64}$/.test(m.releaseSha)) {
    return { ok: false, reason: "invalid releaseSha" };
  }
  if (typeof m.sourceIdentity !== "string" || !/^[0-9a-f]{7,64}$/.test(m.sourceIdentity)) {
    return { ok: false, reason: "invalid sourceIdentity" };
  }
  if (typeof m.installedAtUtc !== "string" || !Number.isFinite(Date.parse(m.installedAtUtc))) {
    return { ok: false, reason: "invalid installedAtUtc" };
  }
  if (!Array.isArray(m.contentDigests)) {
    return { ok: false, reason: "contentDigests missing" };
  }
  if (typeof m.contentDigestRoot !== "string" || !/^[0-9a-f]{64}$/.test(m.contentDigestRoot)) {
    return { ok: false, reason: "invalid contentDigestRoot" };
  }
  const recomputed = contentDigestRootOf(m.contentDigests as ReleaseContentDigest[]);
  if (recomputed !== m.contentDigestRoot) {
    return { ok: false, reason: "contentDigestRoot mismatch" };
  }
  return { ok: true, manifest: m as ReleaseManifestV1 };
}

/**
 * Verify an existing immutable release against its mandatory manifest by
 * rehashing release contents (not merely hashing the manifest file).
 */
export function verifyExistingReleaseContents(input: {
  releaseRoot: string;
  expectedSha?: string;
}): { ok: true; manifest: ReleaseManifestV1 } | { ok: false; reason: string } {
  const loaded = loadReleaseManifest(input.releaseRoot);
  if (!loaded.ok) return loaded;
  if (input.expectedSha && loaded.manifest.releaseSha !== input.expectedSha.toLowerCase()) {
    return { ok: false, reason: "manifest releaseSha mismatch" };
  }
  const actual = computeReleaseContentDigests(input.releaseRoot);
  const actualRoot = contentDigestRootOf(actual);
  if (actualRoot !== loaded.manifest.contentDigestRoot) {
    return { ok: false, reason: "release content digest mismatch; refusing mutation" };
  }
  // Exact path set equality
  const expectedPaths = new Set(
    loaded.manifest.contentDigests.map((d) => d.relativePath),
  );
  const actualPaths = new Set(actual.map((d) => d.relativePath));
  if (expectedPaths.size !== actualPaths.size) {
    return { ok: false, reason: "release content path set mismatch" };
  }
  for (const p of expectedPaths) {
    if (!actualPaths.has(p)) {
      return { ok: false, reason: `missing release path ${p}` };
    }
  }
  const byPath = new Map(actual.map((d) => [d.relativePath, d]));
  for (const d of loaded.manifest.contentDigests) {
    const a = byPath.get(d.relativePath);
    if (!a || a.sha256 !== d.sha256 || a.bytes !== d.bytes) {
      return { ok: false, reason: `digest mismatch for ${d.relativePath}` };
    }
  }
  return { ok: true, manifest: loaded.manifest };
}

export type ReleaseReuseDecision =
  | { action: "reuse"; manifest: ReleaseManifestV1 }
  | { action: "fail"; reason: string };

/**
 * Compare staged source against an existing immutable release for reuse.
 *
 * Contract (explicit):
 * - Existing release MUST have a valid `.lewo-release-manifest.json` and
 *   re-verify against on-disk contents (excluding rebuildable `node_modules`).
 * - Source MAY be a raw tree without a release manifest: compare source content
 *   digests (same exclusion rules) to the existing manifest root.
 * - Source MAY also carry a release manifest; then roots must match.
 * - Reuse never authorizes executing a pre-existing `node_modules` tree:
 *   deploy always reconstructs runtime deps via `npm ci --omit=dev`.
 */
export function decideReleaseReuse(input: {
  existingReleaseRoot: string;
  sourceRoot: string;
  candidateSha: string;
}): ReleaseReuseDecision {
  const existing = verifyExistingReleaseContents({
    releaseRoot: input.existingReleaseRoot,
    expectedSha: input.candidateSha,
  });
  if (!existing.ok) {
    return { action: "fail", reason: existing.reason };
  }
  const sourceManifestPath = path.join(input.sourceRoot, ".lewo-release-manifest.json");
  if (!fs.existsSync(sourceManifestPath)) {
    // Raw source without release manifest is deliberately supported.
    const sourceDigests = computeReleaseContentDigests(input.sourceRoot);
    const sourceRootDigest = contentDigestRootOf(sourceDigests);
    if (sourceRootDigest !== existing.manifest.contentDigestRoot) {
      return {
        action: "fail",
        reason: "source content digest mismatch vs existing immutable release",
      };
    }
    return { action: "reuse", manifest: existing.manifest };
  }
  const sourceLoaded = loadReleaseManifest(input.sourceRoot);
  if (!sourceLoaded.ok) {
    return { action: "fail", reason: `source manifest: ${sourceLoaded.reason}` };
  }
  if (
    sourceLoaded.manifest.contentDigestRoot !==
    existing.manifest.contentDigestRoot
  ) {
    return {
      action: "fail",
      reason: "source/existing release manifest contentDigestRoot mismatch",
    };
  }
  return { action: "reuse", manifest: existing.manifest };
}

export interface ReleaseChronologyEntry {
  readonly sha: string;
  readonly installedAtUtc: string;
  readonly successfullyDeployedAtUtc?: string;
  readonly operationSequence?: number;
}

/**
 * Order releases by trusted deployment chronology (newest first).
 * Tie-break: operationSequence desc, then installedAtUtc desc, then sha asc.
 */
export function orderReleasesByChronology(
  entries: readonly ReleaseChronologyEntry[],
): string[] {
  const scored = [...entries].map((e) => {
    const deployed = e.successfullyDeployedAtUtc
      ? Date.parse(e.successfullyDeployedAtUtc)
      : Number.NaN;
    const installed = Date.parse(e.installedAtUtc);
    const seq = e.operationSequence ?? -1;
    return {
      sha: e.sha,
      deployedMs: Number.isFinite(deployed) ? deployed : -1,
      installedMs: Number.isFinite(installed) ? installed : -1,
      seq,
    };
  });
  scored.sort((a, b) => {
    if (a.deployedMs !== b.deployedMs) return b.deployedMs - a.deployedMs;
    if (a.seq !== b.seq) return b.seq - a.seq;
    if (a.installedMs !== b.installedMs) return b.installedMs - a.installedMs;
    return a.sha < b.sha ? -1 : a.sha > b.sha ? 1 : 0;
  });
  return scored.map((s) => s.sha);
}
