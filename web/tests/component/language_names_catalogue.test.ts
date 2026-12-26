/**
 * The language names of the web catalogs agree with the embedded catalogue
 * (030 FR-008, FR-009, AC-US3-002, data-model.md Web language names): each
 * interface locale names every option of catalogue.json and nothing else.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { PRESENTATION_LOCALES, catalogs } from "@/shared/i18n/catalogs";

const CATALOGUE_PATH = join(
  import.meta.dirname,
  "../../../backend/bootstrap/language-catalogue/catalogue.json",
);

const NAME_KEY_PREFIX = "language.";

/** The key of each option: the part of its `localizedNameKey` after `language.`. */
function catalogueNameKeys(catalogue: unknown): string[] {
  const options = (catalogue as { options?: unknown }).options;
  if (!Array.isArray(options)) {
    throw new Error("catalogue.json holds no options array");
  }
  return options.map((option) => {
    const key = (option as { localizedNameKey?: unknown }).localizedNameKey;
    if (typeof key !== "string" || !key.startsWith(NAME_KEY_PREFIX)) {
      throw new Error(`option without a language.* name key: ${JSON.stringify(option)}`);
    }
    return key.slice(NAME_KEY_PREFIX.length);
  });
}

/**
 * Differences between the option keys and the language names of each locale,
 * one message per locale and key; empty when they agree.
 */
function languageNameMismatches(
  nameKeys: readonly string[],
  localeCatalogs: Readonly<Record<string, { readonly language: object }>>,
): string[] {
  const mismatches: string[] = [];
  for (const [locale, catalog] of Object.entries(localeCatalogs)) {
    const names = Object.keys(catalog.language);
    for (const key of nameKeys) {
      if (!names.includes(key)) {
        mismatches.push(`${locale}: no name for option language.${key}`);
      }
    }
    for (const key of names) {
      if (!nameKeys.includes(key)) {
        mismatches.push(`${locale}: name language.${key} belongs to no option`);
      }
    }
  }
  return mismatches;
}

function embeddedNameKeys(): string[] {
  return catalogueNameKeys(JSON.parse(readFileSync(CATALOGUE_PATH, "utf8")));
}

describe("language names and the embedded catalogue", () => {
  it("names exactly the catalogue options in every interface locale", () => {
    const nameKeys = embeddedNameKeys();
    expect(nameKeys).toEqual(["en", "ru", "sr", "sr_cyrl", "sr_latn"]);
    expect(Object.keys(catalogs)).toEqual([...PRESENTATION_LOCALES]);
    expect(languageNameMismatches(nameKeys, catalogs)).toEqual([]);
  });

  it("names the key when a locale lacks the name of an option", () => {
    const nameKeys = [...embeddedNameKeys(), "de"];
    expect(languageNameMismatches(nameKeys, catalogs)).toEqual([
      "en: no name for option language.de",
      "ar: no name for option language.de",
      "he: no name for option language.de",
    ]);
  });

  it("names the key when a locale holds a name of no option", () => {
    const withExtraName = {
      ...catalogs,
      he: { language: { ...catalogs.he.language, de: { name: "גרמנית" } } },
    };
    expect(languageNameMismatches(embeddedNameKeys(), withExtraName)).toEqual([
      "he: name language.de belongs to no option",
    ]);
  });
});
