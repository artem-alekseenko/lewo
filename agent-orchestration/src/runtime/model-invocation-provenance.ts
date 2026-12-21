/**
 * Bounded per-invocation model provenance (TA029).
 *
 * Sibling of physical-attempt claims. Never stores prompts, hidden reasoning,
 * auth tokens, or raw unrestricted provider responses.
 */

import {
  MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION,
  MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2,
  brandModelRuntimeProfileDigest,
  isModelRuntimeProfileDigest,
  type ModelInvocationOutcome,
  type ModelInvocationProvenance,
  type ModelRuntimeBackend,
  type ModelRuntimeProfileDigest,
} from "../contracts/model-runtime-profile.js";
import { decodeModelInvocationProvenance } from "../decode/model-runtime-profile.js";
import {
  extractProviderObservation,
  measuredInvocationUsage,
} from "./model-invocation-resource-usage.js";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import { decodeExecutionScopeKey } from "../decode/artifacts.js";
import { assertValidTaskKey } from "../pure/keys.js";
import { DecodeError } from "../decode/errors.js";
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
import type { AgentProcessResult } from "../executor/process.js";
import fs from "node:fs";
import path from "node:path";

export function canonicalizeModelInvocationProvenance(
  record: ModelInvocationProvenance,
): string {
  const body: Record<string, unknown> = {
    schemaVersion: record.schemaVersion,
    taskKey: record.taskKey,
    role: record.role,
    backend: record.backend,
    requestedModel: record.requestedModel,
    requestedReasoningEffort: record.requestedReasoningEffort,
    invocationModel: record.invocationModel,
    observedModel: record.observedModel,
    observedReasoningEffort: record.observedReasoningEffort,
    observedModelStatus: record.observedModelStatus,
    observedReasoningEffortStatus: record.observedReasoningEffortStatus,
    logicalAttempt: record.logicalAttempt,
    renderAttempt: record.renderAttempt,
    runtimeProfileDigest: record.runtimeProfileDigest,
    outcome: record.outcome,
    backendInvocationId: record.backendInvocationId,
    usage: {
      inputTokens: record.usage.inputTokens,
      outputTokens: record.usage.outputTokens,
    },
  };
  if (record.schemaVersion === MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2) {
    body.resourceUsage = record.resourceUsage;
  }
  return `${JSON.stringify(body)}\n`;
}

function provenanceRelativeSegments(
  scope: ExecutionScopeKey,
  role: "executor" | "reviewer",
  idempotencyKey: string,
): readonly string[] {
  return [
    ...runRootSegments(scope),
    `${role}-model-invocation`,
    `${hashToSafeFileStem(idempotencyKey)}.json`,
  ];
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
    // best-effort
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

export class FilesystemModelInvocationProvenanceStore {
  constructor(private readonly storageRoot: string) {}

  lookup(input: {
    executionScopeKey: ExecutionScopeKey;
    role: "executor" | "reviewer";
    idempotencyKey: string;
  }): LookupResult<ModelInvocationProvenance> {
    const scope = decodeExecutionScopeKey(input.executionScopeKey);
    const pathLookup = lookupContainedPath(
      this.storageRoot,
      provenanceRelativeSegments(scope, input.role, input.idempotencyKey),
    );
    if (pathLookup.kind === "missing") {
      return { kind: "missing" };
    }
    const bytes = readExactFileBytes(pathLookup.value, this.storageRoot);
    return {
      kind: "found",
      value: decodeModelInvocationProvenance(
        JSON.parse(Buffer.from(bytes).toString("utf8")),
      ),
    };
  }

  persist(input: {
    executionScopeKey: ExecutionScopeKey;
    role: "executor" | "reviewer";
    idempotencyKey: string;
    record: ModelInvocationProvenance;
  }): void {
    const decoded = decodeModelInvocationProvenance(input.record);
    const scope = decodeExecutionScopeKey(input.executionScopeKey);
    ensureRunNamespace(this.storageRoot, scope);
    const relative = provenanceRelativeSegments(
      scope,
      input.role,
      input.idempotencyKey,
    );
    const existing = this.lookup(input);
    if (existing.kind === "found") {
      const existingCanonical = canonicalizeModelInvocationProvenance(
        existing.value,
      );
      const nextCanonical = canonicalizeModelInvocationProvenance(decoded);
      if (existingCanonical !== nextCanonical) {
        failBoundary(
          "orchestration_invariant_failed",
          "model invocation provenance already exists with different bytes",
        );
      }
      return;
    }

    const dirSegments = relative.slice(0, -1);
    ensureDirContained(this.storageRoot, dirSegments);
    const finalAbs = resolveContainedPath(this.storageRoot, relative);
    const rootReal = fs.realpathSync(this.storageRoot);
    if (!isInsideRoot(finalAbs, rootReal)) {
      failBoundary(
        "orchestration_invariant_failed",
        "model invocation provenance path escapes storage root",
      );
    }
    const bytes = new TextEncoder().encode(
      canonicalizeModelInvocationProvenance(decoded),
    );
    let fd: number | undefined;
    try {
      fd = fs.openSync(
        finalAbs,
        fs.constants.O_WRONLY |
          fs.constants.O_CREAT |
          fs.constants.O_EXCL |
          fs.constants.O_SYNC,
        0o440,
      );
      writeAllSync(fd, bytes);
      fs.fchmodSync(fd, 0o440);
      fs.fsyncSync(fd);
      fs.closeSync(fd);
      fd = undefined;
      fsyncParentDir(path.dirname(finalAbs));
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
          // ignore
        }
      }
      const code =
        error !== null && typeof error === "object" && "code" in error
          ? String((error as { code: unknown }).code)
          : "";
      if (code === "EEXIST") {
        const raced = this.lookup(input);
        if (raced.kind === "found") {
          const existingCanonical = canonicalizeModelInvocationProvenance(
            raced.value,
          );
          const nextCanonical = canonicalizeModelInvocationProvenance(decoded);
          if (existingCanonical === nextCanonical) {
            return;
          }
        }
        failBoundary(
          "orchestration_invariant_failed",
          "model invocation provenance already exists",
        );
      }
      failBoundary(
        "orchestration_invariant_failed",
        "model invocation provenance persist failed",
      );
    }
  }
}

/**
 * Production model invocations require durable provenance authority.
 * Pre-TA029 regression tests may opt out only via this explicit seam —
 * never via a silent production skip.
 */
export type ModelInvocationProvenanceMode =
  | "required"
  | "test_harness_exempt";

export const MODEL_INVOCATION_PROVENANCE_TEST_HARNESS_EXEMPT =
  "test_harness_exempt" as const;

export interface ModelInvocationProvenanceStore {
  persist(input: {
    executionScopeKey: ExecutionScopeKey;
    role: "executor" | "reviewer";
    idempotencyKey: string;
    record: ModelInvocationProvenance;
  }): void;
  lookup(input: {
    executionScopeKey: ExecutionScopeKey;
    role: "executor" | "reviewer";
    idempotencyKey: string;
  }): LookupResult<ModelInvocationProvenance>;
}

export interface PrepareModelInvocationProvenanceInput {
  readonly env: NodeJS.ProcessEnv;
  readonly executionScopeKey: ExecutionScopeKey;
  readonly role: "executor" | "reviewer";
  readonly idempotencyKey: string;
  readonly taskKey: string;
  readonly backend: ModelRuntimeBackend;
  readonly requestedModel: string | undefined;
  readonly requestedReasoningEffort: string | undefined;
  readonly invocationModel: string | undefined;
  readonly logicalAttempt: number;
  readonly renderAttempt: number;
  readonly store?: ModelInvocationProvenanceStore;
}

export interface PreparedModelInvocationProvenanceAuthority {
  readonly storageRoot: string;
  readonly runtimeProfileDigest: ModelRuntimeProfileDigest;
  readonly executionScopeKey: ExecutionScopeKey;
  readonly role: "executor" | "reviewer";
  readonly idempotencyKey: string;
  readonly taskKey: string;
  readonly backend: ModelRuntimeBackend;
  readonly requestedModel: string;
  readonly requestedReasoningEffort: string;
  readonly invocationModel: string;
  readonly logicalAttempt: number;
  readonly renderAttempt: number;
  readonly store: ModelInvocationProvenanceStore;
}

function requireNonEmptyToken(
  value: string | undefined,
  label: string,
): string {
  const trimmed = value?.trim();
  if (trimmed === undefined || trimmed.length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      `model invocation provenance authority missing ${label}; refusing spawn`,
    );
  }
  return trimmed;
}

function canonicalStorageRootForProvenance(raw: string): string {
  if (raw.includes("\0")) {
    failBoundary(
      "orchestration_invariant_failed",
      "model invocation storage root is invalid",
    );
  }
  if (!path.isAbsolute(raw)) {
    failBoundary(
      "orchestration_invariant_failed",
      "model invocation storage root must be canonical absolute",
    );
  }
  let st: fs.Stats;
  try {
    st = fs.lstatSync(raw);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "model invocation storage root is not present",
    );
  }
  if (!st.isDirectory()) {
    failBoundary(
      "orchestration_invariant_failed",
      "model invocation storage root is not a directory",
    );
  }
  return fs.realpathSync(raw);
}

function decodeAttemptOrFail(value: number, label: string): number {
  if (
    !Number.isInteger(value) ||
    !Number.isSafeInteger(value) ||
    value < 0
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      `model invocation provenance ${label} is invalid`,
    );
  }
  return value;
}

/**
 * PRE-SPAWN authority. Missing/invalid fields fail closed before any
 * provider subprocess may be created. No paid inference may occur first.
 */
export function prepareModelInvocationProvenanceAuthority(
  input: PrepareModelInvocationProvenanceInput,
): PreparedModelInvocationProvenanceAuthority {
  const storageRootRaw = requireNonEmptyToken(
    input.env.LEWO_STORAGE_ROOT,
    "storageRoot",
  );
  const storageRoot = canonicalStorageRootForProvenance(storageRootRaw);
  const digestRaw = requireNonEmptyToken(
    input.env.LEWO_MODEL_RUNTIME_PROFILE_DIGEST,
    "runtime profile digest",
  );
  if (!isModelRuntimeProfileDigest(digestRaw)) {
    failBoundary(
      "orchestration_invariant_failed",
      "model invocation provenance authority has a malformed profile digest; refusing spawn",
    );
  }
  const requestedModel = requireNonEmptyToken(
    input.requestedModel,
    "requested model",
  );
  const requestedReasoningEffort = requireNonEmptyToken(
    input.requestedReasoningEffort,
    "requested reasoning effort",
  );
  const invocationModel = requireNonEmptyToken(
    input.invocationModel,
    "invocation model pin",
  );
  try {
    assertValidTaskKey(input.taskKey);
  } catch (error) {
    if (error instanceof DecodeError) {
      failBoundary(
        "orchestration_invariant_failed",
        "model invocation provenance taskKey is not canonical; refusing spawn",
      );
    }
    throw error;
  }
  if (input.backend !== "codex" && input.backend !== "cursor" && input.backend !== "claude") {
    failBoundary(
      "orchestration_invariant_failed",
      "model invocation provenance backend is invalid; refusing spawn",
    );
  }
  const executionScopeKey = decodeExecutionScopeKey(input.executionScopeKey);
  const logicalAttempt = decodeAttemptOrFail(
    input.logicalAttempt,
    "logicalAttempt",
  );
  const renderAttempt = decodeAttemptOrFail(
    input.renderAttempt,
    "renderAttempt",
  );
  const idempotencyKey = requireNonEmptyToken(
    input.idempotencyKey,
    "idempotency key",
  );
  return {
    storageRoot,
    runtimeProfileDigest: brandModelRuntimeProfileDigest(digestRaw),
    executionScopeKey,
    role: input.role,
    idempotencyKey,
    taskKey: input.taskKey,
    backend: input.backend,
    requestedModel,
    requestedReasoningEffort,
    invocationModel,
    logicalAttempt,
    renderAttempt,
    store:
      input.store ?? new FilesystemModelInvocationProvenanceStore(storageRoot),
  };
}

/**
 * Map a physical process settlement to provenance outcome.
 *
 * `spawn_error` is recorded as `failed`. `spawned: false` means the OS never
 * accepted a child; the provider launch was still attempted and must still
 * produce bounded audit evidence before the typed error is propagated.
 */
export function mapAgentProcessSettlementToProvenanceOutcome(
  result: AgentProcessResult,
): ModelInvocationOutcome {
  if (result.terminationReason === "timeout") {
    return "timeout";
  }
  if (result.terminationReason === "cancelled") {
    return "cancelled";
  }
  if (result.terminationReason === "spawn_error") {
    return "failed";
  }
  if (result.exitCode !== 0) {
    return "failed";
  }
  return "completed";
}

export function persistPreparedModelInvocationProvenance(input: {
  readonly prepared: PreparedModelInvocationProvenanceAuthority;
  readonly outcome: ModelInvocationOutcome;
  readonly stdoutText: string;
  readonly stderrText: string;
  readonly structuredMetadata?: unknown;
}): void {
  const observed = observeBackendModelEvidence({
    backend: input.prepared.backend,
    stdoutText: input.stdoutText,
    stderrText: input.stderrText,
    structuredMetadata: input.structuredMetadata ?? null,
  });
  const resourceUsage = measuredInvocationUsage(input.prepared.backend, input.structuredMetadata);
  const { tokenUsage } = resourceUsage;
  const record: ModelInvocationProvenance = {
    schemaVersion: MODEL_INVOCATION_PROVENANCE_SCHEMA_VERSION_V2,
    taskKey: input.prepared.taskKey,
    role: input.prepared.role,
    backend: input.prepared.backend,
    requestedModel: input.prepared.requestedModel,
    requestedReasoningEffort: input.prepared.requestedReasoningEffort,
    invocationModel: input.prepared.invocationModel,
    observedModel: observed.observedModel,
    observedReasoningEffort: observed.observedReasoningEffort,
    observedModelStatus: observed.observedModelStatus,
    observedReasoningEffortStatus: observed.observedReasoningEffortStatus,
    logicalAttempt: input.prepared.logicalAttempt,
    renderAttempt: input.prepared.renderAttempt,
    runtimeProfileDigest: input.prepared.runtimeProfileDigest,
    outcome: input.outcome,
    backendInvocationId: observed.backendInvocationId,
    usage: tokenUsage.status === "trusted"
      ? { inputTokens: tokenUsage.inputTokens ?? null, outputTokens: tokenUsage.outputTokens ?? null }
      : { inputTokens: null, outputTokens: null },
    resourceUsage,
  };
  try {
    input.prepared.store.persist({
      executionScopeKey: input.prepared.executionScopeKey,
      role: input.prepared.role,
      idempotencyKey: input.prepared.idempotencyKey,
      record,
    });
  } catch (error) {
    if (
      error !== null &&
      typeof error === "object" &&
      "name" in error &&
      error.name === "OrchestrationBoundaryError"
    ) {
      throw error;
    }
    failBoundary(
      "orchestration_invariant_failed",
      "model invocation provenance persist failed; refusing trusted settlement",
    );
  }
}

/**
 * Gate a physical provider spawn behind pre-spawn provenance authority, then
 * persist the immutable outcome. Persistence failure does not authorize
 * report/review publication.
 *
 * `test_harness_exempt` is the explicit pre-TA029 regression seam.
 */
export async function runSpawnGuardedByModelInvocationProvenance<T>(input: {
  readonly mode: ModelInvocationProvenanceMode;
  readonly prepareInput: PrepareModelInvocationProvenanceInput;
  readonly spawn: () => Promise<T>;
  readonly toPersist: (result: T) => {
    readonly outcome: ModelInvocationOutcome;
    readonly stdoutText: string;
    readonly stderrText: string;
    readonly structuredMetadata?: unknown;
  };
}): Promise<T> {
  if (input.mode === MODEL_INVOCATION_PROVENANCE_TEST_HARNESS_EXEMPT) {
    return input.spawn();
  }
  const prepared = prepareModelInvocationProvenanceAuthority(
    input.prepareInput,
  );
  const result = await input.spawn();
  const persist = input.toPersist(result);
  persistPreparedModelInvocationProvenance({
    prepared,
    outcome: persist.outcome,
    stdoutText: persist.stdoutText,
    stderrText: persist.stderrText,
    ...(persist.structuredMetadata !== undefined
      ? { structuredMetadata: persist.structuredMetadata }
      : {}),
  });
  return result;
}

export function persistConfiguredModelInvocationProvenance(input: {
  readonly env: NodeJS.ProcessEnv;
  readonly executionScopeKey: ExecutionScopeKey;
  readonly role: "executor" | "reviewer";
  readonly idempotencyKey: string;
  readonly taskKey: string;
  readonly backend: ModelRuntimeBackend;
  readonly requestedModel: string | undefined;
  readonly requestedReasoningEffort: string | undefined;
  readonly invocationModel: string | undefined;
  readonly logicalAttempt: number;
  readonly renderAttempt: number;
  readonly outcome: ModelInvocationProvenance["outcome"];
  readonly stdoutText: string;
  readonly stderrText: string;
  /**
   * Backend-owned structured metadata only (never model response text).
   * Cursor JSON final text is accepted only as untrusted executor outcome;
   * backend-owned model/token metadata is not proven here. Leave null.
   */
  readonly structuredMetadata?: unknown;
  readonly store?: ModelInvocationProvenanceStore;
}): void {
  const prepared = prepareModelInvocationProvenanceAuthority({
    env: input.env,
    executionScopeKey: input.executionScopeKey,
    role: input.role,
    idempotencyKey: input.idempotencyKey,
    taskKey: input.taskKey,
    backend: input.backend,
    requestedModel: input.requestedModel,
    requestedReasoningEffort: input.requestedReasoningEffort,
    invocationModel: input.invocationModel,
    logicalAttempt: input.logicalAttempt,
    renderAttempt: input.renderAttempt,
    ...(input.store !== undefined ? { store: input.store } : {}),
  });
  persistPreparedModelInvocationProvenance({
    prepared,
    outcome: input.outcome,
    stdoutText: input.stdoutText,
    stderrText: input.stderrText,
    ...(input.structuredMetadata !== undefined
      ? { structuredMetadata: input.structuredMetadata }
      : {}),
  });
}

/**
 * Observed model/effort from a backend-owned structured metadata channel.
 *
 * Model stdout/stderr is model-controlled text and MUST NOT become trusted
 * observed provenance. A reviewer can write `using cursor-grok-4.6-high`
 * inside its review.
 *
 * Cursor executor JSON final text is not model or token provenance. This
 * observer requires separately proven backend-owned metadata, so the observed
 * fields remain unproven. Requested/invocation authority still answers what
 * the control plane pinned.
 *
 * Claude is the exception: its JSON terminal object is serialized by the CLI
 * (model text is only the JSON-escaped `result` string), and `modelUsage`
 * keys and `session_id` are CLI-written. Those become the observed model and
 * backend invocation id. Claude does not report the effort it used, so the
 * observed effort stays unproven.
 */
export function observeBackendModelEvidence(input: {
  readonly backend: ModelRuntimeBackend;
  readonly stdoutText: string;
  readonly stderrText: string;
  readonly structuredMetadata?: unknown;
}): {
  readonly observedModel: string | null;
  readonly observedReasoningEffort: string | null;
  readonly observedModelStatus: "proven" | "unproven";
  readonly observedReasoningEffortStatus: "proven" | "unproven";
  readonly backendInvocationId: string | null;
} {
  void input.stdoutText;
  void input.stderrText;
  const observation = input.backend === "claude"
    ? extractProviderObservation({
        backend: input.backend,
        structuredMetadata: input.structuredMetadata,
      })
    : null;
  if (observation !== null) {
    return {
      observedModel: observation.observedModel,
      observedReasoningEffort: null,
      observedModelStatus: observation.observedModel === null ? "unproven" : "proven",
      observedReasoningEffortStatus: "unproven",
      backendInvocationId: observation.backendInvocationId,
    };
  }
  return {
    observedModel: null,
    observedReasoningEffort: null,
    observedModelStatus: "unproven",
    observedReasoningEffortStatus: "unproven",
    backendInvocationId: null,
  };
}
