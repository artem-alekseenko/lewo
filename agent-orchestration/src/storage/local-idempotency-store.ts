import type { ActivityInputDigest } from "../contracts/digests.js";
import type { LocalIdempotencyRecord } from "../contracts/idempotency.js";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import { decodeActivityInputDigest } from "../decode/digests.js";
import { decodeExecutionScopeKey } from "../decode/artifacts.js";
import { evaluateLocalIdempotencyCacheHit } from "../pure/idempotency-guard.js";
import { atomicPublishBytes, readExactFileBytes } from "./atomic-file.js";
import { failBoundary, type LookupResult } from "./errors.js";
import { ensureRunNamespace, runRootSegments } from "./layout.js";
import { hashToSafeFileStem } from "./opaque-id.js";
import { lookupContainedPath } from "./safe-path.js";

interface PersistedIdempotencyEnvelope<Output> {
  keyVersion: "1";
  idempotencyKey: string;
  activityName: string;
  executionScopeKey: ExecutionScopeKey;
  canonicalInputDigest: ActivityInputDigest;
  output: Output;
}

/**
 * Filesystem LocalIdempotencyStore scoped by ExecutionScopeKey.
 * Filename is a hash of the full idempotency key (never the raw key).
 */
export class FilesystemLocalIdempotencyStore {
  constructor(private readonly storageRoot: string) {}

  /**
   * Lookup / commit helper:
   * - true missing → miss (caller should compute + commit)
   * - same digest → reuse output
   * - different digest → orchestration_invariant_failed
   * - corrupt / unsafe → orchestration_invariant_failed (never "miss")
   */
  beginOrReuse<Output>(input: {
    executionScopeKey: ExecutionScopeKey;
    idempotencyKey: string;
    activityName: string;
    canonicalInputDigest: ActivityInputDigest;
  }): { kind: "reuse"; output: Output } | { kind: "miss" } {
    this.assertKeyScoped(input.executionScopeKey, input.idempotencyKey);
    const existing = this.lookupEnvelope<Output>(
      input.executionScopeKey,
      input.idempotencyKey,
    );
    if (existing.kind === "missing") {
      return { kind: "miss" };
    }
    const envelope = existing.value;
    if (envelope.idempotencyKey !== input.idempotencyKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "idempotency key hash collision",
      );
    }
    if (envelope.executionScopeKey !== input.executionScopeKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "idempotency record scope mismatch",
      );
    }
    if (envelope.activityName !== input.activityName) {
      failBoundary(
        "orchestration_invariant_failed",
        "idempotency record activity mismatch",
      );
    }
    const record: LocalIdempotencyRecord<Output> = {
      keyVersion: "1",
      activityName: envelope.activityName,
      executionScopeKey: envelope.executionScopeKey,
      canonicalInputDigest: envelope.canonicalInputDigest,
      output: envelope.output,
    };
    const decision = evaluateLocalIdempotencyCacheHit({
      record,
      currentCanonicalInputDigest: input.canonicalInputDigest,
    });
    if (decision.kind === "reuse") {
      return { kind: "reuse", output: decision.output };
    }
    failBoundary("orchestration_invariant_failed", decision.reason);
  }

  commit<Output>(input: {
    executionScopeKey: ExecutionScopeKey;
    idempotencyKey: string;
    activityName: string;
    canonicalInputDigest: ActivityInputDigest;
    output: Output;
  }): Output {
    this.assertKeyScoped(input.executionScopeKey, input.idempotencyKey);
    ensureRunNamespace(this.storageRoot, input.executionScopeKey);

    // Re-check before publish (crash/retry safety).
    const again = this.beginOrReuse<Output>({
      executionScopeKey: input.executionScopeKey,
      idempotencyKey: input.idempotencyKey,
      activityName: input.activityName,
      canonicalInputDigest: input.canonicalInputDigest,
    });
    if (again.kind === "reuse") {
      return again.output;
    }

    const envelope: PersistedIdempotencyEnvelope<Output> = {
      keyVersion: "1",
      idempotencyKey: input.idempotencyKey,
      activityName: input.activityName,
      executionScopeKey: input.executionScopeKey,
      canonicalInputDigest: input.canonicalInputDigest,
      output: input.output,
    };
    const bytes = new TextEncoder().encode(`${JSON.stringify(envelope)}\n`);
    const fileStem = hashToSafeFileStem(input.idempotencyKey);
    atomicPublishBytes({
      rootAbs: this.storageRoot,
      relativeSegments: [
        ...runRootSegments(input.executionScopeKey),
        "idempotency",
        `${fileStem}.json`,
      ],
      bytes,
      mode: 0o440,
    });
    return input.output;
  }

  /**
   * Freeze canonical input identity for this Activity key before irreversible
   * side effects (commit authority binding).
   *
   * - first bind → durable record
   * - same key + same digest → idempotent reuse (retry-safe)
   * - same key + different digest → orchestration_invariant_failed
   *
   * Completed LocalIdempotencyRecord still governs output reuse; this binding
   * freezes semantic identity across crash windows before a successful commit.
   */
  bindCanonicalAuthority(input: {
    executionScopeKey: ExecutionScopeKey;
    idempotencyKey: string;
    activityName: string;
    canonicalInputDigest: ActivityInputDigest;
  }): void {
    this.assertKeyScoped(input.executionScopeKey, input.idempotencyKey);
    ensureRunNamespace(this.storageRoot, input.executionScopeKey);

    const envelope = {
      schemaVersion: "local-idempotency-authority-binding/1" as const,
      idempotencyKey: input.idempotencyKey,
      activityName: input.activityName,
      executionScopeKey: input.executionScopeKey,
      canonicalInputDigest: input.canonicalInputDigest,
    };
    const fileStem = hashToSafeFileStem(input.idempotencyKey);
    atomicPublishBytes({
      rootAbs: this.storageRoot,
      relativeSegments: [
        ...runRootSegments(input.executionScopeKey),
        "idempotency",
        `${fileStem}.authority.json`,
      ],
      bytes: new TextEncoder().encode(`${JSON.stringify(envelope)}\n`),
      mode: 0o440,
    });
  }

  private lookupEnvelope<Output>(
    scope: ExecutionScopeKey,
    idempotencyKey: string,
  ): LookupResult<PersistedIdempotencyEnvelope<Output>> {
    const fileStem = hashToSafeFileStem(idempotencyKey);
    const relativeSegments = [
      ...runRootSegments(scope),
      "idempotency",
      `${fileStem}.json`,
    ];
    const pathLookup = lookupContainedPath(this.storageRoot, relativeSegments);
    if (pathLookup.kind === "missing") {
      return { kind: "missing" };
    }
    const bytes = readExactFileBytes(pathLookup.value, this.storageRoot);
    const text = new TextDecoder().decode(bytes);
    let parsed: unknown;
    try {
      parsed = JSON.parse(text) as unknown;
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        "corrupt idempotency record",
      );
    }
    if (
      typeof parsed !== "object" ||
      parsed === null ||
      !("keyVersion" in parsed) ||
      !("idempotencyKey" in parsed) ||
      !("activityName" in parsed) ||
      !("executionScopeKey" in parsed) ||
      !("canonicalInputDigest" in parsed) ||
      !("output" in parsed)
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "corrupt idempotency record",
      );
    }
    const obj = parsed as PersistedIdempotencyEnvelope<Output>;
    if (obj.keyVersion !== "1") {
      failBoundary(
        "orchestration_invariant_failed",
        "unsupported idempotency keyVersion",
      );
    }
    return {
      kind: "found",
      value: {
        keyVersion: "1",
        idempotencyKey:
          typeof obj.idempotencyKey === "string"
            ? obj.idempotencyKey
            : failBoundary(
                "orchestration_invariant_failed",
                "corrupt idempotency record",
              ),
        activityName:
          typeof obj.activityName === "string"
            ? obj.activityName
            : failBoundary(
                "orchestration_invariant_failed",
                "corrupt idempotency record",
              ),
        executionScopeKey: decodeExecutionScopeKey(obj.executionScopeKey),
        canonicalInputDigest: decodeActivityInputDigest(
          obj.canonicalInputDigest,
        ),
        output: obj.output,
      },
    };
  }

  private assertKeyScoped(scope: ExecutionScopeKey, key: string): void {
    if (!key.startsWith(`${scope}:`)) {
      failBoundary(
        "orchestration_invariant_failed",
        "idempotency key must begin with ExecutionScopeKey",
      );
    }
  }
}
