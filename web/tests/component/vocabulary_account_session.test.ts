/**
 * Account binding of vocabulary queue submission (018 T043).
 *
 * A queue drain that is still running when its account session ends must not
 * submit later operations with another account's credentials, and those
 * operations must stay in the original account's queue with the same id.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { h } from "vue";
import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import type { AuthTokenProvider } from "@/app/auth/auth_token_provider";
import type { AuthSession, SessionState } from "@/app/auth/auth_session";
import AccountGate from "@/features/account/AccountGate.vue";
import { openVocabularyAccountSession } from "@/features/vocabulary/application/account_session";
import {
  QUEUED_SAVE_TTL_MS,
  type SaveEntryInput,
  type SaveEntryService,
  type VocabularyQueuePersistence,
  type VocabularyQueueRecord,
} from "@/features/vocabulary/application/save_entry";
import VocabularyGate from "@/features/vocabulary/interface/VocabularyGate.vue";
import VocabularyView from "@/features/vocabulary/interface/VocabularyView.vue";
import { LANGUAGE_PROFILE_PATH } from "@/features/onboarding/infrastructure/profile_api";
import type { VocabularyEntry } from "@/features/vocabulary/domain/vocabulary_contract";
import type { VocabularyApiClient } from "@/features/vocabulary/infrastructure/vocabulary_api";
import { eligiblePolicyState, isAccountPolicySyncRequest } from "../account/policy_test_support";
import { withCatalogueProfile, withSerbianTypedEntry } from "./catalogue_options";

const ORIGIN = "https://app.example.test";
const ACCOUNT_A = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const ACCOUNT_B = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const TOKEN_A = "account-a-id-token";
const TOKEN_B = "account-b-id-token";

/** Entry and profile with catalogue languages only: en, ru and sr-Latn (030 FR-010). */
const ENTRY = withSerbianTypedEntry(
  JSON.parse(
    readFileSync(join(import.meta.dirname, "../../../contracts/vocabulary/fixtures/v1/entries/ready.json"), "utf8"),
  ) as VocabularyEntry,
  "knjiga",
);
const PROFILE = withCatalogueProfile(
  (
    JSON.parse(
      readFileSync(
        join(import.meta.dirname, "../../../contracts/onboarding/fixtures/v1/mutations/accepted.json"),
        "utf8",
      ),
    ) as Record<string, unknown>
  ).profile,
);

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

/** Token provider that follows the currently signed-in account, like Firebase. */
function currentUserTokens(initial: string) {
  const state = { current: initial };
  const tokens: AuthTokenProvider = {
    getValidIdToken: async () => state.current,
    refresh: async () => state.current,
  };
  return { state, tokens };
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function bearer(init: RequestInit | undefined): string | null {
  return new Headers(init?.headers).get("Authorization");
}

/** One account's queue holding one save that is due now. */
function queuedRecord(accountBindingId: string, operationId: string): VocabularyQueueRecord {
  const now = Date.now();
  return {
    accountBindingId,
    operations: [
      {
        kind: "save",
        operationId,
        queuedAt: new Date(now).toISOString(),
        expiresAt: new Date(now + QUEUED_SAVE_TTL_MS).toISOString(),
        attempts: 0,
        form: INPUT.form,
        request: {
          operationId,
          languageSetVersion: INPUT.languageSetVersion,
          typedLanguage: INPUT.typedLanguage,
          conceptId: INPUT.conceptId,
          selections: { ...INPUT.selections },
        },
      },
    ],
  };
}

/** Profile of account A; vocabulary saves are lost on the network, other vocabulary calls refused. */
function gateFetch() {
  return vi.fn<typeof fetch>(async (input, init) => {
    const path = (input instanceof URL ? input : new URL(String(input))).pathname;
    if (path === LANGUAGE_PROFILE_PATH) {
      return jsonResponse(PROFILE);
    }
    if (path === "/api/v1/vocabulary/entries" && init?.method === "POST") {
      throw new TypeError("network connection lost");
    }
    return path.startsWith("/api/v1/vocabulary/")
      ? new Response(null, { status: 405 })
      : jsonResponse({}, 404);
  });
}

function isSaveRequest([input, init]: Parameters<typeof fetch>): boolean {
  const path = (input instanceof URL ? input : new URL(String(input))).pathname;
  return path === "/api/v1/vocabulary/entries" && init?.method === "POST";
}

describe("vocabulary account session (T043)", () => {
  afterEach(() => {
    document.body.replaceChildren();
    vi.restoreAllMocks();
  });

  it("stops a running queue drain from using another account's credentials after an account switch", async () => {
    const { state, tokens } = currentUserTokens(TOKEN_A);
    let answerFirst: (response: Response) => void = () => {};
    const fetchImpl = vi.fn<typeof fetch>(
      () => new Promise<Response>((resolve) => (answerFirst = resolve)),
    );
    const persistence = memoryPersistence();
    const session = openVocabularyAccountSession({ tokens, fetch: fetchImpl, origin: ORIGIN, persistence });
    const service = session.createSaveService(ACCOUNT_A);

    const first = service.save(INPUT);
    await vi.waitFor(() => expect(fetchImpl).toHaveBeenCalledTimes(1));
    const second = service.save({ ...INPUT, form: "knjige" });
    await vi.waitFor(async () => expect(await service.pending()).toHaveLength(2));

    // Account A signs out and account B signs in while A's first save is in flight.
    session.close();
    state.current = TOKEN_B;
    answerFirst(jsonResponse(ENTRY, 201));

    expect((await first).kind).toBe("saved");
    const secondOutcome = await second;
    expect(secondOutcome.kind).toBe("queued");
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    expect(bearer(fetchImpl.mock.calls[0]?.[1])).toBe(`Bearer ${TOKEN_A}`);
    const pending = await persistence.read(ACCOUNT_A);
    expect(pending?.operations.map((op) => op.operationId)).toEqual([secondOutcome.operationId]);
  });

  it("closes the vocabulary session when AccountGate signs the account out", async () => {
    const { state, tokens } = currentUserTokens(TOKEN_A);
    let emit: (value: SessionState) => void = () => {};
    const session: AuthSession = {
      subscribe(listener) {
        emit = listener;
        listener({ signedIn: true, emailVerified: true, pendingLink: false });
        return () => {};
      },
      act: async () => {},
    };
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return jsonResponse(eligiblePolicyState());
      }
      const path = (input instanceof URL ? input : new URL(String(input))).pathname;
      if (path === LANGUAGE_PROFILE_PATH) {
        return jsonResponse(PROFILE);
      }
      return path.startsWith("/api/v1/vocabulary/")
        ? new Response(null, { status: 405 })
        : jsonResponse({}, 404);
    });
    const wrapper = mount(AccountGate, {
      attachTo: document.body.appendChild(document.createElement("div")),
      props: { session, tokens, fetch: fetchImpl, origin: ORIGIN },
      slots: {
        default: (slot: { tokens: AuthTokenProvider }) =>
          h(VocabularyGate, { tokens: slot.tokens, fetch: fetchImpl, origin: ORIGIN }, () => []),
      },
    });
    await vi.waitFor(() => expect(wrapper.findComponent(VocabularyView).exists()).toBe(true));
    const client = wrapper.findComponent(VocabularyView).props("client") as VocabularyApiClient;

    emit({ signedIn: false, emailVerified: false, pendingLink: false });
    await flushPromises();
    expect(wrapper.findComponent(VocabularyGate).exists()).toBe(false);
    state.current = TOKEN_B;
    const calls = fetchImpl.mock.calls.length;

    await client.lookupVocabulary({ language: "sr-Latn", form: "knjiga" }).catch(() => undefined);
    expect(fetchImpl.mock.calls.length).toBe(calls);
    wrapper.unmount();
  });

  it("deletes the queues of other accounts when the vocabulary opens and replays its own (FR-005)", async () => {
    const persistence = memoryPersistence();
    const ownId = "00000000-0000-4000-8000-00000000000a";
    await persistence.update(ACCOUNT_A, () => queuedRecord(ACCOUNT_A, ownId));
    await persistence.update(ACCOUNT_B, () => queuedRecord(ACCOUNT_B, "00000000-0000-4000-8000-00000000000b"));
    const fetchImpl = gateFetch();

    const wrapper = mount(VocabularyGate, {
      attachTo: document.body.appendChild(document.createElement("div")),
      props: { tokens: currentUserTokens(TOKEN_A).tokens, fetch: fetchImpl, origin: ORIGIN, persistence },
      slots: { default: () => [] },
    });
    await vi.waitFor(() => expect(wrapper.findComponent(VocabularyView).exists()).toBe(true));

    expect(await persistence.read(ACCOUNT_B)).toBeUndefined();
    const saveService = wrapper.findComponent(VocabularyView).props("saveService") as SaveEntryService;
    await saveService.replay();
    await vi.waitFor(() => expect(fetchImpl.mock.calls.some(isSaveRequest)).toBe(true));
    const save = fetchImpl.mock.calls.find(isSaveRequest);
    expect(bearer(save?.[1])).toBe(`Bearer ${TOKEN_A}`);
    // The lost save stays queued with the same id for the next replay (FM-001).
    expect((await persistence.read(ACCOUNT_A))?.operations.map((op) => op.operationId)).toEqual([ownId]);
    wrapper.unmount();
  });

  it("opens the vocabulary when deleting the other queues fails", async () => {
    const persistence = memoryPersistence();
    const failing: VocabularyQueuePersistence = {
      ...persistence,
      deleteAllExcept: () => Promise.reject(new Error("indexeddb_unavailable")),
    };

    const wrapper = mount(VocabularyGate, {
      attachTo: document.body.appendChild(document.createElement("div")),
      props: {
        tokens: currentUserTokens(TOKEN_A).tokens,
        fetch: gateFetch(),
        origin: ORIGIN,
        persistence: failing,
      },
      slots: { default: () => [] },
    });

    await vi.waitFor(() => expect(wrapper.findComponent(VocabularyView).exists()).toBe(true));
    wrapper.unmount();
  });
});
