/**
 * Reconnect ordering and exposure-outage coverage (T235).
 *
 * AC-US4-005 / FM-OFF-006 / RISK-017: every exposure-ingestion outage fixture
 * lets a valid profile mutation reach its normal result. Exposure delay or
 * failure MUST NOT block or roll back that save. FR-OFF-009: healthy reconnect
 * attempts the related exposure first, then the independently idempotent
 * mutation. FR-OFF-010: a delayed exposure stays queued under the 10-attempt /
 * 7-day bound and keeps shared correlation fields for late association.
 *
 * Experiment-outcome exclusion of unassociated completions remains T185.
 * This suite proves the client does not treat a failed exposure as delivered
 * and does not invent a local counted outcome.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import { ONBOARDING_EVENTS_PATH } from "@/features/onboarding/application/events";
import {
  EXPOSURE_RETRY_ATTEMPT_LIMIT,
  createReconnectOrchestrator,
} from "@/features/onboarding/application/reconnect";
import { LANGUAGE_PROFILE_MUTATIONS_PATH } from "@/features/onboarding/infrastructure/profile_api";
import {
  createOfflineStore,
  type OfflinePartitionKey,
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

const SHARED_CORRELATION_ID = "00000000-0000-4000-8000-000000000001";
const SHARED_OPERATION_ID = "00000000-0000-4000-8000-000000000003";
const SHARED_DOCUMENT_ID = "00000000-0000-4000-8000-000000000004";
const SHARED_EVENT_ID = "00000000-0000-4000-8000-000000000021";
const EXPOSURE_DEADLINE = "2026-07-27T12:00:00Z";

const BEFORE_DEADLINE = new Date("2026-07-27T11:59:59.000Z");
const AT_DEADLINE = new Date("2026-07-27T12:00:00.000Z");

type ExposureOutageFixture = {
  readonly name: string;
  readonly respond: () => Promise<Response>;
};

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
}) {
  const store = createOfflineStore({
    persistence: createMemoryPersistence(),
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

function requestJsonAt(
  fetchImpl: ReturnType<typeof vi.fn<typeof fetch>>,
  index: number,
): Record<string, unknown> {
  const init = fetchImpl.mock.calls[index]?.[1];
  return JSON.parse(String(init?.body)) as Record<string, unknown>;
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

const EXPOSURE_OUTAGE_FIXTURES: readonly ExposureOutageFixture[] = [
  {
    name: "network failure",
    respond: async () => {
      throw new TypeError("Failed to fetch");
    },
  },
  {
    name: "ingest unavailable 503",
    respond: async () =>
      jsonResponse(
        readFixture(
          "errors/account-access-unavailable-ingest-onboarding-event.json",
        ),
        503,
      ),
  },
  {
    name: "rate limit 429",
    respond: async () =>
      jsonResponse(readFixture("errors/rate-limit-exceeded.json"), 429),
  },
];

function fetchWithExposureOutage(
  outage: ExposureOutageFixture,
  mutationRespond: () => Promise<Response>,
): ReturnType<typeof vi.fn<typeof fetch>> {
  return vi.fn<typeof fetch>(async (input) => {
    const url = input instanceof URL ? input : new URL(String(input));
    if (url.pathname === ONBOARDING_EVENTS_PATH) {
      return outage.respond();
    }
    if (url.pathname === LANGUAGE_PROFILE_MUTATIONS_PATH) {
      return mutationRespond();
    }
    throw new Error(`unexpected path ${url.pathname}`);
  });
}

function expectAcceptedMutation(
  result: Awaited<ReturnType<ReturnType<typeof createReconnectOrchestrator>["synchronize"]>>,
): void {
  expect(result.ok).toBe(true);
  if (!result.ok) {
    return;
  }
  expect(result.mutation.status).toBe("completed");
  if (result.mutation.status === "completed") {
    expect(result.mutation.result.ok).toBe(true);
    if (result.mutation.result.ok) {
      expect(result.mutation.result.kind).toBe("accepted");
    }
  }
}

describe("reconnect ordering and exposure-outage mutation (T235)", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("attempts the related exposure first, then the mutation (FR-OFF-009)", async () => {
    const store = await primedStore();
    const fetchImpl = healthyFetch();
    const result = await createReconnectOrchestrator({
      ...createApi(fetchImpl),
      store,
      clock: { now: () => BEFORE_DEADLINE },
    }).synchronize();

    expectAcceptedMutation(result);
    if (result.ok) {
      expect(result.exposure.status).toBe("delivered");
    }
    expect(fetchImpl).toHaveBeenCalledTimes(2);
    expect(requestPathAt(fetchImpl, 0)).toBe(ONBOARDING_EVENTS_PATH);
    expect(requestPathAt(fetchImpl, 1)).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (snapshot.ok) {
      expect(snapshot.value.pendingEvent).toBeUndefined();
      expect(snapshot.value.pendingMutation).toBeUndefined();
    }
  });

  it.each(EXPOSURE_OUTAGE_FIXTURES)(
    "completes a valid mutation when exposure ingestion has $name (AC-US4-005)",
    async (outage) => {
      const store = await primedStore();
      const fetchImpl = fetchWithExposureOutage(outage, async () =>
        jsonResponse(readFixture("mutations/accepted.json")),
      );
      const result = await createReconnectOrchestrator({
        ...createApi(fetchImpl),
        store,
        clock: { now: () => BEFORE_DEADLINE },
      }).synchronize();

      expectAcceptedMutation(result);
      if (result.ok) {
        expect(result.exposure).toEqual({
          status: "queued",
          attemptCount: 1,
          deadline: EXPOSURE_DEADLINE,
        });
      }
      expect(requestPathAt(fetchImpl, 0)).toBe(ONBOARDING_EVENTS_PATH);
      expect(requestPathAt(fetchImpl, 1)).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
      const snapshot = await store.read();
      expect(snapshot.ok).toBe(true);
      if (snapshot.ok) {
        expect(snapshot.value.pendingEvent?.eventId).toBe(SHARED_EVENT_ID);
        expect(snapshot.value.pendingEvent?.attemptCount).toBe(1);
        expect(snapshot.value.pendingEvent?.deadline).toBe(EXPOSURE_DEADLINE);
        expect(snapshot.value.pendingMutation).toBeUndefined();
      }
    },
  );

  it("does not roll back an accepted mutation when delayed exposure later succeeds (FM-OFF-006)", async () => {
    const store = await primedStore();
    let exposureAvailable = false;
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === ONBOARDING_EVENTS_PATH) {
        if (!exposureAvailable) {
          throw new TypeError("Failed to fetch");
        }
        return jsonResponse(readFixture("ingestion/counted.json"));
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

    const first = await orchestrator.synchronize();
    expectAcceptedMutation(first);
    if (first.ok) {
      expect(first.exposure.status).toBe("queued");
    }

    exposureAvailable = true;
    fetchImpl.mockClear();
    const delayed = await orchestrator.synchronize();

    expect(delayed.ok).toBe(true);
    if (delayed.ok) {
      expect(delayed.exposure.status).toBe("delivered");
      if (delayed.exposure.status === "delivered") {
        expect(delayed.exposure.result.kind).toBe("counted");
      }
      expect(delayed.mutation.status).toBe("not_queued");
    }
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    expect(requestPathAt(fetchImpl, 0)).toBe(ONBOARDING_EVENTS_PATH);
    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (snapshot.ok) {
      expect(snapshot.value.pendingEvent).toBeUndefined();
      expect(snapshot.value.pendingMutation).toBeUndefined();
    }
  });

  it("stops exposure after 10 attempts and still submits the mutation (FR-OFF-010)", async () => {
    const store = await primedStore({
      attemptCount: EXPOSURE_RETRY_ATTEMPT_LIMIT,
    });
    const fetchImpl = healthyFetch();
    const result = await createReconnectOrchestrator({
      ...createApi(fetchImpl),
      store,
      clock: { now: () => BEFORE_DEADLINE },
    }).synchronize();

    expectAcceptedMutation(result);
    if (result.ok) {
      expect(result.exposure).toEqual({
        status: "exhausted",
        cause: "attempt_limit",
      });
    }
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    expect(requestPathAt(fetchImpl, 0)).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (snapshot.ok) {
      expect(snapshot.value.pendingEvent).toBeUndefined();
      expect(snapshot.value.pendingMutation).toBeUndefined();
    }
  });

  it("stops exposure at the stored 7-day deadline without blocking mutation (FR-OFF-010)", async () => {
    const store = await primedStore({ attemptCount: 2 });
    const fetchImpl = healthyFetch();
    const result = await createReconnectOrchestrator({
      ...createApi(fetchImpl),
      store,
      clock: { now: () => AT_DEADLINE },
    }).synchronize();

    expectAcceptedMutation(result);
    if (result.ok) {
      expect(result.exposure).toEqual({
        status: "exhausted",
        cause: "deadline",
      });
    }
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    expect(requestPathAt(fetchImpl, 0)).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
  });

  it("retries a lost mutation response independently while exposure stays queued (RISK-017)", async () => {
    const store = await primedStore();
    let mutationAttempts = 0;
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === ONBOARDING_EVENTS_PATH) {
        throw new TypeError("Failed to fetch");
      }
      if (url.pathname === LANGUAGE_PROFILE_MUTATIONS_PATH) {
        mutationAttempts += 1;
        if (mutationAttempts === 1) {
          throw new TypeError("Failed to fetch");
        }
        return jsonResponse(readFixture("mutations/accepted.json"));
      }
      throw new Error(`unexpected path ${url.pathname}`);
    });
    const orchestrator = createReconnectOrchestrator({
      ...createApi(fetchImpl),
      store,
      clock: { now: () => BEFORE_DEADLINE },
    });

    const lost = await orchestrator.synchronize();
    expect(lost.ok).toBe(true);
    if (lost.ok) {
      expect(lost.exposure.status).toBe("queued");
      expect(lost.mutation.status).toBe("retryable_failure");
    }
    const afterLoss = await store.read();
    expect(afterLoss.ok).toBe(true);
    if (afterLoss.ok) {
      expect(afterLoss.value.pendingEvent?.attemptCount).toBe(1);
      expect(afterLoss.value.pendingMutation?.operationId).toBe(
        SHARED_OPERATION_ID,
      );
    }

    const retried = await orchestrator.synchronize();
    expectAcceptedMutation(retried);
    if (retried.ok) {
      expect(retried.exposure.status).toBe("queued");
    }
    expect(requestPathAt(fetchImpl, 0)).toBe(ONBOARDING_EVENTS_PATH);
    expect(requestPathAt(fetchImpl, 1)).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
    expect(requestPathAt(fetchImpl, 2)).toBe(ONBOARDING_EVENTS_PATH);
    expect(requestPathAt(fetchImpl, 3)).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
    const snapshot = await store.read();
    expect(snapshot.ok).toBe(true);
    if (snapshot.ok) {
      expect(snapshot.value.pendingEvent?.attemptCount).toBe(2);
      expect(snapshot.value.pendingEvent?.attemptCount).toBeLessThan(
        EXPOSURE_RETRY_ATTEMPT_LIMIT,
      );
      expect(snapshot.value.pendingMutation).toBeUndefined();
    }
  });

  it("keeps shared correlation fields on a queued exposure for late association (FR-OFF-010)", async () => {
    const store = await primedStore();
    let exposureAvailable = false;
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === ONBOARDING_EVENTS_PATH) {
        if (!exposureAvailable) {
          return jsonResponse(
            readFixture(
              "errors/account-access-unavailable-ingest-onboarding-event.json",
            ),
            503,
          );
        }
        return jsonResponse(readFixture("ingestion/counted.json"));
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

    const outage = await orchestrator.synchronize();
    expectAcceptedMutation(outage);
    const queued = await store.read();
    expect(queued.ok).toBe(true);
    if (queued.ok) {
      const pending = queued.value.pendingEvent?.event;
      expect(pending).toMatchObject({
        eventId: SHARED_EVENT_ID,
        correlationId: SHARED_CORRELATION_ID,
        operationId: SHARED_OPERATION_ID,
        screenDocumentId: SHARED_DOCUMENT_ID,
        onboardingSessionId: PARTITION.onboardingSessionId,
      });
      expect(queued.value.pendingMutation).toBeUndefined();
    }

    exposureAvailable = true;
    fetchImpl.mockClear();
    const late = await orchestrator.synchronize();
    expect(late.ok).toBe(true);
    if (late.ok) {
      expect(late.exposure.status).toBe("delivered");
      expect(late.mutation.status).toBe("not_queued");
    }
    expect(requestPathAt(fetchImpl, 0)).toBe(ONBOARDING_EVENTS_PATH);
    expect(requestJsonAt(fetchImpl, 0)).toMatchObject({
      eventId: SHARED_EVENT_ID,
      correlationId: SHARED_CORRELATION_ID,
      operationId: SHARED_OPERATION_ID,
      screenDocumentId: SHARED_DOCUMENT_ID,
      onboardingSessionId: PARTITION.onboardingSessionId,
    });
    expect(JSON.stringify(requestJsonAt(fetchImpl, 0))).not.toMatch(
      /accountBindingId|productUserId/,
    );
  });
});
