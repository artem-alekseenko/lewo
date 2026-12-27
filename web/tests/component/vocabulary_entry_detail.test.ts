/**
 * Draft completion in EntryDetail.vue (018 T050, FR-019, FR-024).
 *
 * The component runs with the real API client and offline queue; only HTTP and
 * the queue storage are test doubles.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import axe from "axe-core";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import { openVocabularyAccountSession } from "@/features/vocabulary/application/account_session";
import {
  retryBackoffMs,
  type VocabularyQueuePersistence,
  type VocabularyQueueRecord,
} from "@/features/vocabulary/application/save_entry";
import type {
  SenseView,
  VocabularyEntry,
  VocabularyEntryDetail,
} from "@/features/vocabulary/domain/vocabulary_contract";
import { VOCABULARY_ENTRIES_PATH } from "@/features/vocabulary/infrastructure/vocabulary_api";
import EntryDetail from "@/features/vocabulary/interface/EntryDetail.vue";
import type { LookupLanguage } from "@/features/vocabulary/interface/LookupView.vue";
import { withSerbianTypedEntry } from "./catalogue_options";

const DRAFT_FIXTURE = JSON.parse(
  readFileSync(
    join(
      import.meta.dirname,
      "../../../contracts/vocabulary/fixtures/v1/entries/draft.json",
    ),
    "utf8",
  ),
) as VocabularyEntry;

/** The draft with catalogue languages only: sr-Latn typed, en selected, ru missing (030 FR-010). */
const DRAFT = withSerbianTypedEntry(DRAFT_FIXTURE, "čestitam");

const ACCOUNT = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const ENTRY_PATH = `${VOCABULARY_ENTRIES_PATH}/${DRAFT.entryId}`;
const CONFIRM_PATH = `${ENTRY_PATH}/selections`;

const RU_SENSE: SenseView = {
  senseId: "01937b2a-0000-7000-8000-00000000a303",
  language: "ru",
  displayForm: "поздравляю",
  status: "candidate",
  attribution: [
    {
      sourceId: "wiktionary-ru",
      sourceName: "Wiktionary",
      entryUrl: "https://ru.wiktionary.org/wiki/x",
      licenceId: "CC-BY-SA-4.0",
      licenceUrl: "https://creativecommons.org/licenses/by-sa/4.0/",
      changeNotice: "Normalised by LEWO.",
    },
  ],
};

const DRAFT_DETAIL: VocabularyEntryDetail = {
  ...DRAFT,
  glossEn: "Expression of congratulation.",
  lexicalCategory: "interjection",
  subjectType: "expression",
  availableForMissing: { ru: [RU_SENSE] },
};

const READY: VocabularyEntry = {
  ...DRAFT,
  status: "ready",
  selections: { ...DRAFT.selections, ru: RU_SENSE },
  missingLanguages: [],
};

const LANGUAGES: readonly LookupLanguage[] = [
  { tag: "ru", name: "Russian", autonym: "русский", direction: "ltr" },
  { tag: "en", name: "English", autonym: "English", direction: "ltr" },
  { tag: "sr-Latn", name: "Serbian (Latin)", autonym: "srpski", direction: "ltr" },
];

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

function pathOf(input: unknown): string {
  return (input instanceof URL ? input : new URL(String(input))).pathname;
}

type Backend = { detail: () => Response; confirm: () => Response | Promise<Response> };

function setup(overrides: Partial<Backend> = {}) {
  const backend: Backend = {
    detail: () => json(DRAFT_DETAIL),
    confirm: () => json(READY),
    ...overrides,
  };
  const fetchImpl = vi.fn<typeof fetch>(async (input) =>
    pathOf(input) === CONFIRM_PATH ? backend.confirm() : backend.detail(),
  );
  const session = openVocabularyAccountSession({
    tokens: new FakeAuthTokenProvider({ kind: "valid", token: FAKE_AUTH_TOKEN }),
    fetch: fetchImpl,
    origin: "https://app.example.test",
    persistence: memoryPersistence(),
  });
  const saveService = session.createSaveService(ACCOUNT);
  const open = async () => {
    const wrapper = mount(EntryDetail, {
      attachTo: document.body.appendChild(document.createElement("main")),
      props: {
        entryId: DRAFT.entryId,
        languages: LANGUAGES,
        locale: "en",
        client: session.client,
        saveService,
      },
    });
    await flushPromises();
    return wrapper;
  };
  const confirmBodies = () =>
    fetchImpl.mock.calls
      .filter(([input]) => pathOf(input) === CONFIRM_PATH)
      .map(([, init]) => JSON.parse(String(init?.body)) as Record<string, unknown>);
  return { backend, saveService, open, confirmBodies };
}

type Wrapper = Awaited<ReturnType<ReturnType<typeof setup>["open"]>>;

const entryStatus = (wrapper: Wrapper) => wrapper.get(".vocabulary-detail__entry-status").text();
const announced = (wrapper: Wrapper) => wrapper.get(".vocabulary-detail__status").text();
const confirmButton = (wrapper: Wrapper) => wrapper.find(".vocabulary-detail__confirm");

describe("vocabulary EntryDetail", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
  });

  afterEach(() => {
    vi.useRealTimers();
    document.body.replaceChildren();
  });

  it("shows a Draft entry with its missing language and becomes Ready after confirm", async () => {
    const { open, confirmBodies, saveService } = setup();
    const wrapper = await open();

    expect(entryStatus(wrapper)).toBe("Draft");
    expect(wrapper.get(".vocabulary-detail__missing").text()).toBe("Missing languages: Russian");
    const typed = wrapper.get('[data-language="sr-Latn"] .vocabulary-detail__form');
    expect(typed.text()).toBe("čestitam");
    expect(typed.attributes("lang")).toBe("sr-Latn");
    expect(typed.attributes("dir")).toBe("ltr");
    expect(wrapper.get('label[for="vocabulary-detail-sense-ru"]').text()).toContain("Russian");
    expect(wrapper.get('[data-language="ru"] a').text()).toBe("Wiktionary entry for поздравляю");
    const button = confirmButton(wrapper);
    expect(button.text()).toBe("Confirm the Russian translation");

    (button.element as HTMLButtonElement).focus();
    await button.trigger("click");
    await flushPromises();

    expect(confirmBodies()).toEqual([
      {
        operationId: expect.stringMatching(/^[0-9a-f-]{36}$/),
        language: "ru",
        senseId: RU_SENSE.senseId,
      },
    ]);
    expect(entryStatus(wrapper)).toBe("Ready");
    expect(announced(wrapper)).toBe("Translation added.");
    expect(wrapper.find(".vocabulary-detail__missing").exists()).toBe(false);
    expect(confirmButton(wrapper).exists()).toBe(false);
    expect(wrapper.get('[data-language="ru"] .vocabulary-detail__form').text()).toBe("поздравляю");
    expect(document.activeElement).toBe(wrapper.get("h2").element);
    expect(await saveService.pending()).toEqual([]);
    wrapper.unmount();
  });

  it("queues the confirm offline and completes it with the same operation id", async () => {
    const { backend, open, confirmBodies, saveService } = setup({
      confirm: () => Promise.reject(new TypeError("Failed to fetch")),
    });
    const wrapper = await open();

    await confirmButton(wrapper).trigger("click");
    await flushPromises();

    expect(entryStatus(wrapper)).toBe("Draft");
    expect(announced(wrapper)).toBe("Saving the translation.");
    expect(confirmButton(wrapper).attributes("disabled")).toBeDefined();
    const [op] = await saveService.pending();
    expect(op).toMatchObject({ kind: "confirm", entryId: DRAFT.entryId, attempts: 1 });

    backend.confirm = () => json(READY);
    await vi.advanceTimersByTimeAsync(retryBackoffMs(1));
    await flushPromises();

    expect(entryStatus(wrapper)).toBe("Ready");
    expect(confirmBodies().map((body) => body.operationId)).toEqual([
      op?.operationId,
      op?.operationId,
    ]);
    expect(await saveService.pending()).toEqual([]);
    wrapper.unmount();
  });

  it("resumes a queued confirm when the entry is opened again", async () => {
    const { backend, open } = setup({
      confirm: () => Promise.reject(new TypeError("Failed to fetch")),
    });
    const first = await open();
    await confirmButton(first).trigger("click");
    await flushPromises();
    first.unmount();

    backend.confirm = () => json(READY);
    const second = await open();
    expect(confirmButton(second).attributes("disabled")).toBeDefined();
    await vi.advanceTimersByTimeAsync(retryBackoffMs(1));
    await flushPromises();

    expect(entryStatus(second)).toBe("Ready");
    second.unmount();
  });

  it("stays Draft with a notice and fresh offers when the offered sense changed", async () => {
    const { backend, open, saveService } = setup({
      confirm: () =>
        json(
          {
            code: "knowledge_changed",
            messageId: "error.knowledge_changed",
            correlationId: "01937b2a-0000-7000-8000-00000000cc01",
          },
          409,
        ),
    });
    const wrapper = await open();
    backend.detail = () => json({ ...DRAFT_DETAIL, availableForMissing: {} });

    await confirmButton(wrapper).trigger("click");
    await flushPromises();

    expect(entryStatus(wrapper)).toBe("Draft");
    expect(announced(wrapper)).toBe("The dictionary data changed. Look up the word again.");
    expect(confirmButton(wrapper).exists()).toBe(false);
    expect(await saveService.pending()).toEqual([]);
    wrapper.unmount();
  });

  it("keeps a withdrawn selected sense and shows a notice next to it", async () => {
    const withdrawn: SenseView = { ...DRAFT.selections.en!, status: "withdrawn" };
    const { open } = setup({
      detail: () =>
        json({ ...DRAFT_DETAIL, selections: { ...DRAFT.selections, en: withdrawn } }),
    });
    const wrapper = await open();

    const english = wrapper.get('[data-language="en"]');
    expect(english.get(".vocabulary-detail__form").text()).toBe("congratulations");
    expect(english.get(".vocabulary-detail__withdrawn").text()).toBe(
      "The dictionary no longer confirms this translation. Your entry keeps it.",
    );
    expect(wrapper.findAll(".vocabulary-detail__withdrawn")).toHaveLength(1);

    vi.useRealTimers();
    const results = await axe.run(wrapper.element as HTMLElement, {
      rules: { "color-contrast": { enabled: false }, "target-size": { enabled: false } },
    });
    expect(results.violations.map((violation) => violation.id)).toEqual([]);
    wrapper.unmount();
  });
});
