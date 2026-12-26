/**
 * Save a looked-up meaning, confirm a missing sense of a Draft entry (FR-019)
 * or delete an entry (FR-008) through the offline queue (T042, T050, T056). All
 * kinds share one queue with the same order, backoff and expiry.
 *
 * Spec Offline Behavior / FR-006: every save carries one client-generated
 * UUID operation id. The save is queued first and the queue replays in
 * creation order, so a later save never overtakes an earlier one.
 *
 * FM-001: a network loss (including a response body lost mid-read), auth
 * pause or retryable server answer keeps the operation queued with the same
 * id; the server commits it once per id. A retained save is retried with
 * exponential backoff and expires 7 days after it was queued.
 * FM-002 / FM-003: `language_set_changed` and `knowledge_changed` remove the
 * operation and return it to the lookup with a notice.
 *
 * A delete answered with `not_found` counts as success (spec Offline Behavior).
 *
 * Every outcome a replay produces is reported to `onOutcome` and to `subscribe`
 * listeners, including outcomes of earlier saves replayed on behalf of a later
 * `save()`.
 *
 * Time Source: queue and expiry times use a server-time estimate: the client
 * clock corrected by the offset learned from the `createdAt` of the last
 * fresh (201) save. The offset is stored with the account's queue; when it
 * changes, the stored instants of queued saves shift by the same amount, so
 * calibration never shortens or extends a save's 7-day retention.
 *
 * The queue follows the onboarding offline store pattern: one record per
 * account binding, changed through an atomic read-modify-write. Opening the
 * vocabulary keeps only its own account's record through `deleteAllExcept()`
 * (FR-005); a replay that ends after its record was deleted writes nothing.
 * A sign-out deletes every record through `deleteVocabularyQueues()` (FR-004).
 * Production uses IndexedDB; tests inject persistence. No bearer token is stored.
 */

import { openDB, type IDBPDatabase } from "idb";
import {
  createOperationId,
  type OperationIdEntropy,
} from "@/features/onboarding/application/operation_id";
import type {
  ConfirmVocabularySenseRequest,
  CreateVocabularyEntryRequest,
  EntryId,
  LanguageSetVersion,
  LanguageTag,
  OperationId,
  SenseId,
  VocabularyEntry,
} from "../domain/vocabulary_contract";
import type {
  ConfirmVocabularySenseResult,
  CreateVocabularyEntryResult,
  DeleteVocabularyEntryResult,
  VocabularyApiFailure,
} from "../infrastructure/vocabulary_api";

export const VOCABULARY_QUEUE_DB_NAME = "lewo-vocabulary-offline";
export const VOCABULARY_QUEUE_DB_VERSION = 1;
export const VOCABULARY_QUEUE_STORE = "queues";

/** Spec Offline Behavior: queued operations expire after 7 days. */
export const QUEUED_SAVE_TTL_MS = 7 * 24 * 60 * 60 * 1000;
/** Backoff after the n-th retained attempt: base · 2^(n−1), capped. */
export const RETRY_BACKOFF_BASE_MS = 2_000;
export const RETRY_BACKOFF_MAX_MS = 10 * 60 * 1000;

/** The lookup to repeat when a queued operation is rejected or expires. */
export type LookupReference = { readonly language: LanguageTag; readonly form: string };

type QueuedOperationState = {
  readonly operationId: OperationId;
  /** Server-time estimate (ISO 8601) when the operation was queued. */
  readonly queuedAt: string;
  /** `queuedAt` + 7 days; the operation is dropped at or after this instant. */
  readonly expiresAt: string;
  /** Attempts that kept the operation queued. */
  readonly attempts: number;
  /** Earliest server-time instant of the next attempt; absent = now. */
  readonly nextAttemptAt?: string;
};

export type QueuedSave = QueuedOperationState & {
  readonly kind: "save";
  /** Typed form, kept so a rejected save can repeat its lookup. */
  readonly form: string;
  readonly request: CreateVocabularyEntryRequest;
};

/** Confirmation of a missing sense of a Draft entry (FR-019). */
export type QueuedConfirm = QueuedOperationState & {
  readonly kind: "confirm";
  readonly entryId: EntryId;
  readonly lookup: LookupReference;
  readonly request: ConfirmVocabularySenseRequest;
};

/** Deletion of an entry (FR-008); the request has no body. */
export type QueuedDelete = QueuedOperationState & {
  readonly kind: "delete";
  readonly entryId: EntryId;
};

export type QueuedOperation = QueuedSave | QueuedConfirm | QueuedDelete;

/** One account's queue; `operations` is in creation order. */
export type VocabularyQueueRecord = {
  readonly accountBindingId: string;
  readonly operations: readonly QueuedOperation[];
  /** Server time minus client time, learned from a fresh save. */
  readonly serverOffsetMs?: number;
};

export type VocabularyQueuePersistence = {
  read(accountBindingId: string): Promise<VocabularyQueueRecord | undefined>;
  /** Atomic read-modify-write of one account's record; `undefined` writes nothing. */
  update(
    accountBindingId: string,
    mutate: (record: VocabularyQueueRecord | undefined) => VocabularyQueueRecord | undefined,
  ): Promise<void>;
  /**
   * Atomically delete every record except that of `keepAccountBindingId`, or
   * every record when it is absent (FR-005).
   */
  deleteAllExcept(keepAccountBindingId?: string): Promise<void>;
};

export type SaveEntryInput = {
  readonly languageSetVersion: LanguageSetVersion;
  readonly typedLanguage: LanguageTag;
  readonly form: string;
  readonly conceptId: string;
  readonly selections: Readonly<Record<LanguageTag, string>>;
};

export type ConfirmSenseInput = {
  readonly entryId: EntryId;
  readonly language: LanguageTag;
  readonly senseId: SenseId;
  /** Typed language and form of the entry. */
  readonly lookup: LookupReference;
};

export type LookupChangeNotice = "language_set_changed" | "knowledge_changed";

export type SaveEntryOutcome =
  | {
      readonly kind: "saved";
      readonly operationId: OperationId;
      readonly entry: VocabularyEntry;
      readonly replayed: boolean;
    }
  | {
      readonly kind: "confirmed";
      readonly operationId: OperationId;
      readonly entry: VocabularyEntry;
    }
  /** The entry no longer exists for this user. */
  | {
      readonly kind: "deleted";
      readonly operationId: OperationId;
      readonly entryId: EntryId;
    }
  /** The entry is kept; `failure` is absent when the deletion expired unsent. */
  | {
      readonly kind: "delete_failed";
      readonly operationId: OperationId;
      readonly entryId: EntryId;
      readonly failure?: VocabularyApiFailure;
    }
  /** Still queued with the same id; the entry shows "saving" (FM-001). */
  | { readonly kind: "queued"; readonly operationId: OperationId }
  /** Nothing stored; repeat the lookup and show the notice (FM-002, FM-003). */
  | {
      readonly kind: "return_to_lookup";
      readonly operationId: OperationId;
      readonly notice: LookupChangeNotice;
      readonly messageId: `error.${LookupChangeNotice}`;
      readonly lookup: LookupReference;
    }
  /** Not retryable; removed from the queue. */
  | {
      readonly kind: "failed";
      readonly operationId: OperationId;
      readonly failure: VocabularyApiFailure;
    }
  /** Still unsent 7 days after it was queued; removed from the queue. */
  | {
      readonly kind: "expired";
      readonly operationId: OperationId;
      readonly lookup: LookupReference;
    };

export type SaveEntryService = {
  /** Queue a new save and replay the queue; returns this save's outcome. */
  save(input: SaveEntryInput): Promise<SaveEntryOutcome>;
  /** Queue a missing-sense confirmation and replay the queue, like `save`. */
  confirm(input: ConfirmSenseInput): Promise<SaveEntryOutcome>;
  /** Queue an entry deletion and replay the queue, like `save`. */
  delete(entryId: EntryId): Promise<SaveEntryOutcome>;
  /** Receive the outcomes of every replay; returns the unsubscribe function. */
  subscribe(listener: (outcome: SaveEntryOutcome) => void): () => void;
  /**
   * Replay due operations in creation order; stops at the first one that stays
   * queued or is still waiting for its backoff.
   */
  replay(): Promise<readonly SaveEntryOutcome[]>;
  pending(): Promise<readonly QueuedOperation[]>;
};

export type SaveEntryClock = { now(): Date };

export type SaveEntryServiceOptions = {
  readonly accountBindingId: string;
  readonly createEntry: (request: unknown) => Promise<CreateVocabularyEntryResult>;
  readonly confirmSense: (
    entryId: EntryId,
    request: unknown,
  ) => Promise<ConfirmVocabularySenseResult>;
  readonly deleteEntry: (
    entryId: EntryId,
    operationId: OperationId,
  ) => Promise<DeleteVocabularyEntryResult>;
  /** Called once for every outcome a replay produces. */
  readonly onOutcome?: (outcome: SaveEntryOutcome) => void;
  readonly persistence?: VocabularyQueuePersistence;
  readonly entropy?: OperationIdEntropy;
  /** Client clock; corrected to server time by the stored offset. */
  readonly clock?: SaveEntryClock;
};

const RETRYABLE_CODES = new Set(["rate_limited", "temporarily_unavailable"]);

function isRetryable(failure: VocabularyApiFailure): boolean {
  if (failure.reason === "api_error" && failure.error !== undefined) {
    return RETRYABLE_CODES.has(failure.error.code) || failure.error.context?.retryable === true;
  }
  // A non-contract error body from a gateway (e.g. 502 page) is transient.
  return failure.reason === "invalid_error" && (failure.status ?? 0) >= 500;
}

function lookupChange(failure: VocabularyApiFailure): LookupChangeNotice | undefined {
  const code = failure.reason === "api_error" ? failure.error?.code : undefined;
  if (code === "language_set_changed") {
    return "language_set_changed";
  }
  return code === "knowledge_changed" ? "knowledge_changed" : undefined;
}

export function retryBackoffMs(attempts: number): number {
  return Math.min(RETRY_BACKOFF_BASE_MS * 2 ** Math.max(attempts - 1, 0), RETRY_BACKOFF_MAX_MS);
}

function shiftIso(iso: string, deltaMs: number): string {
  return new Date(Date.parse(iso) + deltaMs).toISOString();
}

function lookupOf(op: QueuedSave | QueuedConfirm): LookupReference {
  return op.kind === "confirm"
    ? op.lookup
    : { language: op.request.typedLanguage, form: op.form };
}

/** Shift a queued operation's server-time instants by a change of clock offset. */
function rebase(op: QueuedOperation, deltaMs: number): QueuedOperation {
  if (deltaMs === 0) {
    return op;
  }
  return {
    ...op,
    queuedAt: shiftIso(op.queuedAt, deltaMs),
    expiresAt: shiftIso(op.expiresAt, deltaMs),
    ...(op.nextAttemptAt === undefined
      ? {}
      : { nextAttemptAt: shiftIso(op.nextAttemptAt, deltaMs) }),
  };
}

let dbPromise: Promise<IDBPDatabase> | undefined;

/** IndexedDB persistence (ADR-0005, pinned `idb`). */
export function createIdbVocabularyQueuePersistence(): VocabularyQueuePersistence {
  function open(): Promise<IDBPDatabase> {
    if (globalThis.indexedDB == null) {
      return Promise.reject(new Error("indexeddb_unavailable"));
    }
    dbPromise ??= openDB(VOCABULARY_QUEUE_DB_NAME, VOCABULARY_QUEUE_DB_VERSION, {
      upgrade(db) {
        if (!db.objectStoreNames.contains(VOCABULARY_QUEUE_STORE)) {
          db.createObjectStore(VOCABULARY_QUEUE_STORE, { keyPath: "accountBindingId" });
        }
      },
    });
    return dbPromise;
  }
  return {
    async read(accountBindingId) {
      const db = await open();
      return (await db.get(VOCABULARY_QUEUE_STORE, accountBindingId)) as
        | VocabularyQueueRecord
        | undefined;
    },
    async update(accountBindingId, mutate) {
      const db = await open();
      const tx = db.transaction(VOCABULARY_QUEUE_STORE, "readwrite");
      const store = tx.objectStore(VOCABULARY_QUEUE_STORE);
      const existing = (await store.get(accountBindingId)) as VocabularyQueueRecord | undefined;
      const next = mutate(existing);
      if (next !== undefined) {
        await store.put(structuredClone(next));
      }
      await tx.done;
    },
    async deleteAllExcept(keepAccountBindingId) {
      const db = await open();
      const tx = db.transaction(VOCABULARY_QUEUE_STORE, "readwrite");
      const store = tx.objectStore(VOCABULARY_QUEUE_STORE);
      if (keepAccountBindingId === undefined) {
        await store.clear();
      } else {
        for (const key of await store.getAllKeys()) {
          if (key !== keepAccountBindingId) {
            await store.delete(key);
          }
        }
      }
      await tx.done;
    },
  };
}

/**
 * Delete every vocabulary queue in this browser when the person signs out
 * (FR-004). Any failure becomes a rejection; callers must not wait for it.
 */
export async function deleteVocabularyQueues(
  persistence: VocabularyQueuePersistence = createIdbVocabularyQueuePersistence(),
): Promise<void> {
  await persistence.deleteAllExcept();
}

type DrainResult = {
  readonly outcomes: readonly SaveEntryOutcome[];
  /** The queue still holds a save that is not yet due or stayed queued. */
  readonly halted: boolean;
};

export function createSaveEntryService(options: SaveEntryServiceOptions): SaveEntryService {
  const { accountBindingId, createEntry, confirmSense, deleteEntry, entropy, onOutcome } = options;
  const persistence = options.persistence ?? createIdbVocabularyQueuePersistence();
  const clock = options.clock ?? { now: () => new Date() };
  const listeners = new Set<(outcome: SaveEntryOutcome) => void>();
  let running: Promise<DrainResult> | undefined;

  function serverNow(record: VocabularyQueueRecord | undefined): number {
    return clock.now().getTime() + (record?.serverOffsetMs ?? 0);
  }

  /** Change the existing record; a deleted record stays deleted (FR-005). */
  function updateRecord(
    mutate: (record: VocabularyQueueRecord) => VocabularyQueueRecord,
  ): Promise<void> {
    return persistence.update(accountBindingId, (record) =>
      record === undefined ? undefined : mutate(record),
    );
  }

  async function removeSaved(op: QueuedOperation, entry: VocabularyEntry, replayed: boolean) {
    const createdAt = Date.parse(entry.createdAt);
    // Only a fresh commit's createdAt is "now" on the server.
    const offset = !replayed && Number.isFinite(createdAt) ? createdAt - clock.now().getTime() : undefined;
    await updateRecord((record) => {
      const operations = record.operations.filter((queued) => queued.operationId !== op.operationId);
      if (offset === undefined) {
        return { ...record, operations };
      }
      // Re-express stored instants in the new estimate so each save keeps
      // exactly its 7-day retention and backoff across calibration.
      const delta = offset - (record.serverOffsetMs ?? 0);
      return {
        ...record,
        operations: operations.map((queued) => rebase(queued, delta)),
        serverOffsetMs: offset,
      };
    });
  }

  async function remove(operationId: OperationId): Promise<void> {
    await updateRecord((record) => ({
      ...record,
      operations: record.operations.filter((op) => op.operationId !== operationId),
    }));
  }

  /** Keep the operation queued with the same id and schedule its next attempt. */
  async function retain(op: QueuedOperation): Promise<SaveEntryOutcome> {
    await updateRecord((record) => {
      const now = serverNow(record);
      return {
        ...record,
        operations: record.operations.map((queued) => {
          if (queued.operationId !== op.operationId) {
            return queued;
          }
          const attempts = queued.attempts + 1;
          return {
            ...queued,
            attempts,
            nextAttemptAt: new Date(now + retryBackoffMs(attempts)).toISOString(),
          };
        }),
      };
    });
    return { kind: "queued", operationId: op.operationId };
  }

  async function sendDelete(op: QueuedDelete): Promise<SaveEntryOutcome> {
    const { operationId, entryId } = op;
    let result: DeleteVocabularyEntryResult;
    try {
      result = await deleteEntry(entryId, operationId);
    } catch {
      return retain(op);
    }
    if (!result.ok && isRetryable(result)) {
      return retain(op);
    }
    await remove(operationId);
    if (result.ok || (result.reason === "api_error" && result.error?.code === "not_found")) {
      return { kind: "deleted", operationId, entryId };
    }
    return { kind: "delete_failed", operationId, entryId, failure: result };
  }

  async function send(op: QueuedOperation): Promise<SaveEntryOutcome> {
    if (op.kind === "delete") {
      return sendDelete(op);
    }
    let result:
      | { readonly ok: true; readonly entry: VocabularyEntry; readonly replayed?: boolean }
      | VocabularyApiFailure;
    try {
      result =
        op.kind === "confirm"
          ? await confirmSense(op.entryId, op.request)
          : await createEntry(op.request);
    } catch {
      // Network loss, lost response body or auth pause: same id (FM-001).
      return retain(op);
    }
    if (result.ok && op.kind === "confirm") {
      // The entry's createdAt is its save time, so it never calibrates the clock.
      await remove(op.operationId);
      return { kind: "confirmed", operationId: op.operationId, entry: result.entry };
    }
    if (result.ok) {
      const replayed = result.replayed === true;
      await removeSaved(op, result.entry, replayed);
      return { kind: "saved", operationId: op.operationId, entry: result.entry, replayed };
    }
    if (isRetryable(result)) {
      return retain(op);
    }
    await remove(op.operationId);
    const notice = lookupChange(result);
    if (notice !== undefined) {
      return {
        kind: "return_to_lookup",
        operationId: op.operationId,
        notice,
        messageId: `error.${notice}`,
        lookup: lookupOf(op),
      };
    }
    return { kind: "failed", operationId: op.operationId, failure: result };
  }

  /** Atomically drop expired operations; returns them and the remaining head. */
  async function takeHead(): Promise<{
    expired: readonly QueuedOperation[];
    head: QueuedOperation | undefined;
    now: number;
  }> {
    let expired: QueuedOperation[] = [];
    let head: QueuedOperation | undefined;
    let now = 0;
    await updateRecord((record) => {
      now = serverNow(record);
      expired = record.operations.filter((op) => Date.parse(op.expiresAt) <= now);
      const live = record.operations.filter((op) => !expired.includes(op));
      head = live[0];
      return { ...record, operations: live };
    });
    return { expired, head, now };
  }

  async function drain(): Promise<DrainResult> {
    const outcomes: SaveEntryOutcome[] = [];
    const emit = (outcome: SaveEntryOutcome) => {
      outcomes.push(outcome);
      onOutcome?.(outcome);
      listeners.forEach((listener) => listener(outcome));
    };
    for (;;) {
      const { expired, head, now } = await takeHead();
      for (const op of expired) {
        const { operationId } = op;
        emit(
          op.kind === "delete"
            ? { kind: "delete_failed", operationId, entryId: op.entryId }
            : { kind: "expired", operationId, lookup: lookupOf(op) },
        );
      }
      if (head === undefined) {
        return { outcomes, halted: false };
      }
      if (head.nextAttemptAt !== undefined && Date.parse(head.nextAttemptAt) > now) {
        return { outcomes, halted: true };
      }
      const outcome = await send(head);
      emit(outcome);
      if (outcome.kind === "queued") {
        return { outcomes, halted: true };
      }
    }
  }

  function run(): Promise<DrainResult> {
    running ??= drain().finally(() => {
      running = undefined;
    });
    return running;
  }

  /** Queue a new operation and replay the queue; returns its own outcome. */
  async function submit(
    build: (state: QueuedOperationState) => QueuedOperation,
  ): Promise<SaveEntryOutcome> {
    const operationId = createOperationId(entropy);
    // Only a new operation creates the record.
    await persistence.update(accountBindingId, (existing) => {
      const record = existing ?? { accountBindingId, operations: [] };
      const queuedAt = serverNow(record);
      const op = build({
        operationId,
        queuedAt: new Date(queuedAt).toISOString(),
        expiresAt: new Date(queuedAt + QUEUED_SAVE_TTL_MS).toISOString(),
        attempts: 0,
      });
      return { ...record, operations: [...record.operations, op] };
    });
    // A replay already in flight may have read the queue before this operation.
    let result = await run();
    let own = result.outcomes.find((outcome) => outcome.operationId === operationId);
    if (own === undefined && !result.halted) {
      result = await run();
      own = result.outcomes.find((outcome) => outcome.operationId === operationId);
    }
    return own ?? { kind: "queued", operationId };
  }

  return {
    save(input) {
      return submit((state) => ({
        ...state,
        kind: "save",
        form: input.form,
        request: {
          operationId: state.operationId,
          languageSetVersion: input.languageSetVersion,
          typedLanguage: input.typedLanguage,
          conceptId: input.conceptId,
          selections: { ...input.selections },
        },
      }));
    },
    confirm(input) {
      return submit((state) => ({
        ...state,
        kind: "confirm",
        entryId: input.entryId,
        lookup: { ...input.lookup },
        request: {
          operationId: state.operationId,
          language: input.language,
          senseId: input.senseId,
        },
      }));
    },
    delete(entryId) {
      return submit((state) => ({ ...state, kind: "delete", entryId }));
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    async replay() {
      return (await run()).outcomes;
    },
    async pending() {
      return (await persistence.read(accountBindingId))?.operations ?? [];
    },
  };
}
