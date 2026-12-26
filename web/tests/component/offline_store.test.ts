import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  createOfflineStore,
  partitionKeysEqual,
  type OfflinePartitionKey,
  type PartitionPersistence,
} from "@/features/onboarding/infrastructure/offline_store";
import {
  CATALOGUE_PROFILE_REQUEST,
  withCatalogueScreen,
} from "./catalogue_options";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

const PARTITION_A: OfflinePartitionKey = {
  accountBindingId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
  onboardingSessionId: "00000000-0000-4000-8000-000000000005",
};

const PARTITION_B: OfflinePartitionKey = {
  accountBindingId: "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
  onboardingSessionId: "00000000-0000-4000-8000-000000000015",
};

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

function cloneJson<T>(value: T): T {
  return structuredClone(value);
}

function createMemoryPersistence(): PartitionPersistence {
  type StoredRecord = NonNullable<
    Awaited<ReturnType<PartitionPersistence["get"]>>
  >;
  const records = new Map<string, StoredRecord>();
  let lock: Promise<void> = Promise.resolve();

  function keyOf(key: OfflinePartitionKey): string {
    return `${key.accountBindingId}\u0000${key.onboardingSessionId}`;
  }

  function withLock<T>(fn: () => T): Promise<T> {
    const run = lock.then(fn, fn);
    lock = run.then(
      () => undefined,
      () => undefined,
    );
    return run;
  }

  return {
    get(key) {
      return withLock(() => {
        const record = records.get(keyOf(key));
        return record === undefined ? undefined : structuredClone(record);
      });
    },
    put(record) {
      return withLock(() => {
        records.set(
          keyOf({
            accountBindingId: record.accountBindingId,
            onboardingSessionId: record.onboardingSessionId,
          }),
          structuredClone(record),
        );
      });
    },
    delete(key) {
      return withLock(() => {
        records.delete(keyOf(key));
      });
    },
    update(key, mutate) {
      return withLock(() => {
        const existing = records.get(keyOf(key));
        const result = mutate(
          existing === undefined ? undefined : structuredClone(existing),
        );
        if (result.ok && result.value !== undefined) {
          records.set(keyOf(key), structuredClone(result.value));
        }
        return result;
      });
    },
  };
}

function createStore(persistence = createMemoryPersistence()) {
  return createOfflineStore({ persistence });
}

function documentFor(key: OfflinePartitionKey): Record<string, unknown> {
  const document = withCatalogueScreen(
    cloneJson(readFixture("screen-document/guided-assigned-with-timing-anchor.json")),
  );
  document.accountBindingId = key.accountBindingId;
  document.onboardingSessionId = key.onboardingSessionId;
  return document;
}

function mutationFor(key: OfflinePartitionKey): Record<string, unknown> {
  const request = cloneJson(
    readFixture("mutations/request-valid.json"),
  ) as Record<string, unknown>;
  Object.assign(request, cloneJson(CATALOGUE_PROFILE_REQUEST));
  request.onboardingSessionId = key.onboardingSessionId;
  return request;
}

function startedEventFor(key: OfflinePartitionKey): Record<string, unknown> {
  const event = cloneJson(
    readFixture("events/onboarding-started.json"),
  ) as Record<string, unknown>;
  event.onboardingSessionId = key.onboardingSessionId;
  return event;
}

function exposureEventFor(key: OfflinePartitionKey): Record<string, unknown> {
  const event = cloneJson(
    readFixture("events/experiment-variant-rendered.json"),
  ) as Record<string, unknown>;
  event.onboardingSessionId = key.onboardingSessionId;
  return event;
}

describe("offline partition store", () => {
  it("stores document, catalogue, one pending mutation, timing anchor, and the related exposure", async () => {
    const store = createStore();
    const opened = await store.open(PARTITION_A);
    expect(opened.ok).toBe(true);

    const storedDocument = await store.putDocument(documentFor(PARTITION_A));
    expect(storedDocument).toEqual({ ok: true });

    const storedMutation = await store.putPendingMutation(mutationFor(PARTITION_A));
    expect(storedMutation).toEqual({ ok: true });

    const storedExposure = await store.putEvent(exposureEventFor(PARTITION_A), {
      attemptCount: 1,
    });
    expect(storedExposure).toEqual({ ok: true });

    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (!snapshot.ok) {
      return;
    }
    expect(partitionKeysEqual(snapshot.value.key, PARTITION_A)).toBe(true);
    expect(snapshot.value.document).toMatchObject({
      accountBindingId: PARTITION_A.accountBindingId,
      onboardingSessionId: PARTITION_A.onboardingSessionId,
    });
    expect(snapshot.value.catalogue).toMatchObject({
      snapshotId: "00000000-0000-4000-8000-000000000010",
    });
    expect(snapshot.value.timingAnchor).toEqual({
      anchorId: "00000000-0000-4000-8000-000000000012",
      anchoredAt: "2026-07-20T12:00:00Z",
      expiresAt: "2026-07-27T12:00:00Z",
      token: "opaque-timing-token-v1-fixture",
    });
    expect(snapshot.value.pendingMutation?.operationId).toBe(
      "00000000-0000-4000-8000-000000000003",
    );
    expect(snapshot.value.pendingMutation?.operationExpiresAt).toBe(
      "2026-07-27T12:00:00Z",
    );
    expect(snapshot.value.pendingMutation?.request).not.toHaveProperty(
      "productUserId",
    );
    expect(snapshot.value.pendingMutation?.request).not.toHaveProperty(
      "accountBindingId",
    );
    expect(snapshot.value.pendingEvent?.eventId).toBe(
      "00000000-0000-4000-8000-000000000021",
    );
    expect(snapshot.value.pendingEvent?.event.eventType).toBe(
      "experiment_variant_rendered",
    );
    expect(snapshot.value.pendingEvent?.attemptCount).toBe(1);
    expect(snapshot.value.pendingEvent?.deadline).toBe("2026-07-27T12:00:00Z");
  });

  it("isolates partitions by (AccountBindingId, OnboardingSessionId)", async () => {
    const persistence = createMemoryPersistence();
    const storeA = createStore(persistence);
    const storeB = createStore(persistence);

    expect((await storeA.open(PARTITION_A)).ok).toBe(true);
    expect((await storeA.putDocument(documentFor(PARTITION_A))).ok).toBe(true);
    expect((await storeA.putPendingMutation(mutationFor(PARTITION_A))).ok).toBe(
      true,
    );

    expect((await storeB.open(PARTITION_B)).ok).toBe(true);
    expect((await storeB.putDocument(documentFor(PARTITION_B))).ok).toBe(true);

    const readA = await storeA.read();
    const readB = await storeB.read();
    expect(readA.ok).toBe(true);
    expect(readB.ok).toBe(true);
    if (!readA.ok || !readB.ok) {
      return;
    }
    expect(readA.value.pendingMutation).toBeDefined();
    expect(readB.value.pendingMutation).toBeUndefined();
    expect(readA.value.document?.accountBindingId).toBe(
      PARTITION_A.accountBindingId,
    );
    expect(readB.value.document?.accountBindingId).toBe(
      PARTITION_B.accountBindingId,
    );
  });

  it("rejects a second pending mutation with a different OperationId (FR-OFF-009)", async () => {
    const store = createStore();
    expect((await store.open(PARTITION_A)).ok).toBe(true);
    expect((await store.putDocument(documentFor(PARTITION_A))).ok).toBe(true);
    expect((await store.putPendingMutation(mutationFor(PARTITION_A))).ok).toBe(
      true,
    );

    const second = mutationFor(PARTITION_A);
    second.operationId = "00000000-0000-4000-8000-000000000099";
    const result = await store.putPendingMutation(second);
    expect(result).toEqual({ ok: false, reason: "partition_mismatch" });
  });

  it("replaces the single pending mutation when the OperationId matches", async () => {
    const store = createStore();
    expect((await store.open(PARTITION_A)).ok).toBe(true);
    expect((await store.putDocument(documentFor(PARTITION_A))).ok).toBe(true);
    expect((await store.putPendingMutation(mutationFor(PARTITION_A))).ok).toBe(
      true,
    );

    const retry = mutationFor(PARTITION_A);
    retry.targetLanguageOptionIds = ["sr-Cyrl"];
    expect((await store.putPendingMutation(retry)).ok).toBe(true);

    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (!snapshot.ok) {
      return;
    }
    expect(snapshot.value.pendingMutation?.request.targetLanguageOptionIds).toEqual(
      ["sr-Cyrl"],
    );
  });

  it("rejects ProductUserId, Firebase UID, and authentication JWTs (ADR-0005/0007)", async () => {
    const store = createStore();
    expect((await store.open(PARTITION_A)).ok).toBe(true);

    const withProductUser = documentFor(PARTITION_A);
    withProductUser.productUserId = "11111111-1111-4111-8111-111111111111";
    expect(await store.putDocument(withProductUser)).toEqual({
      ok: false,
      reason: "forbidden_payload",
    });

    const withFirebase = documentFor(PARTITION_A);
    withFirebase.firebaseUid = "firebase-uid-must-not-be-stored";
    expect(await store.putDocument(withFirebase)).toEqual({
      ok: false,
      reason: "forbidden_payload",
    });

    expect((await store.putDocument(documentFor(PARTITION_A))).ok).toBe(true);

    const withJwt = mutationFor(PARTITION_A);
    withJwt.idToken = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.e30.signature";
    expect(await store.putPendingMutation(withJwt)).toEqual({
      ok: false,
      reason: "forbidden_payload",
    });

    const withRefresh = startedEventFor(PARTITION_A);
    withRefresh.refreshToken = "refresh-token-must-not-be-stored";
    expect(await store.putEvent(withRefresh)).toEqual({
      ok: false,
      reason: "forbidden_payload",
    });

    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (!snapshot.ok) {
      return;
    }
    expect(JSON.stringify(snapshot.value)).not.toContain("productUserId");
    expect(JSON.stringify(snapshot.value)).not.toContain("firebaseUid");
    expect(JSON.stringify(snapshot.value)).not.toContain("idToken");
    expect(JSON.stringify(snapshot.value)).not.toContain("refreshToken");
  });

  it("keeps the opaque timing-anchor token and does not treat it as a bearer JWT", async () => {
    const store = createStore();
    expect((await store.open(PARTITION_A)).ok).toBe(true);
    expect((await store.putDocument(documentFor(PARTITION_A))).ok).toBe(true);

    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (!snapshot.ok) {
      return;
    }
    expect(snapshot.value.timingAnchor?.token).toBe(
      "opaque-timing-token-v1-fixture",
    );
  });

  it("closes the open handle without deleting persisted partition data", async () => {
    const persistence = createMemoryPersistence();
    const store = createStore(persistence);
    expect((await store.open(PARTITION_A)).ok).toBe(true);
    expect((await store.putDocument(documentFor(PARTITION_A))).ok).toBe(true);
    store.close();
    expect(store.currentKey()).toBeUndefined();
    expect(await store.read()).toEqual({
      ok: false,
      reason: "partition_closed",
    });

    const reopened = await store.open(PARTITION_A);
    expect(reopened.ok).toBe(true);
    if (!reopened.ok) {
      return;
    }
    expect(reopened.value.document?.screenDocumentId).toBe(
      "00000000-0000-4000-8000-000000000004",
    );
  });

  it("hides a partition until a later open after online re-resolution", async () => {
    const store = createStore();
    expect((await store.open(PARTITION_A)).ok).toBe(true);
    expect((await store.putDocument(documentFor(PARTITION_A))).ok).toBe(true);
    expect((await store.hide(PARTITION_A)).ok).toBe(true);
    expect(store.currentKey()).toBeUndefined();
    expect(await store.read()).toEqual({
      ok: false,
      reason: "partition_closed",
    });

    const revealed = await store.open(PARTITION_A);
    expect(revealed.ok).toBe(true);
    if (!revealed.ok) {
      return;
    }
    expect(revealed.value.hidden).toBe(false);
    expect(revealed.value.document?.accountBindingId).toBe(
      PARTITION_A.accountBindingId,
    );
  });

  it("rejects a document whose binding or session does not match the open partition", async () => {
    const store = createStore();
    expect((await store.open(PARTITION_A)).ok).toBe(true);
    const mismatched = documentFor(PARTITION_B);
    expect(await store.putDocument(mismatched)).toEqual({
      ok: false,
      reason: "partition_mismatch",
    });
  });

  it("fails closed when IndexedDB is unavailable on the default persistence path", async () => {
    const store = createOfflineStore();
    const opened = await store.open(PARTITION_A);
    expect(opened).toEqual({
      ok: false,
      reason: "indexeddb_unavailable",
    });
  });

  it("rejects non-exposure events instead of retaining a generic event queue (ADR-0005)", async () => {
    const store = createStore();
    expect((await store.open(PARTITION_A)).ok).toBe(true);
    expect((await store.putDocument(documentFor(PARTITION_A))).ok).toBe(true);

    expect(await store.putEvent(startedEventFor(PARTITION_A))).toEqual({
      ok: false,
      reason: "unrelated_event",
    });

    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (!snapshot.ok) {
      return;
    }
    expect(snapshot.value.pendingEvent).toBeUndefined();
  });

  it("requires a cached document before persisting the related exposure", async () => {
    const store = createStore();
    expect((await store.open(PARTITION_A)).ok).toBe(true);
    expect(await store.putEvent(exposureEventFor(PARTITION_A))).toEqual({
      ok: false,
      reason: "document_required",
    });
  });

  it("rejects an exposure that does not bind to the cached document, operation, correlation, or anchor", async () => {
    const store = createStore();
    expect((await store.open(PARTITION_A)).ok).toBe(true);
    expect((await store.putDocument(documentFor(PARTITION_A))).ok).toBe(true);

    const mismatchedDocument = exposureEventFor(PARTITION_A);
    mismatchedDocument.screenDocumentId = "00000000-0000-4000-8000-000000000099";
    expect(await store.putEvent(mismatchedDocument)).toEqual({
      ok: false,
      reason: "partition_mismatch",
    });

    const mismatchedOperation = exposureEventFor(PARTITION_A);
    mismatchedOperation.operationId = "00000000-0000-4000-8000-000000000099";
    expect(await store.putEvent(mismatchedOperation)).toEqual({
      ok: false,
      reason: "partition_mismatch",
    });

    const mismatchedCorrelation = exposureEventFor(PARTITION_A);
    mismatchedCorrelation.correlationId = "00000000-0000-4000-8000-000000000099";
    expect(await store.putEvent(mismatchedCorrelation)).toEqual({
      ok: false,
      reason: "partition_mismatch",
    });

    const mismatchedAnchor = exposureEventFor(PARTITION_A);
    const renderEvidence = mismatchedAnchor.renderEvidence as Record<string, unknown>;
    const timing = cloneJson(renderEvidence.timing) as Record<string, unknown>;
    timing.anchorId = "00000000-0000-4000-8000-000000000099";
    renderEvidence.timing = timing;
    expect(await store.putEvent(mismatchedAnchor)).toEqual({
      ok: false,
      reason: "partition_mismatch",
    });
  });

  it("rejects a second distinct exposure eventId in the single pending-event slot (ADR-0005)", async () => {
    const store = createStore();
    expect((await store.open(PARTITION_A)).ok).toBe(true);
    expect((await store.putDocument(documentFor(PARTITION_A))).ok).toBe(true);
    expect((await store.putEvent(exposureEventFor(PARTITION_A))).ok).toBe(true);

    const second = exposureEventFor(PARTITION_A);
    second.eventId = "00000000-0000-4000-8000-000000000022";
    expect(await store.putEvent(second)).toEqual({
      ok: false,
      reason: "event_slot_occupied",
    });

    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (!snapshot.ok) {
      return;
    }
    expect(snapshot.value.pendingEvent?.eventId).toBe(
      "00000000-0000-4000-8000-000000000021",
    );
  });

  it("rejects a competing distinct exposure as event_slot_occupied under concurrent writers", async () => {
    const persistence = createMemoryPersistence();
    const first = createStore(persistence);
    const second = createStore(persistence);
    expect((await first.open(PARTITION_A)).ok).toBe(true);
    expect((await first.putDocument(documentFor(PARTITION_A))).ok).toBe(true);
    expect((await second.open(PARTITION_A)).ok).toBe(true);

    const firstEvent = exposureEventFor(PARTITION_A);
    const competing = exposureEventFor(PARTITION_A);
    competing.eventId = "00000000-0000-4000-8000-000000000022";

    const [firstResult, secondResult] = await Promise.all([
      first.putEvent(firstEvent),
      second.putEvent(competing),
    ]);

    const outcomes = [firstResult, secondResult];
    expect(outcomes.filter((result) => result.ok)).toHaveLength(1);
    expect(
      outcomes.filter(
        (result) => !result.ok && result.reason === "event_slot_occupied",
      ),
    ).toHaveLength(1);

    const snapshot = await first.read();
    expect(snapshot.ok).toBe(true);
    if (!snapshot.ok) {
      return;
    }
    const acceptedEventId = firstResult.ok
      ? firstEvent.eventId
      : competing.eventId;
    expect(snapshot.value.pendingEvent?.eventId).toBe(acceptedEventId);
  });

  it("clears the pending mutation and related exposure when a replacement document has a different operationId", async () => {
    const store = createStore();
    expect((await store.open(PARTITION_A)).ok).toBe(true);
    expect((await store.putDocument(documentFor(PARTITION_A))).ok).toBe(true);
    expect((await store.putPendingMutation(mutationFor(PARTITION_A))).ok).toBe(
      true,
    );
    expect((await store.putEvent(exposureEventFor(PARTITION_A))).ok).toBe(true);

    const replacement = documentFor(PARTITION_A);
    replacement.operationId = "00000000-0000-4000-8000-000000000099";
    expect(await store.putDocument(replacement)).toEqual({ ok: true });

    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (!snapshot.ok) {
      return;
    }
    expect(snapshot.value.document?.operationId).toBe(
      "00000000-0000-4000-8000-000000000099",
    );
    expect(snapshot.value.pendingMutation).toBeUndefined();
    expect(snapshot.value.pendingEvent).toBeUndefined();
  });

  it("keeps a matching pending mutation when the replacement document retains the same operationId", async () => {
    const store = createStore();
    expect((await store.open(PARTITION_A)).ok).toBe(true);
    expect((await store.putDocument(documentFor(PARTITION_A))).ok).toBe(true);
    expect((await store.putPendingMutation(mutationFor(PARTITION_A))).ok).toBe(
      true,
    );

    expect((await store.putDocument(documentFor(PARTITION_A))).ok).toBe(true);

    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (!snapshot.ok) {
      return;
    }
    expect(snapshot.value.pendingMutation?.operationId).toBe(
      "00000000-0000-4000-8000-000000000003",
    );
  });

  it("clears pending exposure and mutation slots independently (T226)", async () => {
    const store = createStore();
    expect((await store.open(PARTITION_A)).ok).toBe(true);
    expect((await store.putDocument(documentFor(PARTITION_A))).ok).toBe(true);
    expect((await store.putPendingMutation(mutationFor(PARTITION_A))).ok).toBe(
      true,
    );
    expect((await store.putEvent(exposureEventFor(PARTITION_A))).ok).toBe(true);

    expect(await store.clearPendingEvent()).toEqual({ ok: true });
    const afterEvent = await store.read();
    expect(afterEvent.ok).toBe(true);
    if (afterEvent.ok) {
      expect(afterEvent.value.pendingEvent).toBeUndefined();
      expect(afterEvent.value.pendingMutation?.operationId).toBe(
        "00000000-0000-4000-8000-000000000003",
      );
      expect(afterEvent.value.document?.screenDocumentId).toBeDefined();
    }

    expect(await store.clearPendingMutation()).toEqual({ ok: true });
    const afterMutation = await store.read();
    expect(afterMutation.ok).toBe(true);
    if (afterMutation.ok) {
      expect(afterMutation.value.pendingMutation).toBeUndefined();
      expect(afterMutation.value.document?.screenDocumentId).toBeDefined();
    }
  });

  it("compare-and-increments persisted exposure attemptCount under concurrent reservations (T226)", async () => {
    const persistence = createMemoryPersistence();
    const first = createStore(persistence);
    const second = createStore(persistence);
    expect((await first.open(PARTITION_A)).ok).toBe(true);
    expect((await first.putDocument(documentFor(PARTITION_A))).ok).toBe(true);
    expect(
      (await first.putEvent(exposureEventFor(PARTITION_A), { attemptCount: 0 }))
        .ok,
    ).toBe(true);
    expect((await second.open(PARTITION_A)).ok).toBe(true);

    const eventId = "00000000-0000-4000-8000-000000000021";
    const overlapping = Array.from({ length: 12 }, (_, index) =>
      (index % 2 === 0 ? first : second).reserveExposureAttempt(eventId),
    );
    const results = await Promise.all(overlapping);

    const reserved = results.flatMap((result) =>
      result.ok ? [result.value.attemptCount] : [],
    );
    reserved.sort((left, right) => left - right);
    expect(reserved).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    expect(
      results.filter(
        (result) => !result.ok && result.reason === "invalid_event",
      ),
    ).toHaveLength(2);

    const snapshot = await first.read();
    expect(snapshot.ok).toBe(true);
    if (snapshot.ok) {
      expect(snapshot.value.pendingEvent?.attemptCount).toBe(10);
    }

    expect(await first.reserveExposureAttempt(eventId)).toEqual({
      ok: false,
      reason: "invalid_event",
    });
    expect(await first.releaseExposureAttempt(eventId, 10)).toEqual({ ok: true });
    const released = await first.read();
    expect(released.ok).toBe(true);
    if (released.ok) {
      expect(released.value.pendingEvent?.attemptCount).toBe(9);
    }
  });
});
