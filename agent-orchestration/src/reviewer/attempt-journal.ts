import type { ActivityInputDigest } from "../contracts/digests.js";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import { decodeActivityInputDigest } from "../decode/digests.js";
import { decodeExecutionScopeKey } from "../decode/artifacts.js";
import { assertExactKeys, assertObject, DecodeError } from "../decode/errors.js";
import { readExactFileBytes } from "../storage/atomic-file.js";
import { failBoundary, type LookupResult } from "../storage/errors.js";
import { ensureRunNamespace, runRootSegments } from "../storage/layout.js";
import { hashToSafeFileStem } from "../storage/opaque-id.js";
import {
  ensureDirContained,
  isInsideRoot,
  lookupContainedPath,
  resolveContainedPath,
} from "../storage/safe-path.js";
import fs from "node:fs";
import path from "node:path";

/**
 * Immutable physical-attempt claim. Status transitions are intentionally absent:
 * LocalIdempotencyStore remains authoritative for completed reuse; the claim
 * itself is the durable anti-duplicate spawn evidence.
 */
export interface ReviewerAttemptClaimRecord {
  schemaVersion: "reviewer-attempt-claim/1";
  idempotencyKey: string;
  executionScopeKey: ExecutionScopeKey;
  canonicalInputDigest: ActivityInputDigest;
  physicalAttemptStarted: true;
}

/** @deprecated Use {@link ReviewerAttemptClaimRecord}. */
export type ReviewerAttemptJournalRecord = ReviewerAttemptClaimRecord;

/**
 * A prior Worker claimed this exact reviewer invocation but did not publish an
 * idempotent result. This is an interrupted physical attempt, not evidence of
 * storage corruption. The Workflow may recover in a fresh execution scope;
 * the immutable claim still prevents a duplicate spawn in this scope.
 */
export class ReviewerAttemptInterruptedError extends Error {
  override readonly name = "ReviewerAttemptInterruptedError";
}

/**
 * Durable fail-closed spawn claim so Temporal Worker processes cannot silently
 * launch uncontrolled duplicate reviewer-model processes for one reviewer key.
 *
 * Acquisition is a single O_CREAT|O_EXCL create — never lookup→write.
 */
export class FilesystemReviewerAttemptJournal {
  constructor(private readonly storageRoot: string) {}

  lookup(input: {
    executionScopeKey: ExecutionScopeKey;
    idempotencyKey: string;
  }): LookupResult<ReviewerAttemptClaimRecord> {
    const scope = decodeExecutionScopeKey(input.executionScopeKey);
    const pathLookup = lookupContainedPath(
      this.storageRoot,
      claimRelativeSegments(scope, input.idempotencyKey),
    );
    if (pathLookup.kind === "missing") {
      return { kind: "missing" };
    }
    const bytes = readExactFileBytes(pathLookup.value, this.storageRoot);
    const record = decodeClaimRecord(bytes);
    if (record.idempotencyKey !== input.idempotencyKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer attempt claim key mismatch",
      );
    }
    if (record.executionScopeKey !== scope) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer attempt claim scope mismatch",
      );
    }
    return { kind: "found", value: record };
  }

  /**
   * Atomically claim permission to spawn for this reviewer attempt key.
   * Winner: exclusive create succeeds → may spawn.
   * Loser: EEXIST → fail closed before spawn (digest mismatch → invariant).
   */
  claimPhysicalAttempt(input: {
    executionScopeKey: ExecutionScopeKey;
    idempotencyKey: string;
    canonicalInputDigest: ActivityInputDigest;
  }): void {
    const scope = decodeExecutionScopeKey(input.executionScopeKey);
    ensureRunNamespace(this.storageRoot, scope);
    const relativeSegments = claimRelativeSegments(scope, input.idempotencyKey);
    const record: ReviewerAttemptClaimRecord = {
      schemaVersion: "reviewer-attempt-claim/1",
      idempotencyKey: input.idempotencyKey,
      executionScopeKey: scope,
      canonicalInputDigest: input.canonicalInputDigest,
      physicalAttemptStarted: true,
    };
    const bytes = new TextEncoder().encode(`${JSON.stringify(record)}\n`);
    const created = exclusiveCreateContainedFile({
      rootAbs: this.storageRoot,
      relativeSegments,
      bytes,
      mode: 0o440,
    });
    if (created.kind === "created") {
      return;
    }

    // Contending claim already exists — never replace. Compare digest.
    const existing = this.lookup(input);
    if (existing.kind === "missing") {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer attempt claim raced but final is unavailable",
      );
    }
    if (
      existing.value.canonicalInputDigest !== input.canonicalInputDigest
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer attempt claim exists with different canonical input",
      );
    }
    throw new ReviewerAttemptInterruptedError(
      "reviewer physical attempt already claimed; refusing duplicate reviewer spawn",
    );
  }

  /** @deprecated Use {@link claimPhysicalAttempt}. */
  beginPhysicalAttempt(input: {
    executionScopeKey: ExecutionScopeKey;
    idempotencyKey: string;
    canonicalInputDigest: ActivityInputDigest;
  }): void {
    this.claimPhysicalAttempt(input);
  }

  /**
   * Clear claim only when no reviewer-model process was started
   * (clean pre-spawn / spawn_error). Never clear after a physical spawn.
   */
  clearClaim(input: {
    executionScopeKey: ExecutionScopeKey;
    idempotencyKey: string;
  }): void {
    const scope = decodeExecutionScopeKey(input.executionScopeKey);
    const pathLookup = lookupContainedPath(
      this.storageRoot,
      claimRelativeSegments(scope, input.idempotencyKey),
    );
    if (pathLookup.kind === "missing") {
      return;
    }
    try {
      fs.unlinkSync(pathLookup.value);
    } catch (error) {
      const code =
        error !== null && typeof error === "object" && "code" in error
          ? String((error as { code: unknown }).code)
          : "";
      if (code === "ENOENT") {
        return;
      }
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer attempt claim clear failed",
      );
    }
  }

  /** @deprecated Use {@link clearClaim}. */
  clearIfInProgress(input: {
    executionScopeKey: ExecutionScopeKey;
    idempotencyKey: string;
  }): void {
    this.clearClaim(input);
  }
}

function claimRelativeSegments(
  scope: ExecutionScopeKey,
  idempotencyKey: string,
): readonly string[] {
  const fileStem = hashToSafeFileStem(idempotencyKey);
  return [
    ...runRootSegments(scope),
    "reviewer-attempts",
    `${fileStem}.json`,
  ];
}

/**
 * Single-syscall exclusive create under a contained storage path.
 * Never replaces an existing leaf (no unlink→publish).
 */
function exclusiveCreateContainedFile(input: {
  rootAbs: string;
  relativeSegments: readonly string[];
  bytes: Uint8Array;
  mode: number;
}): { kind: "created" } | { kind: "exists" } {
  if (input.relativeSegments.length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer attempt claim requires a file path",
    );
  }
  const dirSegments = input.relativeSegments.slice(0, -1);
  if (dirSegments.length > 0) {
    ensureDirContained(input.rootAbs, dirSegments);
  }

  const finalAbs = resolveContainedPath(input.rootAbs, input.relativeSegments);
  let rootReal: string;
  try {
    rootReal = fs.realpathSync(input.rootAbs);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "storage root unavailable",
    );
  }
  if (!isInsideRoot(finalAbs, rootReal)) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer attempt claim path escapes storage root",
    );
  }

  let fd: number | undefined;
  try {
    fd = fs.openSync(
      finalAbs,
      fs.constants.O_WRONLY |
        fs.constants.O_CREAT |
        fs.constants.O_EXCL |
        fs.constants.O_SYNC,
      input.mode,
    );
    writeAllSync(fd, input.bytes);
    fs.fchmodSync(fd, input.mode);
    fs.fsyncSync(fd);
    fs.closeSync(fd);
    fd = undefined;
    fsyncParentDir(path.dirname(finalAbs));
    return { kind: "created" };
  } catch (error) {
    if (fd !== undefined) {
      try {
        fs.closeSync(fd);
      } catch {
        // ignore
      }
      try {
        fs.unlinkSync(finalAbs);
      } catch {
        // ignore partial create cleanup
      }
    }
    const code =
      error !== null && typeof error === "object" && "code" in error
        ? String((error as { code: unknown }).code)
        : "";
    if (code === "EEXIST") {
      return { kind: "exists" };
    }
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer attempt claim create failed",
    );
  }
}

function writeAllSync(fd: number, bytes: Uint8Array): void {
  fs.writeFileSync(fd, bytes);
}

function fsyncParentDir(parentDir: string): void {
  let dirFd: number | undefined;
  try {
    dirFd = fs.openSync(parentDir, fs.constants.O_RDONLY);
    fs.fsyncSync(dirFd);
  } catch {
    // Best-effort durability after exclusive create.
  } finally {
    if (dirFd !== undefined) {
      try {
        fs.closeSync(dirFd);
      } catch {
        // ignore
      }
    }
  }
}

function decodeClaimRecord(bytes: Uint8Array): ReviewerAttemptClaimRecord {
  let parsed: unknown;
  try {
    parsed = JSON.parse(new TextDecoder().decode(bytes)) as unknown;
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "corrupt reviewer attempt claim",
    );
  }
  try {
    assertObject(parsed, "reviewerAttemptClaim");
    assertExactKeys(
      parsed,
      [
        "schemaVersion",
        "idempotencyKey",
        "executionScopeKey",
        "canonicalInputDigest",
        "physicalAttemptStarted",
      ],
      "reviewerAttemptClaim",
    );
    if (parsed.schemaVersion !== "reviewer-attempt-claim/1") {
      failBoundary(
        "orchestration_invariant_failed",
        "unsupported reviewer attempt claim schema",
      );
    }
    if (
      typeof parsed.idempotencyKey !== "string" ||
      parsed.idempotencyKey.length === 0
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "corrupt reviewer attempt claim",
      );
    }
    if (parsed.physicalAttemptStarted !== true) {
      failBoundary(
        "orchestration_invariant_failed",
        "corrupt reviewer attempt claim",
      );
    }
    return {
      schemaVersion: "reviewer-attempt-claim/1",
      idempotencyKey: parsed.idempotencyKey,
      executionScopeKey: decodeExecutionScopeKey(parsed.executionScopeKey),
      canonicalInputDigest: decodeActivityInputDigest(
        parsed.canonicalInputDigest,
      ),
      physicalAttemptStarted: true,
    };
  } catch (error) {
    if (error instanceof DecodeError) {
      failBoundary(
        "orchestration_invariant_failed",
        "corrupt reviewer attempt claim",
      );
    }
    throw error;
  }
}
