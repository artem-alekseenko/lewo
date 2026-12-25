/**
 * The five catalogue options of feature 030 as ScreenDocument catalog
 * languages: en, ru, sr, sr-Cyrl and sr-Latn. The contract fixtures under
 * specs/ keep their own languages; component tests put these options in place
 * of the fixture languages and keep the fixture snapshot id.
 *
 * No catalogue language is right-to-left. Plain `sr` requires a script.
 */
import type { VocabularyEntry } from "@/features/vocabulary/domain/vocabulary_contract";

type CatalogueOptionSeed = {
  readonly tag: string;
  readonly baseLanguage: string;
  readonly nameKey: string;
  readonly fallbackText: string;
  readonly requiresExplicitScript: boolean;
};

const CATALOGUE_OPTION_SEEDS: readonly CatalogueOptionSeed[] = [
  { tag: "en", baseLanguage: "en", nameKey: "en", fallbackText: "EN", requiresExplicitScript: false },
  { tag: "ru", baseLanguage: "ru", nameKey: "ru", fallbackText: "RU", requiresExplicitScript: false },
  { tag: "sr", baseLanguage: "sr", nameKey: "sr", fallbackText: "SR", requiresExplicitScript: true },
  { tag: "sr-Cyrl", baseLanguage: "sr", nameKey: "sr_cyrl", fallbackText: "SR-CYRL", requiresExplicitScript: false },
  { tag: "sr-Latn", baseLanguage: "sr", nameKey: "sr_latn", fallbackText: "SR-LATN", requiresExplicitScript: false },
];

export const CATALOGUE_OPTION_IDS: readonly string[] = CATALOGUE_OPTION_SEEDS.map(
  (seed) => seed.tag,
);

function catalogueLanguages(): Record<string, unknown>[] {
  return CATALOGUE_OPTION_SEEDS.map((seed) => ({
    optionId: seed.tag,
    tag: seed.tag,
    baseLanguage: seed.baseLanguage,
    direction: "ltr",
    supportedRoles: ["native", "learning", "target"],
    supportStatus: "supported",
    requiresExplicitScript: seed.requiresExplicitScript,
    displayName: {
      messageId: `language.${seed.nameKey}.name`,
      fallbackText: seed.fallbackText,
    },
  }));
}

/** Copy of a fixture catalog whose languages are the five catalogue options. */
export function withCatalogueLanguages(catalog: unknown): Record<string, unknown> {
  return {
    ...(catalog as Record<string, unknown>),
    languages: catalogueLanguages(),
  };
}

/** Copy of a parsed ScreenDocument whose catalog holds the catalogue options. */
export function withCatalogueDocument(
  document: Record<string, unknown>,
): Record<string, unknown> {
  return { ...document, catalog: withCatalogueLanguages(document.catalog) };
}

/** Profile languages of component tests: native en, learning ru, target sr-Latn. */
export const CATALOGUE_PROFILE_REQUEST = {
  nativeLanguageOptionId: "en",
  learningLanguageOptionId: "ru",
  targetLanguageOptionIds: ["sr-Latn"],
} as const;

function profileLanguageView(tag: string): Record<string, unknown> {
  const seed = CATALOGUE_OPTION_SEEDS.find((candidate) => candidate.tag === tag);
  if (seed === undefined) {
    throw new Error(`not a catalogue option: ${tag}`);
  }
  return {
    optionId: seed.tag,
    tag: seed.tag,
    direction: "ltr",
    supportStatus: "supported",
    displayName: {
      messageId: `language.${seed.nameKey}.name`,
      fallbackText: seed.fallbackText,
    },
  };
}

/** Copy of a fixture LanguageProfileView with the catalogue profile languages. */
export function withCatalogueProfile(profile: unknown): Record<string, unknown> {
  return {
    ...(profile as Record<string, unknown>),
    nativeLanguage: profileLanguageView(CATALOGUE_PROFILE_REQUEST.nativeLanguageOptionId),
    learningLanguage: profileLanguageView(CATALOGUE_PROFILE_REQUEST.learningLanguageOptionId),
    targetLanguages: CATALOGUE_PROFILE_REQUEST.targetLanguageOptionIds.map(profileLanguageView),
  };
}

/**
 * Copy of a fixture ScreenDocument with the catalogue options and, when the
 * document has a current profile, the catalogue profile languages.
 */
export function withCatalogueScreen(document: unknown): Record<string, unknown> {
  const withOptions = withCatalogueDocument(document as Record<string, unknown>);
  if (withOptions.currentProfile === undefined) {
    return withOptions;
  }
  return { ...withOptions, currentProfile: withCatalogueProfile(withOptions.currentProfile) };
}

/**
 * Copy of a 018 vocabulary entry fixture typed in Hebrew, typed in sr-Latn
 * instead: the Hebrew selection becomes an sr-Latn sense with the same id and
 * the given form. The other selections are already catalogue languages.
 */
export function withSerbianTypedEntry(
  entry: VocabularyEntry,
  displayForm: string,
): VocabularyEntry {
  const { he: typed, ...translations } = entry.selections;
  if (typed === undefined || entry.typedLanguage !== "he") {
    throw new Error("the fixture entry must be typed in Hebrew");
  }
  return {
    ...entry,
    typedLanguage: "sr-Latn",
    selections: { "sr-Latn": { ...typed, language: "sr-Latn", displayForm }, ...translations },
  };
}

/** Copy of a fixture accepted ProfileMutationResult with the catalogue profile. */
export function withCatalogueAccepted(result: unknown): Record<string, unknown> {
  const record = result as Record<string, unknown>;
  return { ...record, profile: withCatalogueProfile(record.profile) };
}
