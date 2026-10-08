/**
 * Account-partitioned IndexedDB store (T225).
 *
 * FR-OFF-001/004/009, ADR-0005, ADR-0007: one partition is keyed by the exact
 * pair `(AccountBindingId, OnboardingSessionId)` from a schema-valid server
 * response. The partition may hold a compatible ScreenDocument and catalogue
 * snapshot, one pending mutation, the original timing anchor, and the one
 * related experiment exposure (original event ID, anchor, attempt count, and
 * server-issued evidence deadline). It MUST NOT store a generalized event queue,
 * JWTs, refresh tokens, Firebase UID, or `ProductUserId`. AccountBindingId is
 * an opaque partition alias, not authorization authority.
 *
 * T226 reconnect reserves exposure attempts through
 * `reserveExposureAttempt` (atomic compare-and-increment of the persisted
 * count) and purges finished or exhausted pending slots via
 * `clearPendingEvent` / `clearPendingMutation`. Account-switch cleanup
 * remains T227.
 * This module does not import Vue, a router, or a global state library.
 * Client wall time is never used to invent or extend operation/document
 * expiry (FR-OFF-008).
 */

import { openDB, type DBSchema, type IDBPDatabase } from "idb";
import type {
  ContractIssue,
  OnboardingEvent,
  ProfileMutationRequest,
  ScreenDocument,
} from "@/shared/contracts/types";
import {
  parseOnboardingEvent,
  parseProfileMutationRequest,
  parseScreenDocument,
} from "@/shared/contracts/validate";

export const OFFLINE_DB_NAME = "lewo-onboarding-offline";
export const OFFLINE_DB_VERSION = 1;
export const OFFLINE_PARTITIONS_STORE = "partitions";
/** FR-OFF-010 / CL-002: persisted exposure attempts stay in 0..=10. */
export const OFFLINE_EXPOSURE_ATTEMPT_LIMIT = 10;

export const OFFLINE_STORE_FAILURE_REASONS = [
  "invalid_partition_key",
  "partition_closed",
  "partition_hidden",
  "indexeddb_unavailable",
  "invalid_document",
  "partition_mismatch",
  "forbidden_payload",
  "invalid_mutation",
  "document_required",
  "invalid_event",
  "event_session_mismatch",
  "unrelated_event",
  "event_slot_occupied",
] as const;

export type OfflineStoreFailureReason =
  (typeof OFFLINE_STORE_FAILURE_REASONS)[number];

export type OfflinePartitionKey = {
  readonly accountBindingId: string;
  readonly onboardingSessionId: string;
};

export type StoredTimingAnchor = {
  readonly anchorId: string;
  readonly anchoredAt: string;
  readonly expiresAt: string;
  readonly token: string;
};

export type StoredPendingMutation = {
  readonly operationId: string;
  readonly request: ProfileMutationRequest;
  readonly operationExpiresAt: string;
};

export type StoredPendingEvent = {
  readonly eventId: string;
  readonly event: OnboardingEvent;
  readonly attemptCount: number;
  readonly deadline: string;
};

export type OfflinePartitionSnapshot = {
  readonly key: OfflinePartitionKey;
  readonly hidden: false;
  readonly document?: ScreenDocument;
  readonly catalogue?: unknown;
  readonly timingAnchor?: StoredTimingAnchor;
  readonly pendingMutation?: StoredPendingMutation;
  readonly pendingEvent?: StoredPendingEvent;
};

type OfflineStoreFailure = {
  readonly ok: false;
  readonly reason: OfflineStoreFailureReason;
  readonly issues?: readonly ContractIssue[];
};

export type OfflineStoreResult<T> = { readonly ok: true; readonly value: T } | OfflineStoreFailure;

export type OfflineStoreWriteResult = { readonly ok: true } | OfflineStoreFailure;

type PersistedPartitionRecord = {
  accountBindingId: string;
  onboardingSessionId: string;
  hidden: boolean;
  document?: ScreenDocument;
  catalogue?: unknown;
  timingAnchor?: StoredTimingAnchor;
  pendingMutation?: StoredPendingMutation;
  pendingEvent?: StoredPendingEvent;
};

export type PartitionRecordMutation = (
  record: PersistedPartitionRecord | undefined,
) => OfflineStoreResult<PersistedPartitionRecord | undefined>;

export type PartitionPersistence = {
  get(key: OfflinePartitionKey): Promise<PersistedPartitionRecord | undefined>;
  put(record: PersistedPartitionRecord): Promise<void>;
  delete(key: OfflinePartitionKey): Promise<void>;
  /**
   * Atomic read-modify-write for one partition. IndexedDB uses a single
   * `readwrite` transaction; test doubles MUST serialize equivalently so a
   * competing writer observes the committed record rather than overwriting it.
   * Returning `{ ok: true, value: undefined }` commits no write.
   */
  update(
    key: OfflinePartitionKey,
    mutate: PartitionRecordMutation,
  ): Promise<OfflineStoreResult<PersistedPartitionRecord | undefined>>;
};

interface OnboardingOfflineDb extends DBSchema {
  partitions: {
    key: [string, string];
    value: PersistedPartitionRecord;
  };
}

const FORBIDDEN_IDENTITY_KEYS = new Set([
  "email", "emailAddress", "consentEvidence", "adultConfirmed", "policyAcceptance",
  "productUserId",
  "firebaseUid",
  "firebaseUID",
  "firebaseUserId",
  "refreshToken",
  "idToken",
  "accessToken",
  "bearerToken",
  "authorization",
  "password",
  "privateKey",
  "trustKey",
  "rawExternalSubject",
  "externalSubject",
  "jwt",
]);

const INDEXEDDB_UNAVAILABLE = "indexeddb_unavailable";

let dbPromise: Promise<IDBPDatabase<OnboardingOfflineDb>> | undefined;

function cloneValue<T>(value: T): T {
  return structuredClone(value);
}

function isNonEmptyString(value: unknown): value is string {
  return typeof value === "string" && value.length > 0;
}

function isPersistedAttemptCount(value: unknown): value is number {
  return (
    typeof value === "number" &&
    Number.isInteger(value) &&
    value >= 0 &&
    value <= OFFLINE_EXPOSURE_ATTEMPT_LIMIT
  );
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function isOfflinePartitionKey(
  value: unknown,
): value is OfflinePartitionKey {
  if (!isRecord(value)) {
    return false;
  }
  return (
    isNonEmptyString(value.accountBindingId) &&
    isNonEmptyString(value.onboardingSessionId)
  );
}

export function partitionKeysEqual(
  left: OfflinePartitionKey,
  right: OfflinePartitionKey,
): boolean {
  return (
    left.accountBindingId === right.accountBindingId &&
    left.onboardingSessionId === right.onboardingSessionId
  );
}

function idbKey(key: OfflinePartitionKey): [string, string] {
  return [key.accountBindingId, key.onboardingSessionId];
}

function emptyRecord(key: OfflinePartitionKey): PersistedPartitionRecord {
  return {
    accountBindingId: key.accountBindingId,
    onboardingSessionId: key.onboardingSessionId,
    hidden: false,
  };
}

function isAllowedOpaqueTokenPath(path: readonly string[]): boolean {
  const parent = path[path.length - 2];
  return parent === "timingAnchor" || parent === "timing";
}

function payloadContainsForbiddenIdentity(
  value: unknown,
  path: readonly string[] = [],
): boolean {
  if (Array.isArray(value)) {
    return value.some((item, index) =>
      payloadContainsForbiddenIdentity(item, [...path, String(index)]),
    );
  }
  if (!isRecord(value)) {
    return false;
  }
  for (const [field, nested] of Object.entries(value)) {
    if (FORBIDDEN_IDENTITY_KEYS.has(field)) {
      return true;
    }
    if (field === "token" && !isAllowedOpaqueTokenPath([...path, field])) {
      return true;
    }
    if (payloadContainsForbiddenIdentity(nested, [...path, field])) {
      return true;
    }
  }
  return false;
}

function readTimingAnchor(value: unknown): StoredTimingAnchor | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  if (
    !isNonEmptyString(value.anchorId) ||
    !isNonEmptyString(value.anchoredAt) ||
    !isNonEmptyString(value.expiresAt) ||
    !isNonEmptyString(value.token)
  ) {
    return undefined;
  }
  return {
    anchorId: value.anchorId,
    anchoredAt: value.anchoredAt,
    expiresAt: value.expiresAt,
    token: value.token,
  };
}

type RelatedExposureBindings = {
  readonly eventId: string;
  readonly onboardingSessionId: string;
  readonly screenDocumentId: string;
  readonly correlationId: string;
  readonly operationId: string;
  readonly experimentKey: string;
  readonly experimentVersion: string;
  readonly assignmentId: string;
  readonly variant: string;
  readonly anchorId: string;
  readonly token: string;
};

type AssignedExperimentContext = {
  readonly experimentKey: string;
  readonly experimentVersion: string;
  readonly assignmentId: string;
  readonly variant: string;
};

function readAssignedExperiment(
  document: ScreenDocument,
): AssignedExperimentContext | undefined {
  if (!isRecord(document.experimentDelivery)) {
    return undefined;
  }
  const delivery = document.experimentDelivery;
  if (delivery.kind !== "assigned") {
    return undefined;
  }
  if (
    !isNonEmptyString(delivery.experimentKey) ||
    !isNonEmptyString(delivery.experimentVersion) ||
    !isNonEmptyString(delivery.assignmentId) ||
    (delivery.variant !== "guided" && delivery.variant !== "compact")
  ) {
    return undefined;
  }
  return {
    experimentKey: delivery.experimentKey,
    experimentVersion: delivery.experimentVersion,
    assignmentId: delivery.assignmentId,
    variant: delivery.variant,
  };
}

function relatedExposureBindings(
  event: OnboardingEvent,
): RelatedExposureBindings | undefined {
  if (event.eventType !== "experiment_variant_rendered") {
    return undefined;
  }
  if (
    !isNonEmptyString(event.eventId) ||
    !isNonEmptyString(event.onboardingSessionId) ||
    !isNonEmptyString(event.screenDocumentId) ||
    !isNonEmptyString(event.correlationId) ||
    !isNonEmptyString(event.operationId) ||
    !isRecord(event.experiment) ||
    !isRecord(event.renderEvidence)
  ) {
    return undefined;
  }
  const experiment = event.experiment;
  const timing = isRecord(event.renderEvidence.timing)
    ? event.renderEvidence.timing
    : undefined;
  if (
    !isNonEmptyString(experiment.experimentKey) ||
    !isNonEmptyString(experiment.experimentVersion) ||
    !isNonEmptyString(experiment.assignmentId) ||
    (experiment.variant !== "guided" && experiment.variant !== "compact") ||
    timing === undefined ||
    !isNonEmptyString(timing.anchorId) ||
    !isNonEmptyString(timing.token)
  ) {
    return undefined;
  }
  return {
    eventId: event.eventId,
    onboardingSessionId: event.onboardingSessionId,
    screenDocumentId: event.screenDocumentId,
    correlationId: event.correlationId,
    operationId: event.operationId,
    experimentKey: experiment.experimentKey,
    experimentVersion: experiment.experimentVersion,
    assignmentId: experiment.assignmentId,
    variant: experiment.variant,
    anchorId: timing.anchorId,
    token: timing.token,
  };
}

function pendingEventBindsToRecord(
  event: OnboardingEvent,
  record: PersistedPartitionRecord,
): boolean {
  const bindings = relatedExposureBindings(event);
  const document = record.document;
  const experiment =
    document === undefined ? undefined : readAssignedExperiment(document);
  const anchor = record.timingAnchor;
  if (
    bindings === undefined ||
    document === undefined ||
    experiment === undefined ||
    anchor === undefined
  ) {
    return false;
  }
  if (
    bindings.onboardingSessionId !== record.onboardingSessionId ||
    bindings.screenDocumentId !== document.screenDocumentId ||
    bindings.correlationId !== document.correlationId ||
    bindings.operationId !== document.operationId ||
    bindings.experimentKey !== experiment.experimentKey ||
    bindings.experimentVersion !== experiment.experimentVersion ||
    bindings.assignmentId !== experiment.assignmentId ||
    bindings.variant !== experiment.variant ||
    bindings.anchorId !== anchor.anchorId ||
    bindings.token !== anchor.token
  ) {
    return false;
  }
  if (
    record.pendingMutation !== undefined &&
    record.pendingMutation.operationId !== bindings.operationId
  ) {
    return false;
  }
  return true;
}

function eventsEqual(left: OnboardingEvent, right: OnboardingEvent): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

function snapshotFromRecord(
  record: PersistedPartitionRecord,
): OfflinePartitionSnapshot {
  const cloned = cloneValue(record);
  return {
    key: {
      accountBindingId: cloned.accountBindingId,
      onboardingSessionId: cloned.onboardingSessionId,
    },
    hidden: false,
    ...(cloned.document === undefined ? {} : { document: cloned.document }),
    ...(cloned.catalogue === undefined ? {} : { catalogue: cloned.catalogue }),
    ...(cloned.timingAnchor === undefined
      ? {}
      : { timingAnchor: cloned.timingAnchor }),
    ...(cloned.pendingMutation === undefined
      ? {}
      : { pendingMutation: cloned.pendingMutation }),
    ...(cloned.pendingEvent === undefined
      ? {}
      : { pendingEvent: cloned.pendingEvent }),
  };
}

function rejected(
  reason: OfflineStoreFailureReason,
  extras: Omit<OfflineStoreFailure, "ok" | "reason"> = {},
): OfflineStoreFailure {
  return { ok: false, reason, ...extras };
}

function isUnavailableError(error: unknown): boolean {
  if (!(error instanceof Error)) {
    return false;
  }
  if (error.message === INDEXEDDB_UNAVAILABLE) {
    return true;
  }
  return (
    "code" in error &&
    (error as { code?: unknown }).code === INDEXEDDB_UNAVAILABLE
  );
}

async function openOfflineDatabase(): Promise<IDBPDatabase<OnboardingOfflineDb>> {
  if (globalThis.indexedDB == null) {
    const error = new Error(INDEXEDDB_UNAVAILABLE);
    (error as Error & { code: string }).code = INDEXEDDB_UNAVAILABLE;
    throw error;
  }
  dbPromise ??= openDB<OnboardingOfflineDb>(OFFLINE_DB_NAME, OFFLINE_DB_VERSION, {
    upgrade(db) {
      if (!db.objectStoreNames.contains(OFFLINE_PARTITIONS_STORE)) {
        db.createObjectStore(OFFLINE_PARTITIONS_STORE, {
          keyPath: ["accountBindingId", "onboardingSessionId"],
        });
      }
    },
  });
  return dbPromise;
}

/**
 * IndexedDB persistence through the pinned `idb` 8.0.3 wrapper (ADR-0005).
 */
export function createIdbPartitionPersistence(): PartitionPersistence {
  return {
    async get(key) {
      const db = await openOfflineDatabase();
      const record = await db.get(OFFLINE_PARTITIONS_STORE, idbKey(key));
      return record === undefined ? undefined : cloneValue(record);
    },
    async put(record) {
      const db = await openOfflineDatabase();
      await db.put(OFFLINE_PARTITIONS_STORE, cloneValue(record));
    },
    async delete(key) {
      const db = await openOfflineDatabase();
      await db.delete(OFFLINE_PARTITIONS_STORE, idbKey(key));
    },
    async update(key, mutate) {
      const db = await openOfflineDatabase();
      const tx = db.transaction(OFFLINE_PARTITIONS_STORE, "readwrite");
      const objectStore = tx.objectStore(OFFLINE_PARTITIONS_STORE);
      const existing = await objectStore.get(idbKey(key));
      const result = mutate(
        existing === undefined ? undefined : cloneValue(existing),
      );
      if (result.ok && result.value !== undefined) {
        await objectStore.put(cloneValue(result.value));
      }
      await tx.done;
      return result;
    },
  };
}

export type OfflineStore = {
  currentKey(): OfflinePartitionKey | undefined;
  open(key: OfflinePartitionKey): Promise<OfflineStoreResult<OfflinePartitionSnapshot>>;
  close(): void;
  hide(key: OfflinePartitionKey): Promise<OfflineStoreWriteResult>;
  read(): Promise<OfflineStoreResult<OfflinePartitionSnapshot>>;
  putDocument(document: unknown): Promise<OfflineStoreWriteResult>;
  putPendingMutation(request: unknown): Promise<OfflineStoreWriteResult>;
  putEvent(
    event: unknown,
    delivery?: { readonly attemptCount?: number },
  ): Promise<OfflineStoreWriteResult>;
  /**
   * Atomically increment the open partition's pending exposure `attemptCount`
   * from the currently persisted value. Callers MUST NOT compute the next
   * count from a stale snapshot: concurrent reservations observe the committed
   * count rather than overwriting it.
   */
  reserveExposureAttempt(
    eventId: string,
  ): Promise<OfflineStoreResult<{ readonly attemptCount: number }>>;
  /**
   * Compare-and-decrement when a reserved send never left the client
   * (expired token before fetch). No-ops if another reservation already
   * advanced the persisted count.
   */
  releaseExposureAttempt(
    eventId: string,
    reservedCount: number,
  ): Promise<OfflineStoreWriteResult>;
  clearPendingEvent(): Promise<OfflineStoreWriteResult>;
  clearPendingMutation(): Promise<OfflineStoreWriteResult>;
  purge(): Promise<OfflineStoreWriteResult>;
};

export type CreateOfflineStoreOptions = {
  readonly persistence?: PartitionPersistence;
};

/**
 * Create the account-partitioned offline store. Production uses IndexedDB.
 * Tests MAY inject persistence; the default MUST NOT fall back to memory.
 */
export function createOfflineStore(
  options: CreateOfflineStoreOptions = {},
): OfflineStore {
  const persistence = options.persistence ?? createIdbPartitionPersistence();
  let openKey: OfflinePartitionKey | undefined;

  async function persistGet(
    key: OfflinePartitionKey,
  ): Promise<OfflineStoreResult<PersistedPartitionRecord | undefined>> {
    try {
      return { ok: true, value: await persistence.get(key) };
    } catch (error) {
      if (isUnavailableError(error)) {
        return rejected("indexeddb_unavailable");
      }
      throw error;
    }
  }

  async function persistDelete(
    key: OfflinePartitionKey,
  ): Promise<OfflineStoreWriteResult> {
    try {
      await persistence.delete(key);
      return { ok: true };
    } catch (error) {
      if (isUnavailableError(error)) {
        return rejected("indexeddb_unavailable");
      }
      throw error;
    }
  }

  async function persistUpdate(
    key: OfflinePartitionKey,
    mutate: PartitionRecordMutation,
  ): Promise<OfflineStoreResult<PersistedPartitionRecord | undefined>> {
    try {
      return await persistence.update(key, mutate);
    } catch (error) {
      if (isUnavailableError(error)) {
        return rejected("indexeddb_unavailable");
      }
      throw error;
    }
  }

  async function persistOpenRecordUpdate(
    mutate: (
      record: PersistedPartitionRecord,
    ) => OfflineStoreResult<PersistedPartitionRecord>,
  ): Promise<OfflineStoreResult<PersistedPartitionRecord | undefined>> {
    const key = openKey;
    if (key === undefined) {
      return rejected("partition_closed");
    }
    return persistUpdate(key, (existing) => {
      const record = existing ?? emptyRecord(key);
      if (record.hidden) {
        return rejected("partition_hidden");
      }
      return mutate(record);
    });
  }

  async function persistOpenUpdate(
    mutate: (
      record: PersistedPartitionRecord,
    ) => OfflineStoreResult<PersistedPartitionRecord>,
  ): Promise<OfflineStoreWriteResult> {
    const result = await persistOpenRecordUpdate(mutate);
    if (!result.ok) {
      return result;
    }
    return { ok: true };
  }

  async function requireOpenRecord(): Promise<
    OfflineStoreResult<PersistedPartitionRecord>
  > {
    if (openKey === undefined) {
      return rejected("partition_closed");
    }
    const loaded = await persistGet(openKey);
    if (!loaded.ok) {
      return loaded;
    }
    const record = loaded.value ?? emptyRecord(openKey);
    if (record.hidden) {
      return rejected("partition_hidden");
    }
    return { ok: true, value: record };
  }

  return {
    currentKey() {
      return openKey === undefined ? undefined : { ...openKey };
    },

    async open(key) {
      if (!isOfflinePartitionKey(key)) {
        return rejected("invalid_partition_key");
      }
      const normalized: OfflinePartitionKey = {
        accountBindingId: key.accountBindingId,
        onboardingSessionId: key.onboardingSessionId,
      };
      const written = await persistUpdate(normalized, (existing) => {
        const record = existing ?? emptyRecord(normalized);
        record.hidden = false;
        return { ok: true, value: record };
      });
      if (!written.ok) {
        return written;
      }
      const record = written.value ?? emptyRecord(normalized);
      openKey = normalized;
      return { ok: true, value: snapshotFromRecord(record) };
    },

    close() {
      openKey = undefined;
    },

    async hide(key) {
      if (!isOfflinePartitionKey(key)) {
        return rejected("invalid_partition_key");
      }
      const normalized: OfflinePartitionKey = {
        accountBindingId: key.accountBindingId,
        onboardingSessionId: key.onboardingSessionId,
      };
      if (openKey !== undefined && partitionKeysEqual(openKey, normalized)) {
        openKey = undefined;
      }
      const written = await persistUpdate(normalized, (existing) => {
        if (existing === undefined) {
          return { ok: true, value: undefined };
        }
        existing.hidden = true;
        return { ok: true, value: existing };
      });
      if (!written.ok) {
        return written;
      }
      return { ok: true };
    },

    async read() {
      const record = await requireOpenRecord();
      if (!record.ok) {
        return record;
      }
      return { ok: true, value: snapshotFromRecord(record.value) };
    },

    async putDocument(document) {
      if (payloadContainsForbiddenIdentity(document)) {
        return rejected("forbidden_payload");
      }
      const parsed = parseScreenDocument(document);
      if (!parsed.ok) {
        return rejected("invalid_document", { issues: parsed.issues });
      }
      if (payloadContainsForbiddenIdentity(parsed.value)) {
        return rejected("forbidden_payload");
      }
      const accountBindingId = parsed.value.accountBindingId;
      const onboardingSessionId = parsed.value.onboardingSessionId;
      if (
        !isNonEmptyString(accountBindingId) ||
        !isNonEmptyString(onboardingSessionId)
      ) {
        return rejected("partition_mismatch");
      }
      return persistOpenUpdate((record) => {
        if (
          accountBindingId !== record.accountBindingId ||
          onboardingSessionId !== record.onboardingSessionId
        ) {
          return rejected("partition_mismatch");
        }
        record.document = cloneValue(parsed.value);
        record.catalogue = cloneValue(parsed.value.catalog);
        const anchor = readTimingAnchor(parsed.value.timingAnchor);
        if (anchor !== undefined) {
          record.timingAnchor = anchor;
        } else {
          delete record.timingAnchor;
        }
        if (
          record.pendingMutation !== undefined &&
          record.pendingMutation.operationId !== parsed.value.operationId
        ) {
          delete record.pendingMutation;
        }
        if (
          record.pendingEvent !== undefined &&
          !pendingEventBindsToRecord(record.pendingEvent.event, record)
        ) {
          delete record.pendingEvent;
        }
        return { ok: true, value: record };
      });
    },

    async putPendingMutation(request) {
      if (payloadContainsForbiddenIdentity(request)) {
        return rejected("forbidden_payload");
      }
      const parsed = parseProfileMutationRequest(request);
      if (!parsed.ok) {
        return rejected("invalid_mutation", { issues: parsed.issues });
      }
      if (payloadContainsForbiddenIdentity(parsed.value)) {
        return rejected("forbidden_payload");
      }
      const operationId = parsed.value.operationId;
      const onboardingSessionId = parsed.value.onboardingSessionId;
      if (
        !isNonEmptyString(operationId) ||
        !isNonEmptyString(onboardingSessionId)
      ) {
        return rejected("invalid_mutation");
      }
      return persistOpenUpdate((record) => {
        if (record.document === undefined) {
          return rejected("document_required");
        }
        if (onboardingSessionId !== record.onboardingSessionId) {
          return rejected("partition_mismatch");
        }
        if (record.document.operationId !== operationId) {
          return rejected("partition_mismatch");
        }
        const operationExpiresAt = record.document.operationExpiresAt;
        if (!isNonEmptyString(operationExpiresAt)) {
          return rejected("invalid_document");
        }
        record.pendingMutation = {
          operationId,
          request: cloneValue(parsed.value),
          operationExpiresAt,
        };
        return { ok: true, value: record };
      });
    },

    async putEvent(event, delivery = {}) {
      if (payloadContainsForbiddenIdentity(event)) {
        return rejected("forbidden_payload");
      }
      const parsed = parseOnboardingEvent(event);
      if (!parsed.ok) {
        return rejected("invalid_event", { issues: parsed.issues });
      }
      if (payloadContainsForbiddenIdentity(parsed.value)) {
        return rejected("forbidden_payload");
      }
      const bindings = relatedExposureBindings(parsed.value);
      if (bindings === undefined) {
        return rejected("unrelated_event");
      }
      const attemptCount =
        delivery.attemptCount === undefined ? 0 : delivery.attemptCount;
      if (!isPersistedAttemptCount(attemptCount)) {
        return rejected("invalid_event");
      }
      return persistOpenUpdate((record) => {
        if (record.document === undefined) {
          return rejected("document_required");
        }
        if (bindings.onboardingSessionId !== record.onboardingSessionId) {
          return rejected("event_session_mismatch");
        }
        if (!pendingEventBindsToRecord(parsed.value, record)) {
          return rejected("partition_mismatch");
        }
        const deadline = record.timingAnchor?.expiresAt;
        if (!isNonEmptyString(deadline)) {
          return rejected("unrelated_event");
        }
        const existing = record.pendingEvent;
        if (existing !== undefined && existing.eventId !== bindings.eventId) {
          return rejected("event_slot_occupied");
        }
        if (
          existing !== undefined &&
          existing.eventId === bindings.eventId &&
          !eventsEqual(existing.event, parsed.value)
        ) {
          return rejected("invalid_event");
        }
        record.pendingEvent = {
          eventId: bindings.eventId,
          event: cloneValue(parsed.value),
          attemptCount,
          deadline,
        };
        return { ok: true, value: record };
      });
    },

    async reserveExposureAttempt(eventId) {
      if (!isNonEmptyString(eventId)) {
        return rejected("invalid_event");
      }
      const result = await persistOpenRecordUpdate((record) => {
        const pending = record.pendingEvent;
        if (pending === undefined || pending.eventId !== eventId) {
          return rejected("invalid_event");
        }
        if (
          !isPersistedAttemptCount(pending.attemptCount) ||
          pending.attemptCount >= OFFLINE_EXPOSURE_ATTEMPT_LIMIT
        ) {
          return rejected("invalid_event");
        }
        record.pendingEvent = {
          ...pending,
          attemptCount: pending.attemptCount + 1,
        };
        return { ok: true, value: record };
      });
      if (!result.ok) {
        return result;
      }
      const attemptCount = result.value?.pendingEvent?.attemptCount;
      if (!isPersistedAttemptCount(attemptCount) || attemptCount < 1) {
        return rejected("invalid_event");
      }
      return { ok: true, value: { attemptCount } };
    },

    async releaseExposureAttempt(eventId, reservedCount) {
      if (
        !isNonEmptyString(eventId) ||
        !isPersistedAttemptCount(reservedCount) ||
        reservedCount < 1
      ) {
        return rejected("invalid_event");
      }
      return persistOpenUpdate((record) => {
        const pending = record.pendingEvent;
        if (pending === undefined || pending.eventId !== eventId) {
          return { ok: true, value: record };
        }
        if (pending.attemptCount === reservedCount) {
          record.pendingEvent = {
            ...pending,
            attemptCount: reservedCount - 1,
          };
        }
        return { ok: true, value: record };
      });
    },

    async clearPendingEvent() {
      return persistOpenUpdate((record) => {
        delete record.pendingEvent;
        return { ok: true, value: record };
      });
    },

    async clearPendingMutation() {
      return persistOpenUpdate((record) => {
        delete record.pendingMutation;
        return { ok: true, value: record };
      });
    },

    async purge() {
      if (openKey === undefined) {
        return rejected("partition_closed");
      }
      const key = openKey;
      openKey = undefined;
      return persistDelete(key);
    },
  };
}
