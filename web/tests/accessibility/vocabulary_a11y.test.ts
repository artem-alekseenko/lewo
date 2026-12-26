/**
 * Automated WCAG 2.2 AA checks for the vocabulary lookup and save flow
 * (018 T044, AC-US1-001, SC-001 proxy, spec Accessibility).
 *
 * The vocabulary view is composed with the real API client and save service.
 * Only HTTP and the save queue storage are test doubles (jsdom has no
 * IndexedDB). Looking up "dog", choosing the animal meaning and saving with
 * the preselected translations uses keyboard activation only. A profile with
 * a Hebrew target renders right-to-left content with dir=rtl. axe-core
 * reports no violations at each step.
 *
 * Layout-dependent axe rules (color-contrast, target-size) are incomplete in
 * jsdom; the browser e2e tests/e2e/vocabulary_lookup.spec.ts runs them.
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import axe from "axe-core";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import { tabbableElements } from "@/features/onboarding/interface/focus";
import { vocabularyHomeFromProfile } from "@/features/vocabulary/application/vocabulary_home";
import {
  createSaveEntryService,
  type VocabularyQueuePersistence,
  type VocabularyQueueRecord,
} from "@/features/vocabulary/application/save_entry";
import { createVocabularyApiClient } from "@/features/vocabulary/infrastructure/vocabulary_api";
import VocabularyView from "@/features/vocabulary/interface/VocabularyView.vue";
import {
  ACCOUNT_BINDING_ID,
  ANIMAL_CONCEPT_ID,
  DOG_LOOKUP,
  DOG_PRESELECTED,
  DOG_SENSES,
  DOG_PROFILE,
  LANGUAGE_SET_VERSION,
  VOCABULARY_ENTRIES_PATH,
  VOCABULARY_LOOKUPS_PATH,
  option,
  readyDogEntry,
} from "../e2e/vocabulary-fixtures";

const APPLICATION_ORIGIN = "https://app.example.test";
const WCAG_22_AA_TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];
const JSDOM_INCOMPLETE_RULES = ["color-contrast", "target-size"] as const;

/**
 * The subject of the right-to-left test is right-to-left content, which no
 * catalogue language can show, so that test builds its own Hebrew target
 * (030 FR-010).
 */
const HEBREW_PROFILE = {
  ...DOG_PROFILE,
  targetLanguages: [option("he", "rtl", "Hebrew", "עברית")],
};

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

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

function backendFetch() {
  return vi.fn<typeof fetch>(async (input, init) => {
    const url = input instanceof URL ? input : new URL(String(input));
    if (url.pathname === VOCABULARY_LOOKUPS_PATH) {
      return jsonResponse(DOG_LOOKUP);
    }
    if (url.pathname === VOCABULARY_ENTRIES_PATH && init?.method === "GET") {
      return jsonResponse({ entries: [] });
    }
    if (url.pathname === VOCABULARY_ENTRIES_PATH) {
      return jsonResponse(readyDogEntry(), 201);
    }
    return jsonResponse({ code: "not_found" }, 404);
  });
}

function postedBodies(
  fetchImpl: ReturnType<typeof backendFetch>,
  path: string,
): Record<string, unknown>[] {
  return fetchImpl.mock.calls
    .filter(
      ([input, init]) =>
        init?.method === "POST" &&
        (input instanceof URL ? input : new URL(String(input))).pathname === path,
    )
    .map(([, init]) => JSON.parse(String(init?.body)) as Record<string, unknown>);
}

function mountVocabulary(fetchImpl: typeof fetch, profile: Record<string, unknown> = DOG_PROFILE) {
  const home = vocabularyHomeFromProfile(profile, "en");
  if (home === undefined) {
    throw new Error("the profile must map to a vocabulary home");
  }
  const api = new AuthenticatedApiClient({
    auth: new FakeAuthTokenProvider({ kind: "valid", token: FAKE_AUTH_TOKEN }),
    fetch: fetchImpl,
    origin: APPLICATION_ORIGIN,
  });
  const client = createVocabularyApiClient(api);
  const saveService = createSaveEntryService({
    accountBindingId: ACCOUNT_BINDING_ID,
    createEntry: (request) => client.createVocabularyEntry(request),
    confirmSense: (entryId, request) => client.confirmVocabularySense(entryId, request),
    deleteEntry: (entryId, operationId) => client.deleteVocabularyEntry(entryId, operationId),
    persistence: memoryPersistence(),
  });
  const attachTo = document.createElement("main");
  document.body.append(attachTo);
  const wrapper = mount(VocabularyView, {
    attachTo,
    props: { home, client, saveService, locale: "en" },
  });
  return { wrapper, saveService };
}

function asHtmlElement(value: unknown): HTMLElement {
  if (!(value instanceof HTMLElement)) {
    throw new Error("expected HTMLElement");
  }
  return value;
}

/** Keyboard activation: focus, the activation key, then the default action. */
async function activateWithKeyboard(element: HTMLElement): Promise<void> {
  element.focus();
  expect(document.activeElement).toBe(element);
  const key = element instanceof HTMLInputElement && element.type === "radio" ? " " : "Enter";
  element.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
  element.click();
  await flushPromises();
}

async function expectWcag22Aa(root: HTMLElement): Promise<void> {
  const results = await axe.run(root, {
    runOnly: { type: "tag", values: WCAG_22_AA_TAGS },
    rules: Object.fromEntries(JSDOM_INCOMPLETE_RULES.map((id) => [id, { enabled: false }])),
  });
  const details = results.violations.map((violation) => ({
    id: violation.id,
    nodes: violation.nodes.map((node) => node.target),
  }));
  expect(details, JSON.stringify(details, null, 2)).toEqual([]);
}

describe("vocabulary WCAG 2.2 AA automated checks (T044)", () => {
  afterEach(() => {
    document.body.replaceChildren();
    vi.restoreAllMocks();
  });

  it("looks up dog, keeps the preselected translations and saves a Ready entry by keyboard (AC-US1-001)", async () => {
    const fetchImpl = backendFetch();
    const { wrapper, saveService } = mountVocabulary(fetchImpl);
    const save_ = vi.spyOn(saveService, "save");
    const root = asHtmlElement(wrapper.element);
    await expectWcag22Aa(root);

    const input = wrapper.get<HTMLInputElement>("#vocabulary-lookup-form");
    expect(tabbableElements(root)).toContain(input.element);
    input.element.focus();
    await input.setValue("dog");
    await activateWithKeyboard(asHtmlElement(wrapper.get('button[type="submit"]').element));
    await vi.waitFor(() => {
      expect(wrapper.get(".vocabulary-lookup__status").text()).toBe("2 meanings");
    });
    expect(postedBodies(fetchImpl, VOCABULARY_LOOKUPS_PATH)).toEqual([
      { language: "en", form: "dog" },
    ]);
    await expectWcag22Aa(root);

    const animal = asHtmlElement(
      wrapper.get(`#vocabulary-lookup-meaning-${ANIMAL_CONCEPT_ID}`).element,
    );
    expect(tabbableElements(root)).toContain(
      wrapper.get('input[name="vocabulary-lookup-meaning"]:checked').element,
    );
    await activateWithKeyboard(animal);
    expect((animal as HTMLInputElement).checked).toBe(true);

    const russian = wrapper.get<HTMLSelectElement>("#vocabulary-lookup-translation-ru");
    const serbian = wrapper.get<HTMLSelectElement>("#vocabulary-lookup-translation-sr-Latn");
    expect(russian.element.value).toBe(DOG_PRESELECTED.ru);
    expect(serbian.element.value).toBe(DOG_PRESELECTED["sr-Latn"]);
    expect(serbian.attributes("lang")).toBe("sr-Latn");
    expect(serbian.attributes("dir")).toBe("ltr");
    expect(
      wrapper
        .get('label[for="vocabulary-lookup-translation-sr-Latn"] [lang="sr-Latn"]')
        .attributes("dir"),
    ).toBe("ltr");
    await expectWcag22Aa(root);

    const save = asHtmlElement(wrapper.get(".vocabulary-lookup__save").element);
    const stops = tabbableElements(root);
    expect(stops).toEqual(expect.arrayContaining([russian.element, serbian.element, save]));
    await activateWithKeyboard(save);
    await vi.waitFor(() => {
      expect(wrapper.get(".vocabulary-view__save-status").text()).toBe("Entry saved.");
    });

    const saves = postedBodies(fetchImpl, VOCABULARY_ENTRIES_PATH);
    expect(saves).toHaveLength(1);
    expect(saves[0]).toMatchObject({
      languageSetVersion: LANGUAGE_SET_VERSION,
      typedLanguage: "en",
      conceptId: ANIMAL_CONCEPT_ID,
      selections: { en: DOG_SENSES.en.senseId, ...DOG_PRESELECTED },
    });
    const outcome = await save_.mock.results[0]?.value;
    expect(outcome).toMatchObject({
      kind: "saved",
      entry: { status: "ready", conceptId: ANIMAL_CONCEPT_ID, missingLanguages: [] },
    });
    expect(wrapper.get(".vocabulary-view__save-status").attributes("aria-live")).toBe("polite");
    await expectWcag22Aa(root);
    wrapper.unmount();
  });

  it("renders Hebrew with dir=rtl when chosen by keyboard", async () => {
    const { wrapper } = mountVocabulary(backendFetch(), HEBREW_PROFILE);
    const root = asHtmlElement(wrapper.element);
    const hebrewAutonym = wrapper.get('.vocabulary-lookup__language span[lang="he"]');
    expect(hebrewAutonym.attributes("dir")).toBe("rtl");

    await activateWithKeyboard(
      asHtmlElement(wrapper.get('input[name="vocabulary-lookup-language"][value="he"]').element),
    );
    const input = wrapper.get("#vocabulary-lookup-form");
    expect(input.attributes("lang")).toBe("he");
    expect(input.attributes("dir")).toBe("rtl");
    expect(
      wrapper.get('label[for="vocabulary-lookup-form"] .vocabulary-lookup__autonym').attributes("dir"),
    ).toBe("rtl");
    await expectWcag22Aa(root);
    wrapper.unmount();
  });
});
