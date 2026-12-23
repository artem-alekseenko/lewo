<script lang="ts" setup>
/**
 * Vocabulary lookup and meaning choice (T041, FR-024, spec Clarifications).
 *
 * - The lookup language is chosen from the user's LanguageSet; the form input
 *   carries that language's `lang` and catalogue `dir`.
 * - Meanings form a native radio group. The native-language cue is the main
 *   line; the English source gloss is a second line marked `lang="en"`, unless
 *   the cue is that gloss.
 * - Each other language of the set has a translation select preset to the
 *   server's `preselected` sense; the user may change it before saving.
 * - The form input and translation labels carry the language autonym with its
 *   own `lang` and `dir` (spec Accessibility).
 * - Attribution links sit next to every piece of dictionary text: each meaning
 *   row links its native cue's sense and its typed sense (gloss).
 *
 * Saving is not performed here: the view emits the chosen selection.
 */
import { computed, ref } from "vue";
import { formatMessage, type MessageArgument } from "@/shared/i18n";
import type {
  Attribution,
  LanguageTag,
  LookupRequest,
  LookupResult,
  Meaning,
  SenseId,
  SenseView,
} from "../domain/vocabulary_contract";
import type { LookupVocabularyResult } from "../infrastructure/vocabulary_api";

export type LookupLanguage = {
  readonly tag: LanguageTag;
  /** Language name in the UI locale. */
  readonly name: string;
  /** Language name in the language itself. */
  readonly autonym: string;
  readonly direction: "ltr" | "rtl";
};

export type LookupSelection = {
  readonly typedLanguage: LanguageTag;
  readonly conceptId: string;
  readonly languageSetVersion: number;
  readonly selections: Readonly<Record<LanguageTag, SenseId>>;
};

const props = defineProps<{
  /** The user's LanguageSet in display order. */
  languages: readonly LookupLanguage[];
  /** Default lookup language (the learning language). */
  initialLanguage?: LanguageTag;
  locale?: string;
  lookup: (request: LookupRequest) => Promise<LookupVocabularyResult>;
}>();

const emit = defineEmits<{
  save: [selection: LookupSelection];
}>();

const idPrefix = "vocabulary-lookup";

const language = ref<LanguageTag>(
  props.languages.some((item) => item.tag === props.initialLanguage)
    ? (props.initialLanguage as LanguageTag)
    : (props.languages[0]?.tag ?? ""),
);
const form = ref("");
const searching = ref(false);
const result = ref<LookupResult | undefined>(undefined);
const lookedUpLanguage = ref<LanguageTag>("");
const lookedUpForm = ref("");
const statusText = ref("");
const chosenConceptId = ref<string | undefined>(undefined);
const selections = ref<Record<string, Record<LanguageTag, SenseId>>>({});
let requestSequence = 0;

function t(messageId: string, args: readonly MessageArgument[] = []): string {
  return formatMessage(messageId, { locale: props.locale, arguments: args });
}

function text(name: string, value: string): MessageArgument {
  return { kind: "text", name, value };
}

function languageOf(tag: LanguageTag): LookupLanguage {
  return (
    props.languages.find((item) => item.tag === tag) ?? {
      tag,
      name: tag,
      autonym: tag,
      direction: "ltr",
    }
  );
}

function directionOf(tag: LanguageTag): "ltr" | "rtl" {
  return languageOf(tag).direction;
}

const inputLanguage = computed(() => languageOf(language.value));

const meanings = computed((): readonly Meaning[] => result.value?.meanings ?? []);

/** Case, stress marks and vowel points alone do not make another word. */
function sameWord(left: string, right: string): boolean {
  const collator = new Intl.Collator(lookedUpLanguage.value, { sensitivity: "base" });
  return collator.compare(left, right) === 0;
}

/** The meanings belong to more than one word, e.g. a full word and its short form. */
const mixedWords = computed(() => {
  const first = meanings.value[0]?.typed.displayForm;
  return (
    first !== undefined &&
    meanings.value.some((meaning) => !sameWord(meaning.typed.displayForm, first))
  );
});

/**
 * Names the one word whose meanings are shown when it is not the typed one: lookup
 * serves the base word of an inflection or the full word of a short form (025 FR-006).
 */
const baseFormText = computed(() => {
  const word = meanings.value[0]?.typed.displayForm;
  if (word === undefined || mixedWords.value || sameWord(word, lookedUpForm.value)) {
    return "";
  }
  return t("vocabulary.lookup.base_form", [text("word", word), text("typed", lookedUpForm.value)]);
});

/** The word a meaning row names: only in a mixed result and only when not the typed one. */
function meaningWord(meaning: Meaning): string | undefined {
  const word = meaning.typed.displayForm;
  return mixedWords.value && !sameWord(word, lookedUpForm.value) ? word : undefined;
}

const chosenMeaning = computed(() =>
  meanings.value.find((meaning) => meaning.conceptId === chosenConceptId.value),
);

/** Other languages of the set that have translations, in set order. */
const translationLanguages = computed((): readonly LanguageTag[] => {
  const meaning = chosenMeaning.value;
  if (meaning === undefined) {
    return [];
  }
  return props.languages
    .map((item) => item.tag)
    .filter(
      (tag) =>
        tag !== lookedUpLanguage.value && (meaning.translations[tag]?.length ?? 0) > 0,
    );
});

function sensesFor(tag: LanguageTag): readonly SenseView[] {
  return chosenMeaning.value?.translations[tag] ?? [];
}

function selectedSense(tag: LanguageTag): SenseView | undefined {
  const conceptId = chosenConceptId.value;
  if (conceptId === undefined) {
    return undefined;
  }
  const senseId = selections.value[conceptId]?.[tag];
  return sensesFor(tag).find((sense) => sense.senseId === senseId);
}

function onSelectTranslation(tag: LanguageTag, event: Event): void {
  const conceptId = chosenConceptId.value;
  if (conceptId === undefined) {
    return;
  }
  const value = (event.target as HTMLSelectElement).value;
  selections.value = {
    ...selections.value,
    [conceptId]: { ...selections.value[conceptId], [tag]: value },
  };
}

function outcomeText(value: LookupResult): string {
  switch (value.outcome) {
    case "not_found":
      return t("vocabulary.lookup.not_found");
    case "partial":
      return t("vocabulary.lookup.partial");
    case "source_unavailable":
      return t("vocabulary.lookup.source_unavailable");
    default:
      return t("vocabulary.meanings.count", [
        { kind: "integer", name: "n", value: value.meanings.length },
      ]);
  }
}

function failureText(response: LookupVocabularyResult): string {
  if (!response.ok && response.error !== undefined) {
    const message = t(`error.${response.error.code}`);
    if (message.length > 0) {
      return message;
    }
  }
  return t("error.temporarily_unavailable");
}

async function onSubmit(): Promise<void> {
  const typed = form.value;
  if (typed.trim().length === 0 || language.value.length === 0) {
    return;
  }
  const sequence = ++requestSequence;
  const typedLanguage = language.value;
  searching.value = true;
  statusText.value = t("vocabulary.lookup.searching");
  let response: LookupVocabularyResult;
  try {
    response = await props.lookup({ language: typedLanguage, form: typed });
  } catch {
    response = { ok: false, reason: "api_error" };
  }
  if (sequence !== requestSequence) {
    return;
  }
  searching.value = false;
  if (!response.ok) {
    result.value = undefined;
    chosenConceptId.value = undefined;
    statusText.value = failureText(response);
    return;
  }
  const value = response.result;
  result.value = value;
  lookedUpLanguage.value = typedLanguage;
  lookedUpForm.value = typed.trim();
  selections.value = Object.fromEntries(
    value.meanings.map((meaning) => [meaning.conceptId, { ...meaning.preselected }]),
  );
  chosenConceptId.value = value.meanings[0]?.conceptId;
  statusText.value = outcomeText(value);
}

function onSave(): void {
  const value = result.value;
  const meaning = chosenMeaning.value;
  if (value === undefined || meaning === undefined) {
    return;
  }
  // The looked-up word is a sense of the entry too (FR-004). Without it no entry
  // could become Ready.
  const chosen: Record<LanguageTag, SenseId> = {
    [lookedUpLanguage.value]: meaning.typed.senseId,
  };
  for (const tag of translationLanguages.value) {
    const sense = selectedSense(tag);
    if (sense !== undefined) {
      chosen[tag] = sense.senseId;
    }
  }
  emit("save", {
    typedLanguage: lookedUpLanguage.value,
    conceptId: meaning.conceptId,
    languageSetVersion: value.languageSetVersion,
    selections: chosen,
  });
}

/**
 * The sense the native cue was taken from. The server builds a native cue from
 * the preselected sense of the cue language (FR-002). Any other cue is the
 * English gloss of the typed sense, whose attribution the meaning row shows.
 */
function cueSense(meaning: Meaning): SenseView | undefined {
  const cueLanguage = meaning.cue.language;
  const preselectedId = meaning.preselected[cueLanguage];
  const sense = meaning.translations[cueLanguage]?.find(
    (item) => item.senseId === preselectedId,
  );
  return sense?.displayForm === meaning.cue.text ? sense : undefined;
}

type AttributionLink = {
  readonly key: string;
  readonly entryUrl: string;
  readonly entryText: string;
  readonly licenceUrl: string;
  readonly licenceText: string;
};

function attributionLinks(senses: readonly (SenseView | undefined)[]): AttributionLink[] {
  return senses.flatMap((sense) =>
    sense === undefined
      ? []
      : sense.attribution.map((attribution: Attribution) => ({
          key: `${sense.senseId}-${attribution.sourceId}`,
          entryUrl: attribution.entryUrl,
          entryText: t("vocabulary.attribution.entry_link", [
            text("source", attribution.sourceName),
            text("form", sense.displayForm),
          ]),
          licenceUrl: attribution.licenceUrl,
          licenceText: t("vocabulary.attribution.licence_link", [
            text("licence", attribution.licenceId),
          ]),
        })),
  );
}

/** Meaning-row attribution: the native cue's sense, then the typed sense (gloss). */
function meaningLinks(meaning: Meaning): AttributionLink[] {
  return attributionLinks([cueSense(meaning), meaning.typed]);
}
</script>

<template>
  <section class="vocabulary-lookup" :aria-labelledby="`${idPrefix}-heading`">
    <h2 :id="`${idPrefix}-heading`" class="vocabulary-lookup__heading">
      {{ t("vocabulary.lookup.heading") }}
    </h2>

    <form class="vocabulary-lookup__form" @submit.prevent="onSubmit">
      <fieldset class="vocabulary-lookup__languages">
        <legend>{{ t("vocabulary.lookup.language_label") }}</legend>
        <label
          v-for="item in languages"
          :key="item.tag"
          class="vocabulary-lookup__language"
        >
          <input
            v-model="language"
            type="radio"
            :name="`${idPrefix}-language`"
            :value="item.tag"
          />
          <span>{{ item.name }}</span>
          <span
            v-if="item.autonym !== item.name"
            :lang="item.tag"
            :dir="item.direction"
          >({{ item.autonym }})</span>
        </label>
      </fieldset>

      <label :for="`${idPrefix}-form`">
        {{ t("vocabulary.lookup.input_label") }}
        <span
          class="vocabulary-lookup__autonym"
          :lang="inputLanguage.tag"
          :dir="inputLanguage.direction"
        >({{ inputLanguage.autonym }})</span>
      </label>
      <input
        :id="`${idPrefix}-form`"
        v-model="form"
        type="text"
        autocomplete="off"
        :lang="inputLanguage.tag"
        :dir="inputLanguage.direction"
      />
      <button type="submit" :disabled="searching">
        {{ t("vocabulary.lookup.submit") }}
      </button>
    </form>

    <p class="vocabulary-lookup__status" role="status" aria-live="polite">
      <span v-if="baseFormText" class="vocabulary-lookup__base-form">{{ baseFormText }}</span>
      {{ statusText }}
    </p>

    <template v-if="meanings.length > 0">
      <fieldset class="vocabulary-lookup__meanings">
        <legend>{{ t("vocabulary.meanings.choose") }}</legend>
        <div
          v-for="meaning in meanings"
          :key="meaning.conceptId"
          class="vocabulary-lookup__meaning"
        >
          <input
            :id="`${idPrefix}-meaning-${meaning.conceptId}`"
            v-model="chosenConceptId"
            type="radio"
            :name="`${idPrefix}-meaning`"
            :value="meaning.conceptId"
          />
          <label :for="`${idPrefix}-meaning-${meaning.conceptId}`">
            <span v-if="meaningWord(meaning) !== undefined" class="vocabulary-lookup__word">
              {{ t("vocabulary.meanings.word_of") }}
              <span
                class="vocabulary-lookup__word-form"
                :lang="lookedUpLanguage"
                :dir="directionOf(lookedUpLanguage)"
              >{{ meaningWord(meaning) }}</span>
            </span>
            <span
              class="vocabulary-lookup__cue"
              :lang="meaning.cue.language"
              :dir="directionOf(meaning.cue.language)"
            >{{ meaning.cue.text }}</span>
            <span v-if="meaning.cue.text !== meaning.glossEn" class="vocabulary-lookup__gloss" lang="en" dir="ltr">{{
              meaning.glossEn
            }}</span>
          </label>
          <ul v-if="meaningLinks(meaning).length > 0" class="vocabulary-lookup__attribution">
            <li v-for="link in meaningLinks(meaning)" :key="link.key">
              <a :href="link.entryUrl" rel="noopener noreferrer" target="_blank">{{
                link.entryText
              }}</a>
              <a :href="link.licenceUrl" rel="noopener noreferrer" target="_blank">{{
                link.licenceText
              }}</a>
            </li>
          </ul>
        </div>
      </fieldset>

      <div
        v-for="tag in translationLanguages"
        :key="tag"
        class="vocabulary-lookup__translation"
      >
        <label :for="`${idPrefix}-translation-${tag}`">
          {{ t("vocabulary.meanings.translation_label", [text("language", languageOf(tag).name)]) }}
          <span
            class="vocabulary-lookup__autonym"
            :lang="tag"
            :dir="directionOf(tag)"
          >({{ languageOf(tag).autonym }})</span>
        </label>
        <select
          :id="`${idPrefix}-translation-${tag}`"
          :lang="tag"
          :dir="directionOf(tag)"
          :value="selectedSense(tag)?.senseId"
          @change="onSelectTranslation(tag, $event)"
        >
          <option
            v-for="sense in sensesFor(tag)"
            :key="sense.senseId"
            :value="sense.senseId"
          >
            {{ sense.displayForm }}
          </option>
        </select>
        <ul
          v-if="attributionLinks([selectedSense(tag)]).length > 0"
          class="vocabulary-lookup__attribution"
        >
          <li v-for="link in attributionLinks([selectedSense(tag)])" :key="link.key">
            <a :href="link.entryUrl" rel="noopener noreferrer" target="_blank">{{
              link.entryText
            }}</a>
            <a :href="link.licenceUrl" rel="noopener noreferrer" target="_blank">{{
              link.licenceText
            }}</a>
          </li>
        </ul>
      </div>

      <button
        type="button"
        class="vocabulary-lookup__save"
        :disabled="chosenMeaning === undefined"
        @click="onSave"
      >
        {{ t("vocabulary.meanings.save") }}
      </button>
    </template>
  </section>
</template>

<style scoped>
.vocabulary-lookup {
  display: flex;
  flex-direction: column;
  gap: 1rem;
  max-inline-size: 40rem;
  color: oklch(0.25 0.03 260);
}

.vocabulary-lookup__heading {
  margin-block: 0;
  font-size: 1.375rem;
}

.vocabulary-lookup__form,
.vocabulary-lookup__translation {
  display: flex;
  flex-wrap: wrap;
  gap: 0.5rem;
  align-items: center;
}

.vocabulary-lookup__languages,
.vocabulary-lookup__meanings {
  display: flex;
  flex-direction: column;
  gap: 0.5rem;
  inline-size: 100%;
}

.vocabulary-lookup__base-form {
  display: block;
  font-weight: 600;
}

.vocabulary-lookup__word {
  display: block;
}

.vocabulary-lookup__word-form {
  font-weight: 600;
}

.vocabulary-lookup__cue {
  display: block;
  font-weight: 600;
}

.vocabulary-lookup__gloss {
  display: block;
}

.vocabulary-lookup__attribution {
  margin-block: 0;
  padding-inline-start: 1.5rem;
  font-size: 0.875rem;
}

/* WCAG 2.2 AA 2.5.8: each attribution link is at least 24 px tall. */
.vocabulary-lookup__attribution a {
  display: inline-block;
  min-block-size: 1.5rem;
  line-height: 1.5rem;
  margin-inline-end: 0.5rem;
  color: oklch(0.38 0.1 260);
}

.vocabulary-lookup a:focus-visible,
.vocabulary-lookup button:focus-visible,
.vocabulary-lookup input:focus-visible,
.vocabulary-lookup select:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}
</style>
