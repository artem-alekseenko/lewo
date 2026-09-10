import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AuthTokenProviderError } from "@/app/auth/auth_token_provider";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import { ONBOARDING_EVENTS_PATH } from "@/features/onboarding/application/events";
import {
  EXPOSURE_RETRY_ATTEMPT_LIMIT,
  createReconnectOrchestrator,
  storedEventHasGatedExposureEvidence,
} from "@/features/onboarding/application/reconnect";
import { LANGUAGE_PROFILE_MUTATIONS_PATH } from "@/features/onboarding/infrastructure/profile_api";
import {
  createOfflineStore,
  type OfflinePartitionKey,
  type OfflineStore,
  type PartitionPersistence,
} from "@/features/onboarding/infrastructure/offline_store";

const APPLICATION_ORIGIN = "https://app.example.test";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

const PARTITION: OfflinePartitionKey = {
  accountBindingId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
  onboardingSessionId: "00000000-0000-4000-8000-000000000005",
};

const BEFORE_DEADLINE = new Date("2026-07-27T11:59:59.000Z");
const AT_DEADLINE = new Date("2026-07-27T12:00:00.000Z");

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

function cloneJson<T>(value: T): T {
  return structuredClone(value);
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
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

function documentFor(): Record<string, unknown> {
  const document = cloneJson(
    readFixture("screen-document/guided-assigned-with-timing-anchor.json"),
  ) as Record<string, unknown>;
  document.accountBindingId = PARTITION.accountBindingId;
  document.onboardingSessionId = PARTITION.onboardingSessionId;
  return document;
}

function mutationFor(): Record<string, unknown> {
  const request = cloneJson(
    readFixture("mutations/request-valid.json"),
  ) as Record<string, unknown>;
  request.onboardingSessionId = PARTITION.onboardingSessionId;
  return request;
}

function exposureEventFor(): Record<string, unknown> {
  const event = cloneJson(
    readFixture("events/experiment-variant-rendered.json"),
  ) as Record<string, unknown>;
  event.onboardingSessionId = PARTITION.onboardingSessionId;
  return event;
}

async function primedStore(options?: {
  readonly attemptCount?: number;
  readonly includeExposure?: boolean;
  readonly includeMutation?: boolean;
  readonly persistence?: PartitionPersistence;
}) {
  const store = createOfflineStore({
    persistence: options?.persistence ?? createMemoryPersistence(),
  });
  expect((await store.open(PARTITION)).ok).toBe(true);
  expect((await store.putDocument(documentFor())).ok).toBe(true);
  if (options?.includeMutation !== false) {
    expect((await store.putPendingMutation(mutationFor())).ok).toBe(true);
  }
  if (options?.includeExposure !== false) {
    expect(
      (
        await store.putEvent(exposureEventFor(), {
          attemptCount: options?.attemptCount ?? 0,
        })
      ).ok,
    ).toBe(true);
  }
  return store;
}

function requestPathAt(
  fetchImpl: ReturnType<typeof vi.fn<typeof fetch>>,
  index: number,
): string {
  const input = fetchImpl.mock.calls[index]?.[0];
  expect(input).toBeInstanceOf(URL);
  return (input as URL).pathname;
}

function createApi(
  fetchImpl: typeof fetch,
  auth = new FakeAuthTokenProvider({
    kind: "valid",
    token: FAKE_AUTH_TOKEN,
  }),
): { api: AuthenticatedApiClient; auth: FakeAuthTokenProvider } {
  return {
    auth,
    api: new AuthenticatedApiClient({
      auth,
      fetch: fetchImpl,
      origin: APPLICATION_ORIGIN,
    }),
  };
}

function healthyFetch(): ReturnType<typeof vi.fn<typeof fetch>> {
  return vi.fn<typeof fetch>(async (input) => {
    const url = input instanceof URL ? input : new URL(String(input));
    if (url.pathname === ONBOARDING_EVENTS_PATH) {
      return jsonResponse(readFixture("ingestion/recorded.json"));
    }
    if (url.pathname === LANGUAGE_PROFILE_MUTATIONS_PATH) {
      return jsonResponse(readFixture("mutations/accepted.json"));
    }
    throw new Error(`unexpected path ${url.pathname}`);
  });
}

describe("reconnect orchestrator", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("treats stored experiment_variant_rendered evidence as T213-gated", () => {
    expect(storedEventHasGatedExposureEvidence(exposureEventFor())).toBe(true);
    const ungated = exposureEventFor();
    const evidence = ungated.renderEvidence as Record<string, unknown>;
    evidence.visible = false;
    expect(storedEventHasGatedExposureEvidence(ungated)).toBe(false);
  });

  it("pauses synchronization when the token provider has no valid token (FR-OFF-006)", async () => {
    const store = await primedStore();
    const fetchImpl = healthyFetch();
    const auth = new FakeAuthTokenProvider({ kind: "expired" });
    const orchestrator = createReconnectOrchestrator({
      ...createApi(fetchImpl, auth),
      store,
      clock: { now: () => BEFORE_DEADLINE },
    });

    const result = await orchestrator.synchronize();

    expect(result).toEqual({
      ok: false,
      reason: "authentication_paused",
      code: "token_expired",
    });
    expect(fetchImpl).not.toHaveBeenCalled();
    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (snapshot.ok) {
      expect(snapshot.value.pendingEvent?.attemptCount).toBe(0);
      expect(snapshot.value.pendingMutation?.operationId).toBe(
        "00000000-0000-4000-8000-000000000003",
      );
    }
  });

  it("does not invent a token for absent, invalid, or unavailable sessions", async () => {
    const store = await primedStore();
    const fetchImpl = healthyFetch();
    for (const kind of ["absent", "invalid", "unavailable"] as const) {
      fetchImpl.mockClear();
      const auth = new FakeAuthTokenProvider({ kind });
      const result = await createReconnectOrchestrator({
        ...createApi(fetchImpl, auth),
        store,
        clock: { now: () => BEFORE_DEADLINE },
      }).synchronize();
      expect(result.ok).toBe(false);
      if (!result.ok) {
        expect(result.reason).toBe("authentication_paused");
      }
      expect(fetchImpl).not.toHaveBeenCalled();
    }
  });

  it("attempts the related exposure first, then the mutation (FR-OFF-009)", async () => {
    const store = await primedStore();
    const fetchImpl = healthyFetch();
    const orchestrator = createReconnectOrchestrator({
      ...createApi(fetchImpl),
      store,
      clock: { now: () => BEFORE_DEADLINE },
    });

    const result = await orchestrator.synchronize();

    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.exposure.status).toBe("delivered");
      expect(result.mutation.status).toBe("completed");
      if (result.mutation.status === "completed") {
        expect(result.mutation.result.ok).toBe(true);
      }
    }
    expect(fetchImpl).toHaveBeenCalledTimes(2);
    expect(requestPathAt(fetchImpl, 0)).toBe(ONBOARDING_EVENTS_PATH);
    expect(requestPathAt(fetchImpl, 1)).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
    const init = fetchImpl.mock.calls[0]?.[1];
    const headers = new Headers(init?.headers);
    expect(headers.get("Authorization")).toBe(`Bearer ${FAKE_AUTH_TOKEN}`);
    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (snapshot.ok) {
      expect(snapshot.value.pendingEvent).toBeUndefined();
      expect(snapshot.value.pendingMutation).toBeUndefined();
    }
  });

  it("completes a valid mutation when exposure ingestion is unavailable (AC-US4-005)", async () => {
    const store = await primedStore();
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === ONBOARDING_EVENTS_PATH) {
        throw new TypeError("Failed to fetch");
      }
      if (url.pathname === LANGUAGE_PROFILE_MUTATIONS_PATH) {
        return jsonResponse(readFixture("mutations/accepted.json"));
      }
      throw new Error(`unexpected path ${url.pathname}`);
    });
    const orchestrator = createReconnectOrchestrator({
      ...createApi(fetchImpl),
      store,
      clock: { now: () => BEFORE_DEADLINE },
    });

    const result = await orchestrator.synchronize();

    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.exposure).toEqual({
        status: "queued",
        attemptCount: 1,
        deadline: "2026-07-27T12:00:00Z",
      });
      expect(result.mutation.status).toBe("completed");
      if (result.mutation.status === "completed") {
        expect(result.mutation.result.ok).toBe(true);
        if (result.mutation.result.ok) {
          expect(result.mutation.result.kind).toBe("accepted");
        }
      }
    }
    expect(requestPathAt(fetchImpl, 0)).toBe(ONBOARDING_EVENTS_PATH);
    expect(requestPathAt(fetchImpl, 1)).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (snapshot.ok) {
      expect(snapshot.value.pendingEvent?.attemptCount).toBe(1);
      expect(snapshot.value.pendingMutation).toBeUndefined();
    }
  });

  it("stops exposure after 10 attempts and still submits the mutation (FR-OFF-010)", async () => {
    const store = await primedStore({
      attemptCount: EXPOSURE_RETRY_ATTEMPT_LIMIT,
    });
    const fetchImpl = healthyFetch();
    const orchestrator = createReconnectOrchestrator({
      ...createApi(fetchImpl),
      store,
      clock: { now: () => BEFORE_DEADLINE },
    });

    const result = await orchestrator.synchronize();

    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.exposure).toEqual({
        status: "exhausted",
        cause: "attempt_limit",
      });
      expect(result.mutation.status).toBe("completed");
    }
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    expect(requestPathAt(fetchImpl, 0)).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (snapshot.ok) {
      expect(snapshot.value.pendingEvent).toBeUndefined();
    }
  });

  it("counts the tenth failed exposure attempt as exhaustion without blocking mutation", async () => {
    const store = await primedStore({
      attemptCount: EXPOSURE_RETRY_ATTEMPT_LIMIT - 1,
    });
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === ONBOARDING_EVENTS_PATH) {
        return jsonResponse(
          readFixture("errors/account-access-unavailable-get-language-profile.json"),
          503,
        );
      }
      if (url.pathname === LANGUAGE_PROFILE_MUTATIONS_PATH) {
        return jsonResponse(readFixture("mutations/accepted.json"));
      }
      throw new Error(`unexpected path ${url.pathname}`);
    });
    const orchestrator = createReconnectOrchestrator({
      ...createApi(fetchImpl),
      store,
      clock: { now: () => BEFORE_DEADLINE },
    });

    const result = await orchestrator.synchronize();

    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.exposure).toEqual({
        status: "exhausted",
        cause: "attempt_limit",
      });
      expect(result.mutation.status).toBe("completed");
    }
    expect(requestPathAt(fetchImpl, 0)).toBe(ONBOARDING_EVENTS_PATH);
    expect(requestPathAt(fetchImpl, 1)).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (snapshot.ok) {
      expect(snapshot.value.pendingEvent).toBeUndefined();
    }
  });

  it("stops exposure at the stored 7-day deadline without blocking mutation (FR-OFF-010)", async () => {
    const store = await primedStore({ attemptCount: 2 });
    const fetchImpl = healthyFetch();
    const orchestrator = createReconnectOrchestrator({
      ...createApi(fetchImpl),
      store,
      clock: { now: () => AT_DEADLINE },
    });

    const result = await orchestrator.synchronize();

    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.exposure).toEqual({
        status: "exhausted",
        cause: "deadline",
      });
      expect(result.mutation.status).toBe("completed");
    }
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    expect(requestPathAt(fetchImpl, 0)).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
  });

  it("does not consume an exposure attempt when the token expires before fetch", async () => {
    const store = await primedStore();
    const fetchImpl = healthyFetch();
    let tokenReads = 0;
    const auth = {
      async getValidIdToken() {
        tokenReads += 1;
        if (tokenReads === 1) {
          return FAKE_AUTH_TOKEN;
        }
        throw new AuthTokenProviderError("token_expired");
      },
      async refresh() {
        throw new AuthTokenProviderError("token_expired");
      },
    };
    const orchestrator = createReconnectOrchestrator({
      auth,
      api: new AuthenticatedApiClient({
        auth,
        fetch: fetchImpl,
        origin: APPLICATION_ORIGIN,
      }),
      store,
      clock: { now: () => BEFORE_DEADLINE },
    });

    const result = await orchestrator.synchronize();

    expect(result).toEqual({
      ok: false,
      reason: "authentication_paused",
      code: "token_expired",
    });
    expect(fetchImpl).not.toHaveBeenCalled();
    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (snapshot.ok) {
      expect(snapshot.value.pendingEvent?.attemptCount).toBe(0);
      expect(snapshot.value.pendingMutation).toBeDefined();
    }
  });

  it("submits a pending mutation when no exposure is queued", async () => {
    const store = await primedStore({ includeExposure: false });
    const fetchImpl = healthyFetch();
    const result = await createReconnectOrchestrator({
      ...createApi(fetchImpl),
      store,
      clock: { now: () => BEFORE_DEADLINE },
    }).synchronize();

    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.exposure.status).toBe("not_queued");
      expect(result.mutation.status).toBe("completed");
    }
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    expect(requestPathAt(fetchImpl, 0)).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
  });

  it("does not send exposure when retry budget cannot be persisted (FR-OFF-010)", async () => {
    const inner = await primedStore();
    const store: OfflineStore = {
      ...inner,
      reserveExposureAttempt: async () => ({
        ok: false,
        reason: "indexeddb_unavailable",
      }),
    };
    const fetchImpl = healthyFetch();
    const orchestrator = createReconnectOrchestrator({
      ...createApi(fetchImpl),
      store,
      clock: { now: () => BEFORE_DEADLINE },
    });

    const first = await orchestrator.synchronize();
    const second = await orchestrator.synchronize();

    expect(first.ok).toBe(true);
    if (first.ok) {
      expect(first.exposure).toEqual({
        status: "queued",
        attemptCount: 0,
        deadline: "2026-07-27T12:00:00Z",
      });
      expect(first.mutation.status).toBe("completed");
    }
    expect(second.ok).toBe(true);
    if (second.ok) {
      expect(second.exposure).toEqual({
        status: "queued",
        attemptCount: 0,
        deadline: "2026-07-27T12:00:00Z",
      });
      expect(second.mutation.status).toBe("not_queued");
    }
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    expect(requestPathAt(fetchImpl, 0)).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
    const snapshot = await inner.read();
    expect(snapshot.ok).toBe(true);
    if (snapshot.ok) {
      expect(snapshot.value.pendingEvent?.attemptCount).toBe(0);
      expect(snapshot.value.pendingMutation).toBeUndefined();
    }
  });

  it("does not report exposure delivered when pending-event clear fails after a successful send", async () => {
    const inner = await primedStore();
    const store: OfflineStore = {
      ...inner,
      clearPendingEvent: async () => ({
        ok: false,
        reason: "indexeddb_unavailable",
      }),
    };
    const fetchImpl = healthyFetch();
    const orchestrator = createReconnectOrchestrator({
      ...createApi(fetchImpl),
      store,
      clock: { now: () => BEFORE_DEADLINE },
    });

    const result = await orchestrator.synchronize();

    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.exposure).toEqual({
        status: "queued",
        attemptCount: 1,
        deadline: "2026-07-27T12:00:00Z",
      });
      expect(result.mutation.status).toBe("completed");
    }
    expect(requestPathAt(fetchImpl, 0)).toBe(ONBOARDING_EVENTS_PATH);
    expect(requestPathAt(fetchImpl, 1)).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
    const snapshot = await inner.read();
    expect(snapshot.ok).toBe(true);
    if (snapshot.ok) {
      expect(snapshot.value.pendingEvent?.attemptCount).toBe(1);
      expect(snapshot.value.pendingMutation).toBeUndefined();
    }

    fetchImpl.mockClear();
    const again = await orchestrator.synchronize();
    expect(again.ok).toBe(true);
    if (again.ok) {
      expect(again.exposure).toEqual({
        status: "queued",
        attemptCount: 2,
        deadline: "2026-07-27T12:00:00Z",
      });
    }
    expect(requestPathAt(fetchImpl, 0)).toBe(ONBOARDING_EVENTS_PATH);
    const afterSecond = await inner.read();
    expect(afterSecond.ok).toBe(true);
    if (afterSecond.ok) {
      expect(afterSecond.value.pendingEvent?.attemptCount).toBe(2);
    }
  });

  it("serializes overlapping reconnect reservations so exposure sends cannot exceed ten (FR-OFF-010)", async () => {
    const persistence = createMemoryPersistence();
    const reservedCounts: number[] = [];
    let lastRecorded = 0;
    const innerUpdate = persistence.update.bind(persistence);
    persistence.update = async (key, mutate) => {
      const result = await innerUpdate(key, mutate);
      const attemptCount = result.ok
        ? result.value?.pendingEvent?.attemptCount
        : undefined;
      if (typeof attemptCount === "number" && attemptCount > lastRecorded) {
        reservedCounts.push(attemptCount);
        lastRecorded = attemptCount;
      }
      return result;
    };

    const store = await primedStore({ persistence });
    let releaseExposure: (() => void) | undefined;
    const exposureGate = new Promise<void>((resolve) => {
      releaseExposure = resolve;
    });
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === ONBOARDING_EVENTS_PATH) {
        await exposureGate;
        throw new TypeError("Failed to fetch");
      }
      if (url.pathname === LANGUAGE_PROFILE_MUTATIONS_PATH) {
        return jsonResponse(readFixture("mutations/accepted.json"));
      }
      throw new Error(`unexpected path ${url.pathname}`);
    });
    const orchestrator = createReconnectOrchestrator({
      ...createApi(fetchImpl),
      store,
      clock: { now: () => BEFORE_DEADLINE },
    });

    const overlapping = 20;
    const runs = Array.from({ length: overlapping }, () =>
      orchestrator.synchronize(),
    );
    await vi.waitFor(() => {
      const eventPosts = fetchImpl.mock.calls.filter((call) => {
        const input = call[0];
        const url = input instanceof URL ? input : new URL(String(input));
        return url.pathname === ONBOARDING_EVENTS_PATH;
      }).length;
      expect(eventPosts).toBe(EXPOSURE_RETRY_ATTEMPT_LIMIT);
    });
    releaseExposure?.();
    const results = await Promise.all(runs);

    const eventPosts = fetchImpl.mock.calls.filter((call) => {
      const input = call[0];
      const url = input instanceof URL ? input : new URL(String(input));
      return url.pathname === ONBOARDING_EVENTS_PATH;
    }).length;
    expect(eventPosts).toBe(EXPOSURE_RETRY_ATTEMPT_LIMIT);
    expect(reservedCounts).toEqual(
      Array.from(
        { length: EXPOSURE_RETRY_ATTEMPT_LIMIT },
        (_, index) => index + 1,
      ),
    );

    expect(results.every((result) => result.ok)).toBe(true);
    expect(
      results.some(
        (result) =>
          result.ok &&
          result.mutation.status === "completed" &&
          result.mutation.result.ok,
      ),
    ).toBe(true);

    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (snapshot.ok) {
      expect(snapshot.value.pendingEvent).toBeUndefined();
      expect(snapshot.value.pendingMutation).toBeUndefined();
    }
  });

  it("keeps a retryable mutation failure queued independently of exposure delivery", async () => {
    const store = await primedStore();
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === ONBOARDING_EVENTS_PATH) {
        return jsonResponse(readFixture("ingestion/recorded.json"));
      }
      if (url.pathname === LANGUAGE_PROFILE_MUTATIONS_PATH) {
        throw new TypeError("Failed to fetch");
      }
      throw new Error(`unexpected path ${url.pathname}`);
    });
    const result = await createReconnectOrchestrator({
      ...createApi(fetchImpl),
      store,
      clock: { now: () => BEFORE_DEADLINE },
    }).synchronize();

    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.exposure.status).toBe("delivered");
      expect(result.mutation.status).toBe("retryable_failure");
    }
    expect(requestPathAt(fetchImpl, 0)).toBe(ONBOARDING_EVENTS_PATH);
    expect(requestPathAt(fetchImpl, 1)).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (snapshot.ok) {
      expect(snapshot.value.pendingEvent).toBeUndefined();
      expect(snapshot.value.pendingMutation?.operationId).toBe(
        "00000000-0000-4000-8000-000000000003",
      );
    }
  });
});
