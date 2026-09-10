import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { createAccountGuard } from "@/features/onboarding/application/account_guard";
import {
  createOfflineStore,
  type OfflinePartitionKey,
  type PartitionPersistence,
} from "@/features/onboarding/infrastructure/offline_store";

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

function documentFor(key: OfflinePartitionKey): Record<string, unknown> {
  const document = cloneJson(
    readFixture("screen-document/guided-assigned-with-timing-anchor.json"),
  ) as Record<string, unknown>;
  document.accountBindingId = key.accountBindingId;
  document.onboardingSessionId = key.onboardingSessionId;
  return document;
}

function mutationFor(key: OfflinePartitionKey): Record<string, unknown> {
  const request = cloneJson(
    readFixture("mutations/request-valid.json"),
  ) as Record<string, unknown>;
  request.onboardingSessionId = key.onboardingSessionId;
  return request;
}

async function primedStore(
  persistence = createMemoryPersistence(),
  key: OfflinePartitionKey = PARTITION_A,
) {
  const store = createOfflineStore({ persistence });
  expect((await store.open(key)).ok).toBe(true);
  expect((await store.putDocument(documentFor(key))).ok).toBe(true);
  expect((await store.putPendingMutation(mutationFor(key))).ok).toBe(true);
  return { store, persistence };
}

describe("account-switch cleanup", () => {
  it("keeps the open partition and pending mutation when online re-resolution returns the same binding", async () => {
    const { store } = await primedStore();
    const guard = createAccountGuard({ store });

    const applied = await guard.applyOnlineResolution(documentFor(PARTITION_A));
    expect(applied).toEqual({
      ok: true,
      action: "unchanged",
      currentKey: PARTITION_A,
    });
    expect(guard.maySubmitPendingMutation()).toBe(true);

    const revealed = await guard.revealSnapshot();
    expect(revealed.ok).toBe(true);
    if (!revealed.ok) {
      return;
    }
    expect(revealed.value.pendingMutation?.operationId).toBe(
      "00000000-0000-4000-8000-000000000003",
    );
  });

  it("closes and hides the old partition immediately when online re-resolution returns a different binding", async () => {
    const persistence = createMemoryPersistence();
    const { store } = await primedStore(persistence);
    const observer = createOfflineStore({ persistence });
    expect((await observer.open(PARTITION_A)).ok).toBe(true);

    const guard = createAccountGuard({ store });
    const applied = await guard.applyOnlineResolution(documentFor(PARTITION_B));
    expect(applied).toEqual({
      ok: true,
      action: "switched",
      currentKey: PARTITION_B,
    });
    expect(store.currentKey()).toEqual(PARTITION_B);

    expect(await observer.read()).toEqual({
      ok: false,
      reason: "partition_hidden",
    });

    const revealed = await guard.revealSnapshot();
    expect(revealed.ok).toBe(true);
    if (!revealed.ok) {
      return;
    }
    expect(revealed.value.key).toEqual(PARTITION_B);
    expect(revealed.value.pendingMutation).toBeUndefined();
    expect(revealed.value.pendingEvent).toBeUndefined();
    expect(revealed.value.document).toBeUndefined();
  });

  it("does not copy or merge pending values into the newly resolved partition", async () => {
    const { store } = await primedStore();
    const guard = createAccountGuard({ store });
    expect((await guard.applyOnlineResolution(documentFor(PARTITION_B))).ok).toBe(
      true,
    );

    const revealed = await guard.revealSnapshot();
    expect(revealed.ok).toBe(true);
    if (!revealed.ok) {
      return;
    }
    expect(revealed.value.pendingMutation).toBeUndefined();
    expect(revealed.value.document).toBeUndefined();
  });

  it("closes and hides the prior partition when the authenticated principal is uncertain", async () => {
    const persistence = createMemoryPersistence();
    const { store } = await primedStore(persistence);
    const observer = createOfflineStore({ persistence });
    expect((await observer.open(PARTITION_A)).ok).toBe(true);

    const guard = createAccountGuard({ store });
    expect(await guard.markPrincipalUncertain()).toEqual({
      ok: true,
      action: "closed_hidden",
    });
    expect(store.currentKey()).toBeUndefined();
    expect(guard.maySubmitPendingMutation()).toBe(false);
    expect(await guard.revealSnapshot()).toEqual({
      ok: false,
      reason: "principal_uncertain",
    });
    expect(await observer.read()).toEqual({
      ok: false,
      reason: "partition_hidden",
    });
  });

  it("unhides the original partition only after online re-resolution of the same binding", async () => {
    const { store } = await primedStore();
    const guard = createAccountGuard({ store });
    expect((await guard.markPrincipalUncertain()).ok).toBe(true);
    expect(guard.maySubmitPendingMutation()).toBe(false);

    const applied = await guard.applyOnlineResolution(documentFor(PARTITION_A));
    expect(applied).toEqual({
      ok: true,
      action: "opened",
      currentKey: PARTITION_A,
    });
    expect(guard.maySubmitPendingMutation()).toBe(true);

    const revealed = await guard.revealSnapshot();
    expect(revealed.ok).toBe(true);
    if (!revealed.ok) {
      return;
    }
    expect(revealed.value.pendingMutation?.operationId).toBe(
      "00000000-0000-4000-8000-000000000003",
    );
  });

  it("refuses to expose or submit a hidden partition even if the store handle is reopened without online re-resolution", async () => {
    const { store } = await primedStore();
    const guard = createAccountGuard({ store });
    expect((await guard.applyOnlineResolution(documentFor(PARTITION_B))).ok).toBe(
      true,
    );

    expect((await store.open(PARTITION_A)).ok).toBe(true);
    expect(store.currentKey()).toEqual(PARTITION_A);
    expect(guard.maySubmitPendingMutation()).toBe(false);
    expect(await guard.revealSnapshot()).toEqual({
      ok: false,
      reason: "online_resolution_required",
    });
  });

  it("does not invent a binding from an invalid document and leaves the open partition in place", async () => {
    const { store } = await primedStore();
    const guard = createAccountGuard({ store });
    expect((await guard.applyOnlineResolution(documentFor(PARTITION_A))).ok).toBe(
      true,
    );

    const applied = await guard.applyOnlineResolution({
      accountBindingId: PARTITION_B.accountBindingId,
    });
    expect(applied.ok).toBe(false);
    if (applied.ok) {
      return;
    }
    expect(applied.reason).toBe("invalid_document");
    expect(store.currentKey()).toEqual(PARTITION_A);
    expect(guard.maySubmitPendingMutation()).toBe(true);

    const revealed = await guard.revealSnapshot();
    expect(revealed.ok).toBe(true);
    if (!revealed.ok) {
      return;
    }
    expect(revealed.value.key).toEqual(PARTITION_A);
    expect(revealed.value.pendingMutation?.operationId).toBe(
      "00000000-0000-4000-8000-000000000003",
    );
  });

  it("opens a resolved partition when none is currently open", async () => {
    const store = createOfflineStore({ persistence: createMemoryPersistence() });
    const guard = createAccountGuard({ store });
    const applied = await guard.applyOnlineResolution(documentFor(PARTITION_A));
    expect(applied).toEqual({
      ok: true,
      action: "opened",
      currentKey: PARTITION_A,
    });
    expect(guard.maySubmitPendingMutation()).toBe(true);
  });

  it("does not hide the prior partition when only the onboarding session changes for the same binding", async () => {
    const persistence = createMemoryPersistence();
    const { store } = await primedStore(persistence);
    const observer = createOfflineStore({ persistence });
    expect((await observer.open(PARTITION_A)).ok).toBe(true);

    const sameBindingNewSession: OfflinePartitionKey = {
      accountBindingId: PARTITION_A.accountBindingId,
      onboardingSessionId: PARTITION_B.onboardingSessionId,
    };
    const guard = createAccountGuard({ store });
    const applied = await guard.applyOnlineResolution(
      documentFor(sameBindingNewSession),
    );
    expect(applied).toEqual({
      ok: true,
      action: "opened",
      currentKey: sameBindingNewSession,
    });

    const observed = await observer.read();
    expect(observed.ok).toBe(true);
    if (!observed.ok) {
      return;
    }
    expect(observed.value.pendingMutation?.operationId).toBe(
      "00000000-0000-4000-8000-000000000003",
    );
  });
});
