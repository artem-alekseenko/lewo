import fs from "node:fs";
import path from "node:path";
import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import { failBoundary } from "../storage/errors.js";
import { ensureDirContained, resolveContainedPath } from "../storage/safe-path.js";
import { hashToSafeFileStem } from "../storage/opaque-id.js";
import { runRootSegments } from "../storage/layout.js";
import { sha256HexDigest } from "../validate/hash.js";
import {
  assertSafeSymlinkTargetText,
  assertSymlinkTargetContained,
  parseGitArchiveTar,
  type ParsedTarEntry,
} from "./snapshot-observe.js";

export const REVIEWER_SUBJECT_INDEX_SCHEMA_VERSION =
  "reviewer-subject-index/1" as const;

export const PASSIVE_SUBJECT_OBJECT_ID_PATTERN = /^[0-9a-f]{64}$/;

const MAX_SUBJECT_ENTRIES = 50_000;
const MAX_ORIGINAL_PATH_CHARS = 4_096;
const VIRTUAL_SUBJECT_ROOT = "/lewo-reviewer-subject-virtual";

export type ReviewerSubjectEntryType = "file" | "dir" | "symlink";

export interface ReviewerSubjectIndexEntry {
  readonly originalPath: string;
  readonly entryType: ReviewerSubjectEntryType;
  readonly passiveObjectId: string | null;
  readonly contentDigest: string | null;
  readonly byteLength: number | null;
  readonly gitMode: string;
  readonly symlinkTarget: string | null;
}

export interface ReviewerSubjectIndex {
  readonly schemaVersion: typeof REVIEWER_SUBJECT_INDEX_SCHEMA_VERSION;
  readonly entries: readonly ReviewerSubjectIndexEntry[];
}

export interface VerifiedEvidenceItem {
  binding: ArtifactBinding;
  bytes: Uint8Array;
}

export interface ReviewerEvidenceManifestItem {
  order: number;
  /** Staging path relative to evidence/ (trusted-generated, never from ArtifactRef). */
  relativePath: string;
  ref: string;
  digest: string;
}

export interface ReviewerEvidenceManifest {
  schemaVersion: "reviewer-evidence-manifest/1";
  items: ReviewerEvidenceManifestItem[];
}

export interface TrustedReviewerView {
  /** Wrapper root containing subject-index.json + subject-data/ + evidence/. */
  viewRootAbs: string;
  subjectIndexAbs: string;
  subjectDataAbs: string;
  evidenceDirAbs: string;
  evidenceManifestAbs: string;
  manifest: ReviewerEvidenceManifest;
  subjectIndex: ReviewerSubjectIndex;
}

/**
 * After all evidence/snapshot checks pass, materialize a fresh sealed reviewer
 * input view. Product snapshot pathnames never become Cursor workspace paths.
 * Git-faithful tree/revision verification remains against the original archive,
 * not this passive projection.
 */
export function materializeTrustedReviewerView(input: {
  storageRoot: string;
  executionScopeKey: ExecutionScopeKey;
  renderAttempt: number;
  archiveBytes: Uint8Array;
  verifiedEvidence: readonly VerifiedEvidenceItem[];
  /** Paths from the implementation report, used only to order existing index entries. */
  focusPaths?: readonly string[];
}): TrustedReviewerView {
  const viewsParent = ensureDirContained(input.storageRoot, [
    ...runRootSegments(input.executionScopeKey),
    "reviewer-views",
  ]);

  // Fresh exclusive directory per physical render attempt.
  let viewRootAbs: string;
  try {
    viewRootAbs = fs.mkdtempSync(
      path.join(viewsParent, `render-${input.renderAttempt}-`),
    );
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer view directory create failed",
    );
  }
  fs.chmodSync(viewRootAbs, 0o700);

  const subjectDataAbs = path.join(viewRootAbs, "subject-data");
  const evidenceDirAbs = path.join(viewRootAbs, "evidence");
  fs.mkdirSync(subjectDataAbs, { mode: 0o700 });
  fs.mkdirSync(evidenceDirAbs, { mode: 0o700 });

  const subjectIndex = materializePassiveSubjectProjection({
    archiveBytes: input.archiveBytes,
    subjectDataAbs,
    focusPaths: input.focusPaths ?? [],
  });
  const subjectIndexAbs = path.join(viewRootAbs, "subject-index.json");
  writeExclusiveReadonlyFile(
    subjectIndexAbs,
    canonicalizeReviewerSubjectIndex(subjectIndex),
    "reviewer subject index write failed",
  );

  const manifestItems: ReviewerEvidenceManifestItem[] = [];
  for (let i = 0; i < input.verifiedEvidence.length; i += 1) {
    const item = input.verifiedEvidence[i]!;
    const orderPrefix = String(i).padStart(3, "0");
    // Opaque staging name from digest — never from ArtifactRef text.
    const opaque = hashToSafeFileStem(item.binding.digest);
    const extension = isUtf8EvidenceText(item.bytes) ? "txt" : "bin";
    const relativePath = `${orderPrefix}-${opaque}.${extension}`;
    const stagingAbs = path.join(evidenceDirAbs, relativePath);
    if (!stagingAbs.startsWith(`${evidenceDirAbs}${path.sep}`)) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer evidence staging path escaped evidence directory",
      );
    }
    writeExclusiveReadonlyBytes(
      stagingAbs,
      item.bytes,
      "reviewer evidence staging write failed",
    );
    manifestItems.push({
      order: i,
      relativePath,
      ref: item.binding.ref,
      digest: item.binding.digest,
    });
  }

  const manifest: ReviewerEvidenceManifest = {
    schemaVersion: "reviewer-evidence-manifest/1",
    items: manifestItems,
  };
  const evidenceManifestAbs = path.join(evidenceDirAbs, "manifest.json");
  writeExclusiveReadonlyFile(
    evidenceManifestAbs,
    `${JSON.stringify(manifest, null, 2)}\n`,
    "reviewer evidence manifest write failed",
  );

  try {
    fs.chmodSync(subjectDataAbs, 0o550);
    fs.chmodSync(evidenceDirAbs, 0o550);
    fs.chmodSync(viewRootAbs, 0o550);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer view seal failed",
    );
  }

  resolveContainedPath(
    input.storageRoot,
    path.relative(input.storageRoot, viewRootAbs).split(path.sep),
  );

  assertPassiveReviewerViewInvariant(viewRootAbs);

  return {
    viewRootAbs,
    subjectIndexAbs,
    subjectDataAbs,
    evidenceDirAbs,
    evidenceManifestAbs,
    manifest,
    subjectIndex,
  };
}

export function canonicalizeReviewerSubjectIndex(
  index: ReviewerSubjectIndex,
): string {
  // One entry per line lets file readers page through a large index without
  // truncating the JSON object for any individual repository path.
  const rows = index.entries.map((entry) =>
    JSON.stringify({
      originalPath: entry.originalPath,
      entryType: entry.entryType,
      passiveObjectId: entry.passiveObjectId,
      contentDigest: entry.contentDigest,
      byteLength: entry.byteLength,
      gitMode: entry.gitMode,
      symlinkTarget: entry.symlinkTarget,
    }),
  );
  return [
    "{",
    `"schemaVersion":${JSON.stringify(index.schemaVersion)},`,
    '"entries":[',
    rows.join(",\n"),
    "]",
    "}",
    "",
  ].join("\n");
}

function isUtf8EvidenceText(bytes: Uint8Array): boolean {
  try {
    const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    // Apart from whitespace, control characters identify non-text evidence.
    return !/[\u0000-\u0008\u000e-\u001f\u007f]/u.test(text);
  } catch {
    return false;
  }
}

export function derivePassiveSubjectObjectId(originalPath: string): string {
  return hashToSafeFileStem(`reviewer-passive-subject/1:${originalPath}`);
}

export function readPassiveSubjectBytes(
  viewRootAbs: string,
  originalPath: string,
): Uint8Array {
  const index = decodeReviewerSubjectIndex(
    fs.readFileSync(path.join(viewRootAbs, "subject-index.json"), "utf8"),
  );
  const entry = index.entries.find((item) => item.originalPath === originalPath);
  if (entry === undefined || entry.passiveObjectId === null) {
    failBoundary(
      "orchestration_invariant_failed",
      "passive subject original path is not present in the trusted index",
    );
  }
  const objectAbs = path.join(viewRootAbs, "subject-data", entry.passiveObjectId);
  return fs.readFileSync(objectAbs);
}

export function decodeReviewerSubjectIndex(text: string): ReviewerSubjectIndex {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer subject index is not JSON",
    );
  }
  if (parsed === null || typeof parsed !== "object") {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer subject index is not an object",
    );
  }
  const rec = parsed as Record<string, unknown>;
  if (rec.schemaVersion !== REVIEWER_SUBJECT_INDEX_SCHEMA_VERSION) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer subject index schemaVersion is invalid",
    );
  }
  if (!Array.isArray(rec.entries)) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer subject index entries are invalid",
    );
  }
  const entries: ReviewerSubjectIndexEntry[] = [];
  for (const item of rec.entries) {
    if (item === null || typeof item !== "object") {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer subject index entry is invalid",
      );
    }
    const row = item as Record<string, unknown>;
    if (
      typeof row.originalPath !== "string" ||
      (row.entryType !== "file" &&
        row.entryType !== "dir" &&
        row.entryType !== "symlink") ||
      (row.passiveObjectId !== null && typeof row.passiveObjectId !== "string") ||
      (row.contentDigest !== null && typeof row.contentDigest !== "string") ||
      (row.byteLength !== null && typeof row.byteLength !== "number") ||
      typeof row.gitMode !== "string" ||
      (row.symlinkTarget !== null && typeof row.symlinkTarget !== "string")
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer subject index entry fields are invalid",
      );
    }
    entries.push({
      originalPath: row.originalPath,
      entryType: row.entryType,
      passiveObjectId: row.passiveObjectId,
      contentDigest: row.contentDigest,
      byteLength: row.byteLength,
      gitMode: row.gitMode,
      symlinkTarget: row.symlinkTarget,
    });
  }
  return {
    schemaVersion: REVIEWER_SUBJECT_INDEX_SCHEMA_VERSION,
    entries,
  };
}

/**
 * Fail closed if the finished reviewer view could expose any product-controlled
 * Cursor auto-discovery pathname. This is independent of Cursor adding a new
 * nested rule type later: product bytes never choose a workspace path.
 */
export function assertPassiveReviewerViewInvariant(viewRootAbs: string): void {
  if (!path.isAbsolute(viewRootAbs) || viewRootAbs.includes("\0")) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer view root is invalid",
    );
  }
  let rootSt: fs.Stats;
  try {
    rootSt = fs.lstatSync(viewRootAbs);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer view root is not present",
    );
  }
  if (!rootSt.isDirectory() || rootSt.isSymbolicLink()) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer view root must be a directory",
    );
  }
  const rootNames = fs.readdirSync(viewRootAbs).sort();
  if (
    rootNames.length !== 3 ||
    rootNames[0] !== "evidence" ||
    rootNames[1] !== "subject-data" ||
    rootNames[2] !== "subject-index.json"
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer view root contains unexpected entries",
    );
  }
  assertRegularReadonlyFile(path.join(viewRootAbs, "subject-index.json"));
  const subjectDataAbs = path.join(viewRootAbs, "subject-data");
  const evidenceAbs = path.join(viewRootAbs, "evidence");
  assertDirectoryNotSymlink(subjectDataAbs);
  assertDirectoryNotSymlink(evidenceAbs);
  for (const name of fs.readdirSync(subjectDataAbs)) {
    if (!PASSIVE_SUBJECT_OBJECT_ID_PATTERN.test(name)) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer subject-data contains a non-opaque name",
      );
    }
    assertRegularReadonlyFile(path.join(subjectDataAbs, name));
  }
  for (const name of fs.readdirSync(evidenceAbs)) {
    if (name === "manifest.json") {
      assertRegularReadonlyFile(path.join(evidenceAbs, name));
      continue;
    }
    if (!/^[0-9]{3}-[0-9a-f]{64}\.(?:txt|bin)$/.test(name)) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer evidence directory contains a non-opaque name",
      );
    }
    assertRegularReadonlyFile(path.join(evidenceAbs, name));
  }
  walkRejectCursorDiscoveryNames(viewRootAbs);
}

function materializePassiveSubjectProjection(input: {
  archiveBytes: Uint8Array;
  subjectDataAbs: string;
  focusPaths: readonly string[];
}): ReviewerSubjectIndex {
  const entries = parseGitArchiveTar(input.archiveBytes);
  if (entries.length > MAX_SUBJECT_ENTRIES) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer subject archive exceeds bounded entry count",
    );
  }
  const byOriginal = new Map<string, ReviewerSubjectIndexEntry>();
  const byObjectId = new Map<string, string>();
  const indexEntries: ReviewerSubjectIndexEntry[] = [];

  for (const entry of entries) {
    const originalPath = assertSafeOriginalPath(entry.relPath);
    if (byOriginal.has(originalPath)) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer subject archive path collision",
      );
    }
    const mapped = mapArchiveEntryToPassiveObject({
      entry,
      originalPath,
      subjectDataAbs: input.subjectDataAbs,
      byObjectId,
    });
    byOriginal.set(originalPath, mapped);
    indexEntries.push(mapped);
  }

  const focusPaths = new Set(input.focusPaths);
  indexEntries.sort((a, b) => {
    const focusOrder = Number(focusPaths.has(b.originalPath)) -
      Number(focusPaths.has(a.originalPath));
    if (focusOrder !== 0) return focusOrder;
    if (a.originalPath < b.originalPath) return -1;
    if (a.originalPath > b.originalPath) return 1;
    return 0;
  });
  return {
    schemaVersion: REVIEWER_SUBJECT_INDEX_SCHEMA_VERSION,
    entries: indexEntries,
  };
}

function mapArchiveEntryToPassiveObject(input: {
  entry: ParsedTarEntry;
  originalPath: string;
  subjectDataAbs: string;
  byObjectId: Map<string, string>;
}): ReviewerSubjectIndexEntry {
  if (input.entry.kind === "dir") {
    return {
      originalPath: input.originalPath,
      entryType: "dir",
      passiveObjectId: null,
      contentDigest: null,
      byteLength: null,
      gitMode: "040000",
      symlinkTarget: null,
    };
  }

  if (input.entry.kind === "symlink") {
    const target = new TextDecoder().decode(input.entry.content);
    assertSafePassiveSymlink(input.originalPath, target);
    const objectId = writePassiveObject({
      originalPath: input.originalPath,
      bytes: input.entry.content,
      subjectDataAbs: input.subjectDataAbs,
      byObjectId: input.byObjectId,
    });
    return {
      originalPath: input.originalPath,
      entryType: "symlink",
      passiveObjectId: objectId,
      contentDigest: sha256HexDigest(input.entry.content),
      byteLength: input.entry.content.byteLength,
      gitMode: "120000",
      symlinkTarget: target,
    };
  }

  const objectId = writePassiveObject({
    originalPath: input.originalPath,
    bytes: input.entry.content,
    subjectDataAbs: input.subjectDataAbs,
    byObjectId: input.byObjectId,
  });
  const gitMode = input.entry.gitMode === 0o100755 ? "100755" : "100644";
  return {
    originalPath: input.originalPath,
    entryType: "file",
    passiveObjectId: objectId,
    contentDigest: sha256HexDigest(input.entry.content),
    byteLength: input.entry.content.byteLength,
    gitMode,
    symlinkTarget: null,
  };
}

function writePassiveObject(input: {
  originalPath: string;
  bytes: Uint8Array;
  subjectDataAbs: string;
  byObjectId: Map<string, string>;
}): string {
  const objectId = derivePassiveSubjectObjectId(input.originalPath);
  if (!PASSIVE_SUBJECT_OBJECT_ID_PATTERN.test(objectId)) {
    failBoundary(
      "orchestration_invariant_failed",
      "passive subject object id is not opaque",
    );
  }
  const existing = input.byObjectId.get(objectId);
  if (existing !== undefined && existing !== input.originalPath) {
    failBoundary(
      "orchestration_invariant_failed",
      "passive subject object id collision",
    );
  }
  input.byObjectId.set(objectId, input.originalPath);
  const objectAbs = path.join(input.subjectDataAbs, objectId);
  if (!objectAbs.startsWith(`${input.subjectDataAbs}${path.sep}`)) {
    failBoundary(
      "orchestration_invariant_failed",
      "passive subject object escaped subject-data",
    );
  }
  writeExclusiveReadonlyBytes(
    objectAbs,
    input.bytes,
    "passive subject object write failed",
  );
  return objectId;
}

function assertSafeOriginalPath(relPath: string): string {
  if (
    relPath.length === 0 ||
    relPath.length > MAX_ORIGINAL_PATH_CHARS ||
    relPath.includes("\0") ||
    relPath.startsWith("/") ||
    relPath.includes("\\") ||
    relPath.split("/").some((part) => part === "" || part === "." || part === "..")
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer subject original path rejected",
    );
  }
  return relPath;
}

function assertSafePassiveSymlink(originalPath: string, target: string): void {
  assertSafeSymlinkTargetText(target);
  const linkAbs = path.join(VIRTUAL_SUBJECT_ROOT, originalPath);
  assertSymlinkTargetContained(linkAbs, target, VIRTUAL_SUBJECT_ROOT);
  const resolved = path.resolve(path.dirname(linkAbs), target);
  if (resolved === VIRTUAL_SUBJECT_ROOT) {
    failBoundary(
      "orchestration_invariant_failed",
      "snapshot archive symlink to subject root rejected",
    );
  }
}

function writeExclusiveReadonlyFile(
  abs: string,
  contents: string,
  errorLabel: string,
): void {
  writeExclusiveReadonlyBytes(
    abs,
    new TextEncoder().encode(contents),
    errorLabel,
  );
}

function writeExclusiveReadonlyBytes(
  abs: string,
  bytes: Uint8Array,
  errorLabel: string,
): void {
  try {
    const fd = fs.openSync(
      abs,
      fs.constants.O_WRONLY |
        fs.constants.O_CREAT |
        fs.constants.O_EXCL |
        fs.constants.O_NOFOLLOW,
      0o440,
    );
    try {
      fs.writeFileSync(fd, bytes);
      fs.fchmodSync(fd, 0o440);
    } finally {
      fs.closeSync(fd);
    }
  } catch {
    failBoundary("orchestration_invariant_failed", errorLabel);
  }
}

function assertDirectoryNotSymlink(abs: string): void {
  let st: fs.Stats;
  try {
    st = fs.lstatSync(abs);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer view directory is missing",
    );
  }
  if (st.isSymbolicLink() || !st.isDirectory()) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer view directory must not be a symlink",
    );
  }
}

function assertRegularReadonlyFile(abs: string): void {
  let st: fs.Stats;
  try {
    st = fs.lstatSync(abs);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer view file is missing",
    );
  }
  if (st.isSymbolicLink() || !st.isFile()) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer view must not contain symlinks or special files",
    );
  }
}

const FORBIDDEN_BASENAMES = new Set([
  "agents.md",
  "claude.md",
  "mcp.json",
  "cli.json",
  "cli-config.json",
  "skill.md",
]);

const FORBIDDEN_DIRNAMES = new Set([
  ".cursor",
  ".agents",
  ".claude",
  ".codex",
  "skills",
  "rules",
]);

function walkRejectCursorDiscoveryNames(rootAbs: string): void {
  const stack = [rootAbs];
  while (stack.length > 0) {
    const current = stack.pop()!;
    let st: fs.Stats;
    try {
      st = fs.lstatSync(current);
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer view became unreadable",
      );
    }
    if (st.isSymbolicLink()) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer view must not contain symlinks",
      );
    }
    const base = path.basename(current);
    const lower = base.toLowerCase();
    if (current !== rootAbs && FORBIDDEN_BASENAMES.has(lower)) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer view contains a Cursor auto-discovery name",
      );
    }
    if (st.isDirectory()) {
      if (current !== rootAbs && FORBIDDEN_DIRNAMES.has(lower)) {
        failBoundary(
          "orchestration_invariant_failed",
          "reviewer view contains a Cursor auto-discovery directory",
        );
      }
      for (const name of fs.readdirSync(current)) {
        stack.push(path.join(current, name));
      }
    }
  }
}
