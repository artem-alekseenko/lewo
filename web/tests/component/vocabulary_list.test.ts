/**
 * Paging and deletion in VocabularyList.vue (018 T056, FR-024, US3).
 *
 * The component runs with the real API client and offline queue; only HTTP and
 * the queue storage are test doubles. The server double keeps its own entries
 * and pages them newest first behind a cursor.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import axe from "axe-core";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import { openVocabularyAccountSession } from "@/features/vocabulary/application/account_session";
import { vocabularyHomeFromProfile } from "@/features/vocabulary/application/vocabulary_home";
import {
  QUEUED_SAVE_TTL_MS,
  retryBackoffMs,
  type VocabularyQueuePersistence,
  type VocabularyQueueRecord,
} from "@/features/vocabulary/application/save_entry";
import type { VocabularyEntry } from "@/features/vocabulary/domain/vocabulary_contract";
import {
  OPERATION_ID_HEADER,
  VOCABULARY_ENTRIES_PATH,
} from "@/features/vocabulary/infrastructure/vocabulary_api";
import VocabularyList from "@/features/vocabulary/interface/VocabularyList.vue";
import VocabularyView from "@/features/vocabulary/interface/VocabularyView.vue";
import { ACCOUNT_BINDING_ID, DOG_PROFILE, readyDogEntry } from "../e2e/vocabulary-fixtures";

const HOME = vocabularyHomeFromProfile(DOG_PROFILE, "en")!;
const PAGE_SIZE = 50;

/** Entry `n`; a larger `n` is newer. */
function entry(n: number): VocabularyEntry {
  return {
    ...(readyDogEntry() as unknown as VocabularyEntry),
    entryId: `01937b2a-0000-7000-8000-${String(n).padStart(12, "0")}`,
    createdAt: new Date(Date.UTC(2026, 11, 1, 0, n)).toISOString(),
  };
}

const newestFirst = (from: number, to: number) =>
  Array.from({ length: from - to + 1 }, (_, index) => entry(from - index));

function memoryPersistence(): VocabularyQueuePersistence {
  const records = new Map<string, VocabularyQueueRecord>();
  return {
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
}

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function apiError(code: string, status: number): Response {
  return json(
    {
      code,
      messageId: `error.${code}`,
      correlationId: "01937b2a-0000-7000-8000-00000000cc01",
    },
    status,
  );
}

function setup(initial: readonly VocabularyEntry[]) {
  const server = {
    entries: [...initial],
    /** Replaces the regular answer of a method. */
    override: {} as Partial<Record<"GET" | "POST" | "DELETE", () => Response | Promise<Response>>>,
  };
  const fetchImpl = vi.fn<typeof fetch>(async (input, init) => {
    const url = new URL(String(input));
    const method = init?.method as "GET" | "POST" | "DELETE";
    const answer = server.override[method];
    if (answer !== undefined) {
      return answer();
    }
    if (method === "DELETE") {
      server.entries = server.entries.filter((item) => !url.pathname.endsWith(item.entryId));
      return new Response(null, { status: 204 });
    }
    if (url.pathname !== VOCABULARY_ENTRIES_PATH) {
      return apiError("not_found", 404);
    }
    // The cursor names the last entry of the previous page.
    const cursor = url.searchParams.get("cursor");
    const start = server.entries.findIndex((item) => item.entryId === cursor) + 1;
    const page = server.entries.slice(start, start + PAGE_SIZE);
    const more = start + PAGE_SIZE < server.entries.length;
    return json({ entries: page, ...(more ? { nextCursor: page.at(-1)?.entryId } : {}) });
  });
  const session = openVocabularyAccountSession({
    tokens: new FakeAuthTokenProvider({ kind: "valid", token: FAKE_AUTH_TOKEN }),
    fetch: fetchImpl,
    origin: "https://app.example.test",
    persistence: memoryPersistence(),
  });
  const saveService = session.createSaveService(ACCOUNT_BINDING_ID);
  const attachTo = () => document.body.appendChild(document.createElement("main"));
  const open = async () => {
    const wrapper = mount(VocabularyList, {
      attachTo: attachTo(),
      props: {
        languages: HOME.languages,
        learningLanguage: HOME.learningLanguage,
        locale: "en",
        client: session.client,
        saveService,
      },
    });
    await flushPromises();
    return wrapper;
  };
  const openView = async () => {
    const wrapper = mount(VocabularyView, {
      attachTo: attachTo(),
      props: { home: HOME, client: session.client, saveService, locale: "en" },
    });
    await flushPromises();
    return wrapper;
  };
  const deletes = () =>
    fetchImpl.mock.calls
      .filter(([, init]) => init?.method === "DELETE")
      .map(([input, init]) => ({
        path: new URL(String(input)).pathname,
        operationId: new Headers(init?.headers).get(OPERATION_ID_HEADER),
      }));
  return { server, saveService, open, openView, deletes };
}

type Wrapper = Awaited<ReturnType<ReturnType<typeof setup>["open"]>>;

const shownIds = (wrapper: Wrapper) =>
  wrapper.findAll("[data-entry-id]").map((row) => row.attributes("data-entry-id"));
const ids = (items: readonly VocabularyEntry[]) => items.map((item) => item.entryId);
const announced = (wrapper: Wrapper) => wrapper.get(".vocabulary-list__status").text();
const row = (wrapper: Wrapper, n: number) =>
  wrapper.get(`[data-entry-id="${entry(n).entryId}"]`);

async function more(wrapper: Wrapper): Promise<void> {
  await wrapper.get(".vocabulary-list__more").trigger("click");
  await flushPromises();
}

async function deleteEntry(wrapper: Wrapper, n: number): Promise<void> {
  await row(wrapper, n).get(".vocabulary-list__delete").trigger("click");
  await flushPromises();
  await row(wrapper, n).get(".vocabulary-list__confirm").trigger("click");
  await flushPromises();
}

describe("vocabulary VocabularyList", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
  });

  afterEach(() => {
    vi.useRealTimers();
    document.body.replaceChildren();
  });

  it("pages 120 entries once each, newest first, while 10 are added (AC-US3-001)", async () => {
    const { server, open } = setup(newestFirst(120, 1));
    const wrapper = await open();
    expect(shownIds(wrapper)).toEqual(ids(newestFirst(120, 71)));

    server.entries.unshift(...newestFirst(130, 121));
    const button = wrapper.get<HTMLButtonElement>(".vocabulary-list__more");
    expect(button.text()).toBe("Show more entries");
    button.element.focus();
    await more(wrapper);
    expect(document.activeElement).toBe(button.element);
    await more(wrapper);

    expect(shownIds(wrapper)).toEqual(ids(newestFirst(120, 1)));
    expect(announced(wrapper)).toBe("120 entries shown.");
    expect(wrapper.find(".vocabulary-list__more").exists()).toBe(false);
    // The button is gone; focus continues at the first entry of the last page.
    expect(document.activeElement).toBe(row(wrapper, 20).get("button").element);
    wrapper.unmount();
  });

  it("shows the learning form first, its translations, date and attribution", async () => {
    const { open } = setup([
      { ...entry(1), status: "draft", missingLanguages: ["ru"] },
    ]);
    const wrapper = await open();

    const forms = row(wrapper, 1).findAll(".vocabulary-list__form");
    expect(forms.map((form) => form.attributes("lang"))).toEqual(["en", "ru", "sr-Latn"]);
    expect(forms[0]?.text()).toBe("dog");
    expect(forms[2]?.text()).toBe("pas");
    expect(forms[2]?.attributes("dir")).toBe("ltr");
    expect(row(wrapper, 1).get('[data-language="ru"] a').text()).toBe("Wiktionary entry for собака");
    expect(row(wrapper, 1).text()).toContain("Draft");
    expect(row(wrapper, 1).get("time").text()).toBe("Added on Dec 1, 2026");
    expect(row(wrapper, 1).get(".vocabulary-list__missing").text()).toBe(
      "Missing languages: Russian",
    );
    wrapper.unmount();
  });

  it("offers a retry after a failed load and an empty message", async () => {
    const { server, open } = setup([]);
    server.override.GET = () => Promise.reject(new TypeError("Failed to fetch"));
    const wrapper = await open();
    expect(announced(wrapper)).toBe("Vocabulary is unavailable. Try again later.");
    expect(wrapper.find(".vocabulary-list__empty").exists()).toBe(false);

    server.override = {};
    expect(wrapper.get(".vocabulary-list__more").text()).toBe("Try again");
    await more(wrapper);
    expect(wrapper.get(".vocabulary-list__empty").text()).toBe("You have no saved entries yet.");
    wrapper.unmount();
  });

  it("restarts from the first page after an invalid cursor without duplicates", async () => {
    const { server, open } = setup(newestFirst(60, 1));
    const wrapper = await open();
    server.override.GET = () => apiError("invalid_cursor", 400);
    await more(wrapper);
    expect(announced(wrapper)).toBe("The list position is no longer valid. Reload the list.");

    server.override = {};
    await more(wrapper);
    await more(wrapper);
    expect(shownIds(wrapper)).toEqual(ids(newestFirst(60, 1)));
    wrapper.unmount();
  });

  it("deletes an entry only after a focused confirmation that can be cancelled", async () => {
    const { open, deletes, saveService } = setup(newestFirst(2, 1));
    const wrapper = await open();
    const ask = () => row(wrapper, 2).get<HTMLButtonElement>(".vocabulary-list__delete");
    expect(ask().text()).toBe("Delete the entry dog");

    await ask().trigger("click");
    await flushPromises();
    const question = row(wrapper, 2).get('[role="group"]');
    expect(document.activeElement).toBe(question.element);
    expect(question.attributes("aria-label")).toBe("Delete the entry dog from your vocabulary?");
    expect(question.findAll("button").map((button) => button.text())).toEqual([
      "Delete entry",
      "Cancel",
    ]);
    await question.trigger("keydown", { key: "Escape" });
    await flushPromises();
    expect(document.activeElement).toBe(ask().element);
    expect(deletes()).toEqual([]);

    await deleteEntry(wrapper, 2);
    expect(deletes()).toEqual([
      {
        path: `${VOCABULARY_ENTRIES_PATH}/${entry(2).entryId}`,
        operationId: expect.stringMatching(/^[0-9a-f-]{36}$/),
      },
    ]);
    expect(shownIds(wrapper)).toEqual(ids([entry(1)]));
    expect(announced(wrapper)).toBe("Entry deleted.");
    expect(document.activeElement).toBe(wrapper.get("h2").element);
    expect(await saveService.pending()).toEqual([]);
    wrapper.unmount();
  });

  it("queues a deletion offline and completes it with the same id after reopening", async () => {
    const { server, open, deletes, saveService } = setup(newestFirst(2, 1));
    server.override.DELETE = () => Promise.reject(new TypeError("Failed to fetch"));
    const first = await open();
    await deleteEntry(first, 2);

    expect(row(first, 2).get(".vocabulary-list__deleting").text()).toBe("Deleting entry.");
    expect(row(first, 2).find("button").exists()).toBe(false);
    const [op] = await saveService.pending();
    expect(op).toMatchObject({ kind: "delete", entryId: entry(2).entryId, attempts: 1 });
    first.unmount();

    // The server committed the first attempt, so the retry finds no entry.
    server.override.DELETE = () => apiError("not_found", 404);
    const second = await open();
    expect(row(second, 2).find(".vocabulary-list__deleting").exists()).toBe(true);
    await vi.advanceTimersByTimeAsync(retryBackoffMs(1));
    await flushPromises();

    expect(shownIds(second)).toEqual(ids([entry(1)]));
    expect(deletes().map((call) => call.operationId)).toEqual([op?.operationId, op?.operationId]);
    expect(await saveService.pending()).toEqual([]);
    second.unmount();
  });

  it("shows a save that was interrupted and sends it after reopening", async () => {
    const { server, open, saveService } = setup([]);
    server.override.POST = () => Promise.reject(new TypeError("Failed to fetch"));
    const selections = Object.fromEntries(
      Object.entries(entry(1).selections).map(([tag, sense]) => [tag, sense.senseId]),
    );
    const outcome = await saveService.save({
      languageSetVersion: 1,
      typedLanguage: "en",
      form: "dog",
      conceptId: entry(1).conceptId,
      selections,
    });
    expect(outcome.kind).toBe("queued");

    const wrapper = await open();
    expect(wrapper.get(".vocabulary-list__saving").text()).toContain("dog");
    expect(wrapper.find(".vocabulary-list__empty").exists()).toBe(false);

    server.override.POST = () => json(entry(1), 201);
    await vi.advanceTimersByTimeAsync(retryBackoffMs(1));
    await flushPromises();
    expect(shownIds(wrapper)).toEqual(ids([entry(1)]));
    expect(wrapper.find(".vocabulary-list__saving").exists()).toBe(false);
    expect(announced(wrapper)).not.toBe("");
    expect(await saveService.pending()).toEqual([]);
    wrapper.unmount();
  });

  it("keeps the entry with a notice when the deletion is rejected or expires", async () => {
    const { server, open, saveService } = setup(newestFirst(1, 1));
    server.override.DELETE = () => apiError("operation_conflict", 409);
    const wrapper = await open();
    await deleteEntry(wrapper, 1);
    expect(announced(wrapper)).not.toBe("");
    expect(announced(wrapper)).not.toBe("Deleting entry.");
    expect(row(wrapper, 1).find(".vocabulary-list__delete").exists()).toBe(true);

    server.override.DELETE = () => Promise.reject(new TypeError("Failed to fetch"));
    await deleteEntry(wrapper, 1);
    vi.setSystemTime(Date.now() + QUEUED_SAVE_TTL_MS);
    await vi.advanceTimersByTimeAsync(retryBackoffMs(1));
    await flushPromises();
    expect(announced(wrapper)).toBe(
      "The deletion was not sent in time. Delete the entry again.",
    );
    expect(row(wrapper, 1).find(".vocabulary-list__delete").exists()).toBe(true);
    expect(await saveService.pending()).toEqual([]);
    wrapper.unmount();
  });

  it("has no axe violations with an open confirmation", async () => {
    const { open } = setup(newestFirst(2, 1));
    const wrapper = await open();
    await row(wrapper, 2).get(".vocabulary-list__delete").trigger("click");
    await flushPromises();

    vi.useRealTimers();
    const results = await axe.run(wrapper.element as HTMLElement, {
      rules: { "color-contrast": { enabled: false }, "target-size": { enabled: false } },
    });
    expect(results.violations.map((violation) => violation.id)).toEqual([]);
    wrapper.unmount();
  });

  it("opens an entry from the vocabulary view and closes it when deleted", async () => {
    const { openView } = setup(newestFirst(2, 1));
    const view = await openView();
    await view.get(`#vocabulary-list-open-${entry(2).entryId}`).trigger("click");
    await flushPromises();
    expect(document.activeElement?.id).toBe("vocabulary-detail-heading");

    await view.get(`#vocabulary-list-delete-${entry(2).entryId}`).trigger("click");
    await view.get(".vocabulary-list__confirm").trigger("click");
    await flushPromises();
    expect(view.find(".vocabulary-detail").exists()).toBe(false);
    expect(view.findAll("[data-entry-id]")).toHaveLength(1);
    view.unmount();
  });
});
