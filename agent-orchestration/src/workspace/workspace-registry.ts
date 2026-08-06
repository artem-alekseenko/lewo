import type { ExecutionScopeKey, WorkspaceRef } from "../contracts/identifiers.js";
import {
  decodeExecutionScopeKey,
  decodeNormativeWorkspaceRef,
} from "../decode/artifacts.js";
import { assertExactKeys, assertObject, DecodeError } from "../decode/errors.js";
import { decodeTreeRevision } from "../decode/stages.js";
import { assertValidRepositoryKey } from "../pure/keys.js";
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

/** Legacy cleanup tombstone — cleanup-compatible; MUST NOT authorize TA012 commit. */
export interface WorkspaceCleanupTombstoneV1 {
  schemaVersion: "workspace-cleanup/1";
  workspaceRef: WorkspaceRef;
  executionScopeKey: ExecutionScopeKey;
  cleaned: true;
}

/**
 * Trusted cleanup tombstone with baseRevision + repositoryKey provenance
 * required for TA012 commit authorization.
 */
export interface WorkspaceCleanupTombstoneV2 {
  schemaVersion: "workspace-cleanup/2";
  workspaceRef: WorkspaceRef;
  executionScopeKey: ExecutionScopeKey;
  repositoryKey: string;
  baseRevision: string;
  cleaned: true;
}

export type WorkspaceCleanupTombstone =
  | WorkspaceCleanupTombstoneV1
  | WorkspaceCleanupTombstoneV2;

/**
 * Independently mountable workspace lifecycle roots (TA013.1).
 * Registry metadata, cleanup tombstones, and mutable worktrees are distinct.
 * Each field is required only for the operations that role performs.
 */
export interface WorkspaceRegistryCapabilities {
  registryRoot?: string;
  workspacesRoot?: string;
  cleanupRoot?: string;
}

/**
 * Trusted WorkspaceRef → worktree path resolver.
 * Arbitrary filesystem lookup from WorkspaceRef alone is forbidden.
 */
export class FilesystemWorkspaceRegistry {
  private readonly registryRoot: string | undefined;
  private readonly cleanupRoot: string | undefined;
  private readonly workspacesRoot: string | undefined;

  constructor(caps: WorkspaceRegistryCapabilities) {
    this.registryRoot = caps.registryRoot;
    this.cleanupRoot = caps.cleanupRoot;
    this.workspacesRoot = caps.workspacesRoot;
  }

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
    ensureRunNamespace(this.requireRegistryRoot(), scope);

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
      rootAbs: this.requireRegistryRoot(),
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
    const pathLookup = lookupContainedPath(this.requireRegistryRoot(), [
      ...runRootSegments(scope),
      "workspace-registry",
      `${fileStem}.json`,
    ]);
    if (pathLookup.kind === "missing") {
      return { kind: "missing" };
    }

    const bytes = readExactFileBytes(pathLookup.value, this.requireRegistryRoot());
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
      workspacesRoot: this.requireWorkspacesRoot(),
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
    return resolveContainedPath(this.requireWorkspacesRoot(), [
      ...runRootSegments(record.executionScopeKey),
      ...record.relativeWorktreeSegments,
    ]);
  }

  /**
   * Persist v2 cleanup tombstone (with trusted baseRevision + repositoryKey)
   * then remove registry entry. Crash/retry remains fail-closed and idempotent.
   *
   * `repositoryKey` MUST come from configured repository authority.
   * `baseRevision` MUST come from the existing WorkspaceRegistryRecord.
   */
  clearAndTombstone(input: {
    workspaceRef: WorkspaceRef;
    executionScopeKey: ExecutionScopeKey;
    repositoryKey: string;
  }): void {
    const scope = decodeExecutionScopeKey(input.executionScopeKey);
    const workspaceRef = decodeNormativeWorkspaceRef(input.workspaceRef);
    assertSafePathSegment(workspaceRef.id, "WorkspaceRef.id");
    try {
      assertValidRepositoryKey(input.repositoryKey);
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        "cleanup tombstone repositoryKey invalid",
      );
    }
    ensureRunNamespace(this.requireCleanupRoot(), scope);
    ensureRunNamespace(this.requireRegistryRoot(), scope);

    const recordLookup = this.lookupRecord({ workspaceRef, executionScopeKey: scope });
    if (recordLookup.kind === "missing") {
      const existing = this.lookupCleanupTombstone({
        workspaceRef,
        executionScopeKey: scope,
      });
      if (existing.kind === "found") {
        return;
      }
      failBoundary(
        "orchestration_invariant_failed",
        "workspace registry missing for cleanup tombstone",
      );
    }

    const record = recordLookup.value;
    const tombstone: WorkspaceCleanupTombstoneV2 = {
      schemaVersion: "workspace-cleanup/2",
      workspaceRef,
      executionScopeKey: scope,
      repositoryKey: input.repositoryKey,
      baseRevision: record.baseRevision,
      cleaned: true,
    };
    const fileStem = hashToSafeFileStem(workspaceRef.id);
    atomicPublishBytes({
      rootAbs: this.requireCleanupRoot(),
      relativeSegments: [
        ...runRootSegments(scope),
        "workspace-cleanup",
        `${fileStem}.json`,
      ],
      bytes: new TextEncoder().encode(`${JSON.stringify({
        schemaVersion: tombstone.schemaVersion,
        workspaceRef: { id: workspaceRef.id },
        executionScopeKey: scope,
        repositoryKey: tombstone.repositoryKey,
        baseRevision: tombstone.baseRevision,
        cleaned: true,
      })}\n`),
      mode: 0o440,
    });

    const regLookup = lookupContainedPath(this.requireRegistryRoot(), [
      ...runRootSegments(scope),
      "workspace-registry",
      `${fileStem}.json`,
    ]);
    if (regLookup.kind === "found") {
      const bytes = readExactFileBytes(regLookup.value, this.requireRegistryRoot());
      const remaining = decodeRegistryRecord(bytes);
      if (
        remaining.workspaceRef.id !== workspaceRef.id ||
        remaining.executionScopeKey !== scope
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
    const pathLookup = lookupContainedPath(this.requireCleanupRoot(), [
      ...runRootSegments(scope),
      "workspace-cleanup",
      `${fileStem}.json`,
    ]);
    if (pathLookup.kind === "missing") {
      return { kind: "missing" };
    }
    const bytes = readExactFileBytes(pathLookup.value, this.requireCleanupRoot());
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

  private requireCleanupRoot(): string {
    if (this.cleanupRoot === undefined) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace cleanup capability root not configured for this role",
      );
    }
    return this.cleanupRoot;
  }

  private requireRegistryRoot(): string {
    if (this.registryRoot === undefined) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspace registry capability root not configured for this role",
      );
    }
    return this.registryRoot;
  }

  private requireWorkspacesRoot(): string {
    if (this.workspacesRoot === undefined) {
      failBoundary(
        "orchestration_invariant_failed",
        "workspaces capability root not configured for this role",
      );
    }
    return this.workspacesRoot;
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
  if (parsed.schemaVersion === "workspace-cleanup/1") {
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
    if (parsed.cleaned !== true) {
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

  if (parsed.schemaVersion === "workspace-cleanup/2") {
    try {
      assertExactKeys(
        parsed,
        [
          "schemaVersion",
          "workspaceRef",
          "executionScopeKey",
          "repositoryKey",
          "baseRevision",
          "cleaned",
        ],
        "WorkspaceCleanupTombstone",
      );
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        "corrupt workspace cleanup tombstone",
      );
    }
    if (parsed.cleaned !== true || typeof parsed.repositoryKey !== "string") {
      failBoundary(
        "orchestration_invariant_failed",
        "corrupt workspace cleanup tombstone",
      );
    }
    try {
      assertValidRepositoryKey(parsed.repositoryKey);
      return {
        schemaVersion: "workspace-cleanup/2",
        workspaceRef: decodeNormativeWorkspaceRef(parsed.workspaceRef),
        executionScopeKey: decodeExecutionScopeKey(parsed.executionScopeKey),
        repositoryKey: parsed.repositoryKey,
        baseRevision: decodeBaseRevisionSha(parsed.baseRevision),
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

  failBoundary(
    "orchestration_invariant_failed",
    "corrupt workspace cleanup tombstone",
  );
}
