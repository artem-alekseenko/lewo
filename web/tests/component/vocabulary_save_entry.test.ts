import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it, vi } from "vitest";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import {
  QUEUED_SAVE_TTL_MS,
  RETRY_BACKOFF_MAX_MS,
  createSaveEntryService,
  retryBackoffMs,
  type SaveEntryInput,
  type SaveEntryOutcome,
  type SaveEntryServiceOptions,
  type VocabularyQueuePersistence,
  type VocabularyQueueRecord,
} from "@/features/vocabulary/application/save_entry";
import {
  createVocabularyEntry,
  type CreateVocabularyEntryResult,
} from "@/features/vocabulary/infrastructure/vocabulary_api";
import type { VocabularyEntry } from "@/features/vocabulary/domain/vocabulary_contract";
import { withSerbianTypedEntry } from "./catalogue_options";

const READY_FIXTURE = JSON.parse(
  readFileSync(
    join(
      import.meta.dirname,
      "../../../contracts/vocabulary/fixtures/v1/entries/ready.json",
    ),
    "utf8",
  ),
) as VocabularyEntry;

/** The ready entry with catalogue languages only: sr-Latn typed, en and ru translations (030 FR-010). */
const ENTRY = withSerbianTypedEntry(READY_FIXTURE, "knjiga");

const ACCOUNT = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const OTHER_ACCOUNT = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const START = Date.parse("2026-12-20T12:00:00Z");

const INPUT: SaveEntryInput = {
  languageSetVersion: 4,
  typedLanguage: "sr-Latn",
  form: "knjiga",
  conceptId: "01937b2a-0000-7000-8000-00000000c001",
  selections: { "sr-Latn": "01937b2a-0000-7000-8000-00000000a101" },
};

function memoryPersistence(): VocabularyQueuePersistence {
  const records = new Map<string, VocabularyQueueRecord>();
  return {
    async read(id) {
      const record = records.get(id);
      return record === undefined ? undefined : structuredClone(record);
    },
    async update(id, mutate) {
      const next = mutate(records.get(id));
      if (next !== undefined) {
        records.set(id, structuredClone(next));
      }
    },
    async deleteAllExcept(keep) {
      for (const id of [...records.keys()]) {
        if (id !== keep) {
          records.delete(id);
        }
      }
    },
  };
}

function sequentialEntropy() {
  let n = 0;
  return {
    randomUUID: () => `00000000-0000-4000-8000-${String(++n).padStart(12, "0")}`,
  };
}

function fakeClock() {
  let now = START;
  return {
    now: () => new Date(now),
    advance(ms: number) {
      now += ms;
    },
  };
}

type CreateEntry = SaveEntryServiceOptions["createEntry"];

function setup(createEntry: CreateEntry, extra: Partial<SaveEntryServiceOptions> = {}) {
  const clock = fakeClock();
  const persistence = extra.persistence ?? memoryPersistence();
  const service = createSaveEntryService({
    accountBindingId: ACCOUNT,
    createEntry,
    confirmSense: () => Promise.reject(new Error("unexpected confirm")),
    deleteEntry: () => Promise.reject(new Error("unexpected delete")),
    persistence,
    entropy: sequentialEntropy(),
    clock,
    ...extra,
  });
  return { service, clock, persistence };
}

const saved = (replayed = false): CreateVocabularyEntryResult => ({
  ok: true,
  entry: ENTRY,
  replayed,
});

const apiError = (code: string, status: number): CreateVocabularyEntryResult => ({
  ok: false,
  reason: "api_error",
  status,
  error: { code, messageId: `error.${code}`, correlationId: "c-1" },
});

const offline = () => Promise.reject(new TypeError("Failed to fetch"));

const sentIds = (createEntry: { mock: { calls: unknown[][] } }) =>
  createEntry.mock.calls.map(([request]) => (request as { operationId: string }).operationId);

describe("save_entry", () => {
  it("sends the save with a client UUID operation id and clears the queue", async () => {
    const createEntry = vi.fn<CreateEntry>().mockResolvedValue(saved(true));
    const { service } = setup(createEntry);

    const outcome = await service.save(INPUT);

    const operationId = "00000000-0000-4000-8000-000000000001";
    expect(outcome).toEqual({ kind: "saved", operationId, entry: ENTRY, replayed: true });
    expect(createEntry).toHaveBeenCalledWith({
      operationId,
      languageSetVersion: 4,
      typedLanguage: "sr-Latn",
      conceptId: INPUT.conceptId,
      selections: INPUT.selections,
    });
    expect(await service.pending()).toEqual([]);
  });

  it("keeps saves queued with the same id offline and replays them in creation order (FM-001)", async () => {
    const createEntry = vi
      .fn<CreateEntry>()
      .mockImplementationOnce(offline)
      .mockImplementationOnce(offline)
      .mockResolvedValue(saved(true));
    const { service, clock } = setup(createEntry);

    const first = await service.save(INPUT);
    const second = await service.save({ ...INPUT, conceptId: "01937b2a-0000-7000-8000-00000000c002" });

    expect(first.kind).toBe("queued");
    expect(second.kind).toBe("queued");
    const pending = await service.pending();
    expect(pending.map((op) => op.operationId)).toEqual([first.operationId, second.operationId]);
    expect(pending[0]).toMatchObject({
      attempts: 1,
      queuedAt: new Date(START).toISOString(),
      expiresAt: new Date(START + QUEUED_SAVE_TTL_MS).toISOString(),
      nextAttemptAt: new Date(START + retryBackoffMs(1)).toISOString(),
    });
    // The second save waits behind the first, which is still backing off.
    expect(sentIds(createEntry)).toEqual([first.operationId]);

    clock.advance(retryBackoffMs(1));
    expect(await service.replay()).toEqual([{ kind: "queued", operationId: first.operationId }]);
    clock.advance(retryBackoffMs(2));
    const replayed = await service.replay();

    expect(replayed.map((o) => [o.kind, o.operationId])).toEqual([
      ["saved", first.operationId],
      ["saved", second.operationId],
    ]);
    expect(sentIds(createEntry)).toEqual([
      first.operationId,
      first.operationId,
      first.operationId,
      second.operationId,
    ]);
    expect(await service.pending()).toEqual([]);
  });

  it("retries a retryable server answer only after an exponential backoff", async () => {
    const createEntry = vi.fn<CreateEntry>().mockResolvedValue(apiError("temporarily_unavailable", 503));
    const { service, clock } = setup(createEntry);

    expect((await service.save(INPUT)).kind).toBe("queued");
    clock.advance(retryBackoffMs(1) - 1);
    expect(await service.replay()).toEqual([]);
    expect(createEntry).toHaveBeenCalledTimes(1);

    clock.advance(1);
    await service.replay();

    expect(createEntry).toHaveBeenCalledTimes(2);
    const [op] = await service.pending();
    expect(op?.attempts).toBe(2);
    expect(op?.nextAttemptAt).toBe(
      new Date(START + retryBackoffMs(1) + retryBackoffMs(2)).toISOString(),
    );
    expect(retryBackoffMs(2)).toBe(2 * retryBackoffMs(1));
    expect(retryBackoffMs(30)).toBe(RETRY_BACKOFF_MAX_MS);
  });

  it("drops a save still queued 7 days after it was queued and reports it", async () => {
    const onOutcome = vi.fn();
    const createEntry = vi.fn<CreateEntry>().mockImplementation(offline);
    const { service, clock } = setup(createEntry, { onOutcome });
    const queued = await service.save(INPUT);

    clock.advance(QUEUED_SAVE_TTL_MS);
    const outcomes = await service.replay();

    const expired = {
      kind: "expired",
      operationId: queued.operationId,
      lookup: { language: "sr-Latn", form: "knjiga" },
    };
    expect(outcomes).toEqual([expired]);
    expect(onOutcome).toHaveBeenLastCalledWith(expired);
    expect(createEntry).toHaveBeenCalledTimes(1);
    expect(await service.pending()).toEqual([]);
  });

  it("dates queued saves in server time learned from a fresh save", async () => {
    const createEntry = vi
      .fn<CreateEntry>()
      .mockResolvedValueOnce(saved(false))
      .mockImplementation(offline);
    const { service } = setup(createEntry);

    await service.save(INPUT);
    await service.save(INPUT);

    const [op] = await service.pending();
    expect(op?.queuedAt).toBe(new Date(Date.parse(ENTRY.createdAt)).toISOString());
  });

  it.each([8 * 24 * 60 * 60 * 1000, -8 * 24 * 60 * 60 * 1000])(
    "keeps the 7-day retention of saves queued before a clock calibration of %i ms",
    async (offsetMs) => {
      const createEntry = vi.fn<CreateEntry>().mockImplementation(offline);
      const { service, clock } = setup(createEntry);
      const first = await service.save(INPUT);
      const second = await service.save({ ...INPUT, conceptId: "01937b2a-0000-7000-8000-00000000c002" });
      // The first save's replay is a fresh commit revealing the server clock.
      createEntry.mockImplementationOnce(async () => ({
        ok: true,
        replayed: false,
        entry: { ...ENTRY, createdAt: new Date(clock.now().getTime() + offsetMs).toISOString() },
      }));

      clock.advance(retryBackoffMs(1));
      const calibrated = await service.replay();

      expect(calibrated.map((o) => [o.kind, o.operationId])).toEqual([
        ["saved", first.operationId],
        ["queued", second.operationId],
      ]);
      const [op] = await service.pending();
      expect(op).toMatchObject({
        operationId: second.operationId,
        queuedAt: new Date(START + offsetMs).toISOString(),
        expiresAt: new Date(START + offsetMs + QUEUED_SAVE_TTL_MS).toISOString(),
      });

      clock.advance(QUEUED_SAVE_TTL_MS - retryBackoffMs(1) - 1);
      expect((await service.replay()).map((o) => o.kind)).toEqual(["queued"]);
      clock.advance(1);
      expect(await service.replay()).toEqual([
        { kind: "expired", operationId: second.operationId, lookup: { language: "sr-Latn", form: "knjiga" } },
      ]);
    },
  );

  it.each(["language_set_changed", "knowledge_changed"] as const)(
    "returns to lookup with a notice on %s and drops the save (FM-002, FM-003)",
    async (code) => {
      const createEntry = vi.fn<CreateEntry>().mockResolvedValue(apiError(code, 409));
      const { service } = setup(createEntry);

      const outcome = await service.save(INPUT);

      expect(outcome).toEqual({
        kind: "return_to_lookup",
        operationId: "00000000-0000-4000-8000-000000000001",
        notice: code,
        messageId: `error.${code}`,
        lookup: { language: "sr-Latn", form: "knjiga" },
      });
      expect(await service.pending()).toEqual([]);
    },
  );

  it.each(["language_set_changed", "knowledge_changed"] as const)(
    "reports %s for an earlier queued save replayed by a later save",
    async (code) => {
      const onOutcome = vi.fn<(outcome: SaveEntryOutcome) => void>();
      const createEntry = vi
        .fn<CreateEntry>()
        .mockImplementationOnce(offline)
        .mockResolvedValueOnce(apiError(code, 409))
        .mockResolvedValueOnce(saved(true));
      const { service, clock } = setup(createEntry, { onOutcome });
      const earlier = await service.save({ ...INPUT, form: "kuća" });
      clock.advance(retryBackoffMs(1));

      const later = await service.save(INPUT);

      expect(later).toMatchObject({ kind: "saved", operationId: "00000000-0000-4000-8000-000000000002" });
      expect(onOutcome).toHaveBeenCalledWith({
        kind: "return_to_lookup",
        operationId: earlier.operationId,
        notice: code,
        messageId: `error.${code}`,
        lookup: { language: "sr-Latn", form: "kuća" },
      });
      expect(onOutcome).toHaveBeenCalledWith(later);
      expect(await service.pending()).toEqual([]);
    },
  );

  it("drops a non-retryable failure and continues with the next queued save", async () => {
    const createEntry = vi
      .fn<CreateEntry>()
      .mockImplementationOnce(offline)
      .mockResolvedValueOnce(apiError("no_translations", 422))
      .mockResolvedValueOnce(saved(true));
    const { service, clock } = setup(createEntry);
    await service.save(INPUT);
    await service.save(INPUT);
    clock.advance(retryBackoffMs(1));

    const outcomes = await service.replay();

    expect(outcomes.map((o) => o.kind)).toEqual(["failed", "saved"]);
    expect(await service.pending()).toEqual([]);
  });

  it("deletes every queue except the kept account's, or every queue when none is kept (FR-005)", async () => {
    const createEntry = vi.fn<CreateEntry>().mockImplementation(offline);
    const persistence = memoryPersistence();
    const { service } = setup(createEntry, { persistence });
    const { service: other } = setup(createEntry, { persistence, accountBindingId: OTHER_ACCOUNT });
    await service.save(INPUT);
    await other.save(INPUT);

    await persistence.deleteAllExcept(OTHER_ACCOUNT);

    expect(await persistence.read(ACCOUNT)).toBeUndefined();
    expect(await other.pending()).toHaveLength(1);

    await persistence.deleteAllExcept();

    expect(await persistence.read(OTHER_ACCOUNT)).toBeUndefined();
  });

  it("does not write a record again when a replay ends after its record was deleted", async () => {
    let answer: (result: CreateVocabularyEntryResult) => void = () => {};
    let lose: (error: Error) => void = () => {};
    const createEntry = vi
      .fn<CreateEntry>()
      .mockImplementationOnce(() => new Promise((_resolve, reject) => (lose = reject)))
      .mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)));
    const persistence = memoryPersistence();
    const { service } = setup(createEntry, { persistence });

    const lost = service.save(INPUT);
    await vi.waitFor(() => expect(createEntry).toHaveBeenCalledTimes(1));
    await persistence.deleteAllExcept(OTHER_ACCOUNT);
    lose(new TypeError("network connection lost"));

    expect((await lost).kind).toBe("queued");
    expect(await persistence.read(ACCOUNT)).toBeUndefined();

    const fresh = service.save(INPUT);
    await vi.waitFor(() => expect(createEntry).toHaveBeenCalledTimes(2));
    await persistence.deleteAllExcept();
    answer(saved());

    expect((await fresh).kind).toBe("saved");
    expect(await persistence.read(ACCOUNT)).toBeUndefined();
  });

  it("keeps the same id queued when the success response body is cut off (FM-001)", async () => {
    let cutOff = true;
    const fetchImpl = vi.fn<typeof fetch>(async () => {
      if (cutOff) {
        cutOff = false;
        const body = new ReadableStream({
          start(controller) {
            controller.error(new TypeError("network connection lost"));
          },
        });
        return new Response(body, { status: 201 });
      }
      return new Response(JSON.stringify(ENTRY), { status: 200 });
    });
    const api = new AuthenticatedApiClient({
      auth: new FakeAuthTokenProvider({ kind: "valid", token: FAKE_AUTH_TOKEN }),
      fetch: fetchImpl,
      origin: "https://app.example.test",
    });
    const { service, clock } = setup((request) => createVocabularyEntry(api, request));

    const first = await service.save(INPUT);

    expect(first.kind).toBe("queued");
    expect((await service.pending()).map((op) => op.operationId)).toEqual([first.operationId]);

    clock.advance(retryBackoffMs(1));
    const [retried] = await service.replay();

    expect(retried).toEqual({
      kind: "saved",
      operationId: first.operationId,
      entry: ENTRY,
      replayed: true,
    });
    const bodies = fetchImpl.mock.calls.map(([, init]) => JSON.parse(String(init?.body)));
    expect(bodies.map((body) => body.operationId)).toEqual([first.operationId, first.operationId]);
  });
});
