import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import LookupView, {
  type LookupLanguage,
} from "@/features/vocabulary/interface/LookupView.vue";
import type { LookupResult } from "@/features/vocabulary/domain/vocabulary_contract";
import type { LookupVocabularyResult } from "@/features/vocabulary/infrastructure/vocabulary_api";
import { parseLookupResult } from "@/features/vocabulary/infrastructure/vocabulary_validate";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/018-vocabulary-core/contracts/fixtures/v1/lookup",
);

function fixture(name: string): LookupResult {
  const parsed = parseLookupResult(JSON.parse(readFileSync(join(FIXTURES_ROOT, name), "utf8")));
  if (!parsed.ok) {
    throw new Error(`fixture ${name} does not match the schema`);
  }
  return parsed.value;
}

const LANGUAGES: readonly LookupLanguage[] = [
  { tag: "ru", name: "Russian", autonym: "русский", direction: "ltr" },
  { tag: "en", name: "English", autonym: "English", direction: "ltr" },
  { tag: "he", name: "Hebrew", autonym: "עברית", direction: "rtl" },
];

async function lookedUp(response: LookupVocabularyResult) {
  const lookup = vi.fn().mockResolvedValue(response);
  const wrapper = mount(LookupView, {
    props: { languages: LANGUAGES, initialLanguage: "he", locale: "en", lookup },
  });
  await wrapper.get("#vocabulary-lookup-form").setValue("ספר");
  await wrapper.get("form").trigger("submit");
  await flushPromises();
  return { wrapper, lookup };
}

describe("vocabulary LookupView", () => {
  it("offers the set languages and gives the input the chosen lang and dir", async () => {
    const wrapper = mount(LookupView, {
      props: { languages: LANGUAGES, initialLanguage: "he", lookup: vi.fn() },
    });
    const radios = wrapper.findAll<HTMLInputElement>('input[name="vocabulary-lookup-language"]');
    expect(radios.map((radio) => radio.element.value)).toEqual(["ru", "en", "he"]);
    expect(radios[2]?.element.checked).toBe(true);
    expect(wrapper.get('span[lang="he"]').attributes("dir")).toBe("rtl");

    const input = wrapper.get("#vocabulary-lookup-form");
    expect(input.attributes("lang")).toBe("he");
    expect(input.attributes("dir")).toBe("rtl");
    const inputAutonym = () =>
      wrapper.get('label[for="vocabulary-lookup-form"] .vocabulary-lookup__autonym');
    expect(inputAutonym().text()).toBe("(עברית)");
    expect(inputAutonym().attributes("lang")).toBe("he");
    expect(inputAutonym().attributes("dir")).toBe("rtl");

    await radios[0]?.setValue(true);
    expect(input.attributes("lang")).toBe("ru");
    expect(input.attributes("dir")).toBe("ltr");
    expect(inputAutonym().text()).toBe("(русский)");
    expect(inputAutonym().attributes("lang")).toBe("ru");
  });

  it("shows meanings with the native cue, an English gloss and preselected translations", async () => {
    const { wrapper, lookup } = await lookedUp({
      ok: true,
      result: fixture("result-found-he-en-ru.json"),
    });
    expect(lookup).toHaveBeenCalledWith({ language: "he", form: "ספר" });

    const meanings = wrapper.findAll('input[name="vocabulary-lookup-meaning"]');
    expect(meanings).toHaveLength(2);
    expect((meanings[0]?.element as HTMLInputElement).checked).toBe(true);

    const cues = wrapper.findAll(".vocabulary-lookup__cue");
    expect(cues[0]?.text()).toBe("книга");
    expect(cues[0]?.attributes("lang")).toBe("ru");
    const gloss = wrapper.get(".vocabulary-lookup__gloss");
    expect(gloss.attributes("lang")).toBe("en");
    expect(gloss.text()).toBe("A written work bound as a volume.");

    const ruSelect = wrapper.get<HTMLSelectElement>("#vocabulary-lookup-translation-ru");
    expect(ruSelect.element.value).toBe("01937b2a-0000-7000-8000-00000000a103");
    expect(ruSelect.attributes("lang")).toBe("ru");
    const ruLabel = wrapper.get('label[for="vocabulary-lookup-translation-ru"]');
    expect(ruLabel.text()).toContain("Translation in Russian");
    const ruAutonym = ruLabel.get(".vocabulary-lookup__autonym");
    expect(ruAutonym.text()).toBe("(русский)");
    expect(ruAutonym.attributes("lang")).toBe("ru");
    expect(wrapper.get("#vocabulary-lookup-translation-en").element).toBeDefined();
    expect(wrapper.find("#vocabulary-lookup-translation-he").exists()).toBe(false);
    expect(wrapper.get('[role="status"]').text()).toBe("2 meanings");

    const entryLink = wrapper.get('a[href="https://ru.wiktionary.org/wiki/%D0%BA%D0%BD%D0%B8%D0%B3%D0%B0"]');
    expect(entryLink.text()).toBe("Викисловарь entry for книга");
    expect(wrapper.find('a[href="https://creativecommons.org/licenses/by-sa/4.0/"]').text()).toBe(
      "Licence: CC-BY-SA-4.0",
    );
  });

  it("shows the English gloss once when it is the cue", async () => {
    const found = fixture("result-found-he-en-ru.json");
    const [meaning] = found.meanings;
    if (meaning === undefined) throw new Error("fixture has no meaning");
    const cue = { language: "en", text: meaning.glossEn };
    const { wrapper } = await lookedUp({
      ok: true,
      result: { ...found, meanings: [{ ...meaning, cue }] },
    });
    expect(wrapper.get(".vocabulary-lookup__cue").text()).toBe(meaning.glossEn);
    expect(wrapper.find(".vocabulary-lookup__gloss").exists()).toBe(false);
  });

  it("names the base word only when the typed form is an inflection of it", async () => {
    const found = fixture("result-found-he-en-ru.json");
    const [meaning] = found.meanings;
    if (meaning === undefined) throw new Error("fixture has no meaning");
    const served = (displayForm: string): LookupVocabularyResult => ({
      ok: true,
      result: {
        ...found,
        meanings: [{ ...meaning, typed: { ...meaning.typed, language: "en", displayForm } }],
      },
    });
    const lookup = vi.fn().mockResolvedValue(served("thing"));
    const wrapper = mount(LookupView, {
      props: { languages: LANGUAGES, initialLanguage: "en", locale: "en", lookup },
    });
    const search = async (form: string) => {
      await wrapper.get("#vocabulary-lookup-form").setValue(form);
      await wrapper.get("form").trigger("submit");
      await flushPromises();
    };
    await search(" things ");
    expect(wrapper.get('[role="status"] .vocabulary-lookup__base-form').text()).toBe(
      "Showing results for “thing”; “things” is a form of this word.",
    );
    expect(wrapper.find(".vocabulary-lookup__word").exists()).toBe(false);
    await search("Thing");
    expect(wrapper.find(".vocabulary-lookup__base-form").exists()).toBe(false);
  });

  describe("the word of each meaning (025 FR-006)", () => {
    const found = fixture("result-found-he-en-ru.json");
    const [first, second] = found.meanings;
    if (first === undefined || second === undefined) throw new Error("fixture has two meanings");
    const ofWords = (firstWord: string, secondWord: string): LookupVocabularyResult => ({
      ok: true,
      result: {
        ...found,
        meanings: [
          { ...first, typed: { ...first.typed, language: "en", displayForm: firstWord } },
          { ...second, typed: { ...second.typed, language: "en", displayForm: secondWord } },
        ],
      },
    });
    const searchEnglish = async (response: LookupVocabularyResult, form: string) => {
      const wrapper = mount(LookupView, {
        props: {
          languages: LANGUAGES,
          initialLanguage: "en",
          locale: "en",
          lookup: vi.fn().mockResolvedValue(response),
        },
      });
      await wrapper.get("#vocabulary-lookup-form").setValue(form);
      await wrapper.get("form").trigger("submit");
      await flushPromises();
      return wrapper;
    };

    it("names the other word inside the label of its meanings in a mixed result", async () => {
      const wrapper = await searchEnglish(ofWords("tarpaulin", "tarp"), "tarp");
      const rows = wrapper.findAll(".vocabulary-lookup__meaning");
      const word = rows[0]?.get("label .vocabulary-lookup__word");
      expect(word?.text()).toBe("Meaning of the word tarpaulin");
      const form = word?.get(".vocabulary-lookup__word-form");
      expect(form?.text()).toBe("tarpaulin");
      expect(form?.attributes("lang")).toBe("en");
      expect(form?.attributes("dir")).toBe("ltr");
      expect(rows[1]?.find(".vocabulary-lookup__word").exists()).toBe(false);
      expect(wrapper.find(".vocabulary-lookup__base-form").exists()).toBe(false);
    });

    it("names one other word only in the line above the list", async () => {
      const wrapper = await searchEnglish(ofWords("tarpaulin", "Tarpaulin"), "tarp");
      expect(wrapper.get('[role="status"] .vocabulary-lookup__base-form').text()).toBe(
        "Showing results for “tarpaulin”; “tarp” is a form of this word.",
      );
      expect(wrapper.find(".vocabulary-lookup__word").exists()).toBe(false);
    });

    it("names no word when all meanings belong to the typed word", async () => {
      const wrapper = await searchEnglish(ofWords("tarp", "tarp"), "Tarp");
      expect(wrapper.find(".vocabulary-lookup__base-form").exists()).toBe(false);
      expect(wrapper.find(".vocabulary-lookup__word").exists()).toBe(false);
    });

    it("gives the word the lang and dir of the lookup language", async () => {
      const { wrapper } = await lookedUp({
        ok: true,
        result: {
          ...found,
          meanings: [first, { ...second, typed: { ...second.typed, displayForm: "סְפָרִים" } }],
        },
      });
      const form = wrapper.get(".vocabulary-lookup__word-form");
      expect(form.text()).toBe("סְפָרִים");
      expect(form.attributes("lang")).toBe("he");
      expect(form.attributes("dir")).toBe("rtl");
    });

    it("names color and colour but not colours when colours keeps its own meanings (AC-US2-001)", async () => {
      const ruSense = first.translations.ru?.[0];
      if (ruSense === undefined) throw new Error("fixture has a Russian translation");
      const ownMeaning = (index: number, displayForm: string) => {
        const id = (kind: string) => `01937b2a-0000-7000-8000-00000000${kind}${index}`;
        return {
          ...first,
          conceptId: id("c00"),
          typed: { ...first.typed, senseId: id("e00"), language: "en", displayForm },
          translations: {
            ru: [{ ...ruSense, senseId: id("f00") }],
          },
          preselected: { ru: id("f00") },
        };
      };
      const wrapper = await searchEnglish(
        {
          ok: true,
          result: {
            ...found,
            meanings: [ownMeaning(1, "color"), ownMeaning(2, "colour"), ownMeaning(3, "colours")],
          },
        },
        "colours",
      );
      const rows = wrapper.findAll(".vocabulary-lookup__meaning");
      expect(rows).toHaveLength(3);
      expect(rows[0]?.get("label .vocabulary-lookup__word-form").text()).toBe("color");
      expect(rows[1]?.get("label .vocabulary-lookup__word-form").text()).toBe("colour");
      expect(rows[2]?.find(".vocabulary-lookup__word").exists()).toBe(false);
      expect(wrapper.find(".vocabulary-lookup__base-form").exists()).toBe(false);

      const radios = wrapper.findAll<HTMLInputElement>('input[name="vocabulary-lookup-meaning"]');
      expect(radios.map((radio) => radio.element.checked)).toEqual([true, false, false]);

      await radios[2]?.setValue(true);
      await wrapper.get(".vocabulary-lookup__save").trigger("click");
      expect(wrapper.emitted("save")?.[0]).toEqual([
        {
          typedLanguage: "en",
          conceptId: "01937b2a-0000-7000-8000-00000000c003",
          languageSetVersion: 4,
          selections: {
            en: "01937b2a-0000-7000-8000-00000000e003",
            ru: "01937b2a-0000-7000-8000-00000000f003",
          },
        },
      ]);
    });
  });

  it("does not take vowel points for another word", async () => {
    const { wrapper } = await lookedUp({
      ok: true,
      result: fixture("result-found-he-en-ru.json"),
    });
    expect(wrapper.find(".vocabulary-lookup__base-form").exists()).toBe(false);
  });

  it("switches meaning and emits the chosen selection on save", async () => {
    const { wrapper } = await lookedUp({
      ok: true,
      result: fixture("result-found-he-en-ru.json"),
    });
    await wrapper.findAll('input[name="vocabulary-lookup-meaning"]')[1]?.setValue(true);
    // The first meaning's Russian cue stays visible, so its attribution stays next to it.
    const firstRow = wrapper.findAll(".vocabulary-lookup__meaning")[0];
    expect(firstRow?.get(".vocabulary-lookup__cue").text()).toBe("книга");
    expect(
      firstRow
        ?.get('a[href="https://ru.wiktionary.org/wiki/%D0%BA%D0%BD%D0%B8%D0%B3%D0%B0"]')
        .text(),
    ).toBe("Викисловарь entry for книга");
    expect(firstRow?.get('a[href="https://he.wiktionary.org/wiki/%D7%A1%D7%A4%D7%A8"]').text()).toBe(
      "Wiktionary entry for סֵפֶר",
    );
    expect(
      wrapper.find('#vocabulary-lookup-translation-ru ~ ul a[href^="https://ru.wiktionary"]').exists(),
    ).toBe(false);
    expect(
      wrapper.get<HTMLSelectElement>("#vocabulary-lookup-translation-en").element.value,
    ).toBe("01937b2a-0000-7000-8000-00000000b202");

    await wrapper.get(".vocabulary-lookup__save").trigger("click");
    expect(wrapper.emitted("save")?.[0]).toEqual([
      {
        typedLanguage: "he",
        conceptId: "01937b2a-0000-7000-8000-00000000c002",
        languageSetVersion: 4,
        selections: {
          he: "01937b2a-0000-7000-8000-00000000b201",
          ru: "01937b2a-0000-7000-8000-00000000b203",
          en: "01937b2a-0000-7000-8000-00000000b202",
        },
      },
    ]);
  });

  it("announces an API error in the live region", async () => {
    const { wrapper } = await lookedUp({
      ok: false,
      reason: "api_error",
      status: 429,
      error: { code: "rate_limited", messageId: "error.rate_limited", correlationId: "c-1" },
    });
    expect(wrapper.get('[role="status"]').text()).toBe("Too many requests. Try again later.");
    expect(wrapper.find('input[name="vocabulary-lookup-meaning"]').exists()).toBe(false);
  });
});
