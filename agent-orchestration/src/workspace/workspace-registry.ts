import type { ExecutionScopeKey, WorkspaceRef } from "../contracts/identifiers.js";
import {
  decodeExecutionScopeKey,
  decodeNormativeWorkspaceRef,
} from "../decode/artifacts.js";
import { assertExactKeys, assertObject, DecodeError } from "../decode/errors.js";
import { decodeTreeRevision } from "../decode/stages.js";
import { atomicPublishBytes, readExactFileBytes } from "../storage/atomic-file.js";
import {
  failBoundary,
  type LookupResult,
} from "../storage/errors.js";
import { ensureRunNamespace, runRootSegments } from "../storage/layout.js";
import { hashToSafeFileStem } from "../storage/opaque-id.js";
import {
  assertSafePathSegment,
  lookupContainedPath,
  resolveContainedPath,
} from "../storage/safe-path.js";
import fs from "node:fs";
import {
  DETERMINISTIC_WORKTREE_SEGMENTS,
  lookupOwnedWorkspacePath,
} from "./owned-workspace-path.js";

export { DETERMINISTIC_WORKTREE_SEGMENTS };

export interface WorkspaceRegistryRecord {
  schemaVersion: "workspace-registry/1";
  workspaceRef: WorkspaceRef;
  executionScopeKey: ExecutionScopeKey;
  /** Path relative to the run root (never a caller-controlled absolute path). */
  relativeWorktreeSegments: readonly string[];
  baseRevision: string;
}

export interface WorkspaceCleanupTombstone {
  schemaVersion: "workspace-cleanup/1";
  workspaceRef: WorkspaceRef;
  executionScopeKey: ExecutionScopeKey;
  cleaned: true;
}

/**
 * Trusted WorkspaceRef → worktree path resolver.
 * Arbitrary filesystem lookup from WorkspaceRef alone is forbidden.
 */
export class FilesystemWorkspaceRegistry {
  constructor(private readonly storageRoot: string) {}

  persist(input: {
    workspaceRef: WorkspaceRef;
    executionScopeKey: ExecutionScopeKey;
    relativeWorktreeSegments: readonly string[];
    baseRevision: string;
  }): void {
    const scope = decodeExecutionScopeKey(input.executionScopeKey);
    const workspaceRef = decodeNormativeWorkspaceRef(input.workspaceRef);
    assertSafePathSegment(workspaceRef.id, "WorkspaceRef.id");
    assertDeterministicWorktreeSegments(input.relativeWorktreeSegments);
    const baseRevision = decodeBaseRevisionSha(input.baseRevision);
    for (const segment of input.relativeWorktreeSegments) {
      assertSafePathSegment(segment, "worktree segment");
    }
    ensureRunNamespace(this.storageRoot, scope);

    const record: WorkspaceRegistryRecord = {
      schemaVersion: "workspace-registry/1",
      workspaceRef,
      executionScopeKey: scope,
      relativeWorktreeSegments: [...input.relativeWorktreeSegments],
      baseRevision,
    };
    const bytes = new TextEncoder().encode(`${JSON.stringify({
      schemaVersion: record.schemaVersion,
      workspaceRef: { id: workspaceRef.id },
      executionScopeKey: scope,
      relativeWorktreeSegments: record.relativeWorktreeSegments,
      baseRevision,
    })}\n`);
    const fileStem = hashToSafeFileStem(workspaceRef.id);
    atomicPublishBytes({
      rootAbs: this.storageRoot,
      relativeSegments: [
        ...runRootSegments(scope),
        "workspace-registry",
        `${fileStem}.json`,
      ],
      bytes,
      mode: 0o440,
    });
  }

  /**
   * Narrow registry-file lookup (worktree presence not required).
   * True missing vs found. Corrupt/unsafe → fail closed.
   */
  lookupRecord(input: {
    workspaceRef: WorkspaceRef;
    executionScopeKey: ExecutionScopeKey;
  }): LookupResult<WorkspaceRegistryRecord> {
    const scope = decodeExecutionScopeKey(input.executionScopeKey);
    const workspaceRef = decodeNormativeWorkspaceRef(input.workspaceRef);
    assertSafePathSegment(workspaceRef.id, "WorkspaceRef.id");
    const fileStem = hashToSafeFileStem(workspaceRef.id);
    const pathLookup = lookupContainedPath(this.storageRoot, [
      ...runRootSegments(scope),
      "workspace-registry",
      `${fileStem}.json`,
    ]);
    if (pathLookup.kind === "missing") {
      return { kind: "missing" };
    }

    const bytes = readExactFileBytes(pathLookup.value, this.storageRoot);
    const record = decodeRegistryRecord(bytes);
    if (record.workspaceRef.id !== workspaceRef.id) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace registry identity mismatch",
      );
    }
    if (record.executionScopeKey !== scope) {
      failBoundary(
        "orchestration_invariant_failed",
        "foreign WorkspaceRef/scope rejected",
      );
    }
    return { kind: "found", value: record };
  }

  /**
   * Resolve registered workspace with live worktree path (must exist).
   * Applies ExecutionScopeKey filesystem isolation (no cross-scope symlink).
   */
  lookup(input: {
    workspaceRef: WorkspaceRef;
    executionScopeKey: ExecutionScopeKey;
  }): LookupResult<{ absPath: string; record: WorkspaceRegistryRecord }> {
    const recordLookup = this.lookupRecord(input);
    if (recordLookup.kind === "missing") {
      return { kind: "missing" };
    }
    const record = recordLookup.value;
    assertDeterministicWorktreeSegments(record.relativeWorktreeSegments);
    const worktreeLookup = lookupOwnedWorkspacePath({
      storageRoot: this.storageRoot,
      executionScopeKey: record.executionScopeKey,
    });
    if (worktreeLookup.kind === "missing") {
      failBoundary(
        "orchestration_invariant_failed",
        "registered workspace path unavailable",
      );
    }
    return {
      kind: "found",
      value: { absPath: worktreeLookup.value, record },
    };
  }

  resolve(input: {
    workspaceRef: WorkspaceRef;
    executionScopeKey: ExecutionScopeKey;
  }): { absPath: string; record: WorkspaceRegistryRecord } {
    const result = this.lookup(input);
    if (result.kind === "missing") {
      failBoundary(
        "orchestration_invariant_failed",
        "WorkspaceRef not registered in current ExecutionScopeKey",
      );
    }
    return result.value;
  }

  /**
   * Contained absolute worktree path for a registry record (may be absent).
   */
  worktreePathForRecord(record: WorkspaceRegistryRecord): string {
    return resolveContainedPath(this.storageRoot, [
      ...runRootSegments(record.executionScopeKey),
      ...record.relativeWorktreeSegments,
    ]);
  }

  /**
   * Persist cleanup tombstone then remove registry entry.
   * Tombstone proves this exact WorkspaceRef was legitimately cleaned.
   */
  clearAndTombstone(input: {
    workspaceRef: WorkspaceRef;
    executionScopeKey: ExecutionScopeKey;
  }): void {
    const scope = decodeExecutionScopeKey(input.executionScopeKey);
    const workspaceRef = decodeNormativeWorkspaceRef(input.workspaceRef);
    assertSafePathSegment(workspaceRef.id, "WorkspaceRef.id");
    ensureRunNamespace(this.storageRoot, scope);

    const tombstone: WorkspaceCleanupTombstone = {
      schemaVersion: "workspace-cleanup/1",
      workspaceRef,
      executionScopeKey: scope,
      cleaned: true,
    };
    const fileStem = hashToSafeFileStem(workspaceRef.id);
    atomicPublishBytes({
      rootAbs: this.storageRoot,
      relativeSegments: [
        ...runRootSegments(scope),
        "workspace-cleanup",
        `${fileStem}.json`,
      ],
      bytes: new TextEncoder().encode(`${JSON.stringify({
        schemaVersion: tombstone.schemaVersion,
        workspaceRef: { id: workspaceRef.id },
        executionScopeKey: scope,
        cleaned: true,
      })}\n`),
      mode: 0o440,
    });

    const regLookup = lookupContainedPath(this.storageRoot, [
      ...runRootSegments(scope),
      "workspace-registry",
      `${fileStem}.json`,
    ]);
    if (regLookup.kind === "found") {
      const bytes = readExactFileBytes(regLookup.value, this.storageRoot);
      const record = decodeRegistryRecord(bytes);
      if (
        record.workspaceRef.id !== workspaceRef.id ||
        record.executionScopeKey !== scope
      ) {
        failBoundary(
          "orchestration_invariant_failed",
          "workspace registry identity mismatch on clear",
        );
      }
      fs.unlinkSync(regLookup.value);
    }
  }

  lookupCleanupTombstone(input: {
    workspaceRef: WorkspaceRef;
    executionScopeKey: ExecutionScopeKey;
  }): LookupResult<WorkspaceCleanupTombstone> {
    const scope = decodeExecutionScopeKey(input.executionScopeKey);
    const workspaceRef = decodeNormativeWorkspaceRef(input.workspaceRef);
    assertSafePathSegment(workspaceRef.id, "WorkspaceRef.id");
    const fileStem = hashToSafeFileStem(workspaceRef.id);
    const pathLookup = lookupContainedPath(this.storageRoot, [
      ...runRootSegments(scope),
      "workspace-cleanup",
      `${fileStem}.json`,
    ]);
    if (pathLookup.kind === "missing") {
      return { kind: "missing" };
    }
    const bytes = readExactFileBytes(pathLookup.value, this.storageRoot);
    const tombstone = decodeCleanupTombstone(bytes);
    if (tombstone.workspaceRef.id !== workspaceRef.id) {
      failBoundary(
        "orchestration_invariant_failed",
        "cleanup tombstone identity mismatch",
      );
    }
    if (tombstone.executionScopeKey !== scope) {
      failBoundary(
        "orchestration_invariant_failed",
        "cleanup tombstone scope mismatch",
      );
    }
    return { kind: "found", value: tombstone };
  }
}

function assertDeterministicWorktreeSegments(
  segments: readonly string[],
): void {
  if (
    segments.length !== DETERMINISTIC_WORKTREE_SEGMENTS.length ||
    segments.some((s, i) => s !== DETERMINISTIC_WORKTREE_SEGMENTS[i])
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "workspace registry worktree slot mismatch",
    );
  }
}

function decodeBaseRevisionSha(value: unknown): string {
  // Full Git commit SHA grammar (same hex token family as TreeRevision).
  return decodeTreeRevision(value, "baseRevision");
}

function decodeRegistryRecord(bytes: Uint8Array): WorkspaceRegistryRecord {
  let parsed: unknown;
  try {
    parsed = JSON.parse(new TextDecoder().decode(bytes)) as unknown;
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "corrupt workspace registry record",
    );
  }
  assertObject(parsed, "WorkspaceRegistryRecord");
  try {
    assertExactKeys(
      parsed,
      [
        "schemaVersion",
        "workspaceRef",
        "executionScopeKey",
        "relativeWorktreeSegments",
        "baseRevision",
      ],
      "WorkspaceRegistryRecord",
    );
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "corrupt workspace registry record",
    );
  }
  if (parsed.schemaVersion !== "workspace-registry/1") {
    failBoundary(
      "orchestration_invariant_failed",
      "corrupt workspace registry record",
    );
  }
  if (!Array.isArray(parsed.relativeWorktreeSegments)) {
    failBoundary(
      "orchestration_invariant_failed",
      "corrupt workspace registry record",
    );
  }
  for (const segment of parsed.relativeWorktreeSegments) {
    if (typeof segment !== "string") {
      failBoundary(
        "orchestration_invariant_failed",
        "corrupt workspace registry record",
      );
    }
    assertSafePathSegment(segment, "worktree segment");
  }
  assertDeterministicWorktreeSegments(parsed.relativeWorktreeSegments as string[]);
  let baseRevision: string;
  try {
    baseRevision = decodeBaseRevisionSha(parsed.baseRevision);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "corrupt workspace registry record",
    );
  }
  try {
    return {
      schemaVersion: "workspace-registry/1",
      workspaceRef: decodeNormativeWorkspaceRef(parsed.workspaceRef),
      executionScopeKey: decodeExecutionScopeKey(parsed.executionScopeKey),
      relativeWorktreeSegments: parsed.relativeWorktreeSegments as string[],
      baseRevision,
    };
  } catch (error) {
    if (error instanceof DecodeError) {
      failBoundary(
        "orchestration_invariant_failed",
        "corrupt workspace registry record",
      );
    }
    throw error;
  }
}

function decodeCleanupTombstone(bytes: Uint8Array): WorkspaceCleanupTombstone {
  let parsed: unknown;
  try {
    parsed = JSON.parse(new TextDecoder().decode(bytes)) as unknown;
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "corrupt workspace cleanup tombstone",
    );
  }
  assertObject(parsed, "WorkspaceCleanupTombstone");
  try {
    assertExactKeys(
      parsed,
      ["schemaVersion", "workspaceRef", "executionScopeKey", "cleaned"],
      "WorkspaceCleanupTombstone",
    );
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "corrupt workspace cleanup tombstone",
    );
  }
  if (
    parsed.schemaVersion !== "workspace-cleanup/1" ||
    parsed.cleaned !== true
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "corrupt workspace cleanup tombstone",
    );
  }
  try {
    return {
      schemaVersion: "workspace-cleanup/1",
      workspaceRef: decodeNormativeWorkspaceRef(parsed.workspaceRef),
      executionScopeKey: decodeExecutionScopeKey(parsed.executionScopeKey),
      cleaned: true,
    };
  } catch (error) {
    if (error instanceof DecodeError) {
      failBoundary(
        "orchestration_invariant_failed",
        "corrupt workspace cleanup tombstone",
      );
    }
    throw error;
  }
}
