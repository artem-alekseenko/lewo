/** T039: the vocabulary API client validates wire values against the 018 schemas. */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it, vi } from "vitest";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import {
  VOCABULARY_ENTRIES_PATH,
  VOCABULARY_LOOKUPS_PATH,
  createVocabularyEntry,
  lookupVocabulary,
} from "@/features/vocabulary/infrastructure/vocabulary_api";

const APPLICATION_ORIGIN = "https://app.example.test";
const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/018-vocabulary-core/contracts/fixtures/v1",
);

function readFixture(relativePath: string): Record<string, unknown> {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8")) as Record<
    string,
    unknown
  >;
}

function jsonResponse(body: unknown, status: number): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function clientReturning(response: () => Response) {
  const fetchImpl = vi.fn<typeof fetch>(async () => response());
  const api = new AuthenticatedApiClient({
    auth: new FakeAuthTokenProvider({ kind: "valid", token: FAKE_AUTH_TOKEN }),
    fetch: fetchImpl,
    origin: APPLICATION_ORIGIN,
  });
  return { api, fetchImpl };
}

const lookupRequest = readFixture("lookup/request-he.json");
const createRequest = readFixture("entries/create-request.json");

describe("vocabulary API client contract validation", () => {
  it("returns a schema-valid lookup result from the generated fixture", async () => {
    const result = readFixture("lookup/result-found-he-en-ru.json");
    const { api, fetchImpl } = clientReturning(() => jsonResponse(result, 200));

    const outcome = await lookupVocabulary(api, lookupRequest);

    expect(outcome).toEqual({ ok: true, result });
    const [url, init] = fetchImpl.mock.calls[0]!;
    expect(String(url)).toBe(`${APPLICATION_ORIGIN}${VOCABULARY_LOOKUPS_PATH}`);
    expect(init?.method).toBe("POST");
    expect(JSON.parse(String(init?.body))).toEqual(lookupRequest);
  });

  it("rejects a lookup response that violates the generated schema", async () => {
    const invalid = {
      ...readFixture("lookup/result-not-found.json"),
      unexpected: "field",
    };
    const { api } = clientReturning(() => jsonResponse(invalid, 200));

    const outcome = await lookupVocabulary(api, lookupRequest);

    expect(outcome.ok).toBe(false);
    if (!outcome.ok) {
      expect(outcome.reason).toBe("invalid_response");
      expect(outcome.issues?.length).toBeGreaterThan(0);
    }
  });

  it("accepts up to 60 lookup meanings and rejects 61 (LEWO-028 D1)", async () => {
    const found = readFixture("lookup/result-found-he-en-ru.json");
    const [meaning] = found.meanings as unknown[];
    const withMeanings = (count: number) => ({
      ...found,
      meanings: Array.from({ length: count }, () => meaning),
    });

    for (const count of [21, 60]) {
      const result = withMeanings(count);
      const outcome = await lookupVocabulary(
        clientReturning(() => jsonResponse(result, 200)).api,
        lookupRequest,
      );
      expect(outcome).toEqual({ ok: true, result });
    }

    const tooMany = await lookupVocabulary(
      clientReturning(() => jsonResponse(withMeanings(61), 200)).api,
      lookupRequest,
    );
    expect(tooMany.ok).toBe(false);
    if (!tooMany.ok) {
      expect(tooMany.reason).toBe("invalid_response");
      expect(tooMany.issues?.some((issue) => issue.keyword === "maxItems")).toBe(true);
    }
  });

  it("rejects a created entry missing a required field", async () => {
    const { createdAt: _omitted, ...invalid } = readFixture("entries/ready.json");
    const { api, fetchImpl } = clientReturning(() => jsonResponse(invalid, 201));

    const outcome = await createVocabularyEntry(api, createRequest);

    expect(outcome.ok).toBe(false);
    if (!outcome.ok) {
      expect(outcome.reason).toBe("invalid_response");
    }
    expect(String(fetchImpl.mock.calls[0]![0])).toBe(
      `${APPLICATION_ORIGIN}${VOCABULARY_ENTRIES_PATH}`,
    );
  });

  it("accepts a valid created entry and flags a 200 replay", async () => {
    const entry = readFixture("entries/ready.json");
    const created = await createVocabularyEntry(
      clientReturning(() => jsonResponse(entry, 201)).api,
      createRequest,
    );
    const replayed = await createVocabularyEntry(
      clientReturning(() => jsonResponse(entry, 200)).api,
      createRequest,
    );

    expect(created).toEqual({ ok: true, entry, replayed: false });
    expect(replayed).toEqual({ ok: true, entry, replayed: true });
  });

  it("rejects like a transport failure when a success body is cut off", async () => {
    const cutOff = () =>
      new Response(
        new ReadableStream({
          start(controller) {
            controller.error(new TypeError("network connection lost"));
          },
        }),
        { status: 201 },
      );

    await expect(createVocabularyEntry(clientReturning(cutOff).api, createRequest)).rejects.toThrow(
      "network connection lost",
    );
  });

  it("parses a schema-valid error envelope and rejects an invalid one", async () => {
    const error = {
      code: "rate_limited",
      messageId: "error.rate_limited",
      correlationId: "00000000-0000-4000-8000-000000000001",
      context: { retryable: true },
    };
    const valid = await lookupVocabulary(
      clientReturning(() => jsonResponse(error, 429)).api,
      lookupRequest,
    );
    const invalid = await lookupVocabulary(
      clientReturning(() => jsonResponse({ code: "rate_limited" }, 429)).api,
      lookupRequest,
    );

    expect(valid).toEqual({ ok: false, reason: "api_error", status: 429, error });
    expect(invalid.ok).toBe(false);
    if (!invalid.ok) {
      expect(invalid.reason).toBe("invalid_error");
    }
  });

  it("refuses a schema-invalid request before fetch", async () => {
    const { api, fetchImpl } = clientReturning(() => jsonResponse({}, 200));

    const outcome = await lookupVocabulary(
      api,
      readFixture("lookup/schema-invalid/unknown-field.json"),
    );
    // maxProperties beside $ref stays enforced with strictTypes off.
    const eightSelections = await createVocabularyEntry(
      api,
      readFixture("entries/schema-invalid/eight-selections.json"),
    );

    expect(outcome.ok).toBe(false);
    if (!outcome.ok) {
      expect(outcome.reason).toBe("invalid_request");
    }
    expect(eightSelections.ok).toBe(false);
    if (!eightSelections.ok) {
      expect(eightSelections.reason).toBe("invalid_request");
      expect(eightSelections.issues?.some((issue) => issue.keyword === "maxProperties")).toBe(
        true,
      );
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });
});
