/**
 * Shared "dog" fixture for the vocabulary keyboard e2e and accessibility tests
 * (018 T044, AC-US1-001, spec Independent Test).
 *
 * LanguageSet ru (native), en (learning), sr-Latn (target). Looking up "dog"
 * in English returns two meanings; the animal meaning is the second one, so
 * the keyboard flow has to choose it. Serbian (Latin) offers two senses and
 * the server preselects "pas". Bodies follow the generated contract schemas.
 * Every language is a catalogue language (030 FR-010).
 */

export const VOCABULARY_LOOKUPS_PATH = "/api/v1/vocabulary/lookups";
export const VOCABULARY_ENTRIES_PATH = "/api/v1/vocabulary/entries";
export const LANGUAGE_PROFILE_PATH = "/api/v1/language-profile";

const WIKTIONARY = {
  sourceName: "Wiktionary",
  licenceId: "CC-BY-SA-4.0",
  licenceUrl: "https://creativecommons.org/licenses/by-sa/4.0/",
  changeNotice: "Extracted and normalised by LEWO.",
} as const;

function sense(
  senseId: string,
  language: string,
  displayForm: string,
  entryUrl: string,
): Record<string, unknown> {
  return {
    senseId,
    language,
    displayForm,
    status: "candidate",
    attribution: [{ sourceId: `wiktionary-${language.split("-")[0]}`, entryUrl, ...WIKTIONARY }],
  };
}

/** A language option; its key follows the catalogue (`sr-Latn` → `sr_latn`). */
export function option(
  tag: string,
  direction: "ltr" | "rtl",
  name: string,
  nativeName: string,
): Record<string, unknown> {
  const key = tag.toLowerCase().replace("-", "_");
  return {
    optionId: key,
    tag,
    direction,
    supportStatus: "supported",
    displayName: { messageId: `language.${key}.name`, fallbackText: name },
    nativeName,
  };
}

export const ACCOUNT_BINDING_ID = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
export const LANGUAGE_SET_VERSION = 1;

/** LanguageProfileView of a user who completed onboarding with ru, en, sr-Latn. */
export const DOG_PROFILE = {
  accountBindingId: ACCOUNT_BINDING_ID,
  languageSetId: "00000000-0000-4000-8000-000000000011",
  version: LANGUAGE_SET_VERSION,
  acceptedCatalogVersion: 1,
  nativeLanguage: option("ru", "ltr", "Russian", "русский"),
  learningLanguage: option("en", "ltr", "English", "English"),
  targetLanguages: [option("sr-Latn", "ltr", "Serbian (Latin)", "Srpski")],
  updatedAt: "2026-12-20T09:00:00Z",
} as const;

export const ANIMAL_CONCEPT_ID = "01937b2a-0000-7000-8000-00000000d001";
const VERB_CONCEPT_ID = "01937b2a-0000-7000-8000-00000000d002";

export const DOG_SENSES = {
  en: sense("01937b2a-0000-7000-8000-00000000e101", "en", "dog", "https://en.wiktionary.org/wiki/dog"),
  ru: sense(
    "01937b2a-0000-7000-8000-00000000e102",
    "ru",
    "собака",
    "https://ru.wiktionary.org/wiki/%D1%81%D0%BE%D0%B1%D0%B0%D0%BA%D0%B0",
  ),
  "sr-Latn": sense(
    "01937b2a-0000-7000-8000-00000000e103",
    "sr-Latn",
    "pas",
    "https://sr.wiktionary.org/wiki/pas",
  ),
} as const;

const SR_LATN_PUPPY = sense(
  "01937b2a-0000-7000-8000-00000000e104",
  "sr-Latn",
  "štene",
  "https://sr.wiktionary.org/wiki/%C5%A1tene",
);

/** Preselected translations of the animal meaning, keyed by language. */
export const DOG_PRESELECTED = {
  ru: DOG_SENSES.ru.senseId as string,
  "sr-Latn": DOG_SENSES["sr-Latn"].senseId as string,
} as const;

/** LookupResult for "dog" typed in English. */
export const DOG_LOOKUP = {
  outcome: "found",
  languageSetVersion: LANGUAGE_SET_VERSION,
  meanings: [
    {
      conceptId: VERB_CONCEPT_ID,
      subjectType: "word",
      lexicalCategory: "verb",
      typed: sense("01937b2a-0000-7000-8000-00000000e201", "en", "dog", "https://en.wiktionary.org/wiki/dog"),
      cue: { language: "ru", text: "преследовать" },
      glossEn: "To follow persistently.",
      translations: {
        ru: [
          sense(
            "01937b2a-0000-7000-8000-00000000e202",
            "ru",
            "преследовать",
            "https://ru.wiktionary.org/wiki/%D0%BF%D1%80%D0%B5%D1%81%D0%BB%D0%B5%D0%B4%D0%BE%D0%B2%D0%B0%D1%82%D1%8C",
          ),
        ],
        "sr-Latn": [
          sense(
            "01937b2a-0000-7000-8000-00000000e203",
            "sr-Latn",
            "progoniti",
            "https://sr.wiktionary.org/wiki/progoniti",
          ),
        ],
      },
      preselected: {
        ru: "01937b2a-0000-7000-8000-00000000e202",
        "sr-Latn": "01937b2a-0000-7000-8000-00000000e203",
      },
      missingLanguages: [],
      supportCount: 1,
    },
    {
      conceptId: ANIMAL_CONCEPT_ID,
      subjectType: "word",
      lexicalCategory: "noun",
      typed: DOG_SENSES.en,
      cue: { language: "ru", text: "собака" },
      glossEn: "A domesticated canine animal.",
      translations: { ru: [DOG_SENSES.ru], "sr-Latn": [DOG_SENSES["sr-Latn"], SR_LATN_PUPPY] },
      preselected: { ...DOG_PRESELECTED },
      missingLanguages: [],
      supportCount: 3,
    },
  ],
} as const;

/** The Ready VocabularyEntry the server returns for the animal meaning. */
export function readyDogEntry(): Record<string, unknown> {
  return {
    entryId: "01937b2a-0000-7000-8000-00000000f001",
    conceptId: ANIMAL_CONCEPT_ID,
    status: "ready",
    languageSetVersion: LANGUAGE_SET_VERSION,
    typedLanguage: "en",
    selections: { ...DOG_SENSES },
    missingLanguages: [],
    createdAt: "2026-12-20T10:15:30Z",
  };
}
