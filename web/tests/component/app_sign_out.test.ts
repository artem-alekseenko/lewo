/**
 * Sign-out deletes every vocabulary queue (032 T005, FR-004, AC-US2-001).
 *
 * App.vue answers the sign-out event of AccountGate through the vocabulary
 * feature. The deletion also runs when the vocabulary was never shown, and a
 * failed or slow deletion neither stops nor delays the sign-out.
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import App from "@/App.vue";
import type {
  VocabularyQueuePersistence,
  VocabularyQueueRecord,
} from "@/features/vocabulary/application/save_entry";
import { isAccountPolicySyncRequest, readPolicyFixture } from "../account/policy_test_support";

const APPLICATION_ORIGIN = "https://app.example.test";
const ACCOUNT_A = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const ACCOUNT_B = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";

function memoryPersistence(ids: readonly string[]) {
  const records = new Map<string, VocabularyQueueRecord>(
    ids.map((id) => [id, { accountBindingId: id, operations: [] }]),
  );
  const persistence: VocabularyQueuePersistence = {
    async read(id) {
      return records.get(id);
    },
    async update(id, mutate) {
      const next = mutate(records.get(id));
      if (next !== undefined) {
        records.set(id, next);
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
  return { records, persistence };
}

/** Policy stays consent-required, so the vocabulary is never shown. */
function consentRequiredFetch() {
  return vi.fn<typeof fetch>(async (input) => {
    if (isAccountPolicySyncRequest(input)) {
      return new Response(
        JSON.stringify(readPolicyFixture("states/consent-required-missing-evidence.json")),
        { status: 200, headers: { "Content-Type": "application/json" } },
      );
    }
    return new Response(null, { status: 404 });
  });
}

function mountApp(persistence: VocabularyQueuePersistence) {
  const attachTo = document.createElement("div");
  document.body.append(attachTo);
  return mount(App, {
    attachTo,
    props: {
      authTokenProvider: new FakeAuthTokenProvider({ kind: "valid", token: FAKE_AUTH_TOKEN }),
      fetch: consentRequiredFetch(),
      origin: APPLICATION_ORIGIN,
      vocabularyPersistence: persistence,
    },
  });
}

async function signOut(wrapper: ReturnType<typeof mountApp>): Promise<void> {
  const button = await vi.waitFor(() => {
    const found = wrapper.findAll("button").find((b) => b.text() === "Выйти");
    expect(found).toBeDefined();
    return found!;
  });
  await button.trigger("click");
  await flushPromises();
}

function expectSignedOut(wrapper: ReturnType<typeof mountApp>): void {
  expect(wrapper.get("#account-title").text()).toBe("Войти в Lewo");
  expect(wrapper.get("#account-feedback").text()).toBe("Вы вышли из аккаунта.");
}

describe("sign-out from App.vue deletes every vocabulary queue (T005)", () => {
  afterEach(() => {
    document.body.replaceChildren();
    vi.restoreAllMocks();
  });

  it("empties the storage although the vocabulary was never shown", async () => {
    const { records, persistence } = memoryPersistence([ACCOUNT_A, ACCOUNT_B]);
    const wrapper = mountApp(persistence);

    await signOut(wrapper);

    expect(wrapper.find(".vocabulary-view").exists()).toBe(false);
    expect(records.size).toBe(0);
    expectSignedOut(wrapper);
    wrapper.unmount();
  });

  it("signs out when the deletion fails", async () => {
    const { records, persistence } = memoryPersistence([ACCOUNT_A]);
    const failing: VocabularyQueuePersistence = {
      ...persistence,
      deleteAllExcept: vi.fn(() => Promise.reject(new Error("indexeddb_unavailable"))),
    };
    const wrapper = mountApp(failing);

    await signOut(wrapper);

    expect(failing.deleteAllExcept).toHaveBeenCalledOnce();
    expect(failing.deleteAllExcept).toHaveBeenCalledWith();
    expect(records.size).toBe(1);
    expectSignedOut(wrapper);
    wrapper.unmount();
  });

  it("does not wait for a deletion that never settles", async () => {
    const { persistence } = memoryPersistence([ACCOUNT_A]);
    const stalled: VocabularyQueuePersistence = {
      ...persistence,
      deleteAllExcept: vi.fn(() => new Promise<void>(() => {})),
    };
    const wrapper = mountApp(stalled);

    await signOut(wrapper);

    expect(stalled.deleteAllExcept).toHaveBeenCalledOnce();
    expectSignedOut(wrapper);
    wrapper.unmount();
  });
});
