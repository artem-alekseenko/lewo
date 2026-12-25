/**
 * The five catalogue options of feature 030 as ScreenDocument catalog
 * languages: en, ru, sr, sr-Cyrl and sr-Latn. The contract fixtures under
 * specs/ keep their own languages; component tests put these options in place
 * of the fixture languages and keep the fixture snapshot id.
 *
 * No catalogue language is right-to-left. Plain `sr` requires a script.
 */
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
