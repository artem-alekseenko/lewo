import { describe, expect, it } from "vitest";
import {
  catalogHasMessage,
  catalogs,
  formatMessage,
  PRESENTATION_LOCALES,
} from "@/shared/i18n";
import type { VocabularyErrorCode } from "@/features/vocabulary/domain/vocabulary_contract";

type CatalogNode = string | { readonly [key: string]: CatalogNode };

function leaves(node: CatalogNode, prefix = ""): Map<string, string> {
  const out = new Map<string, string>();
  if (typeof node === "string") {
    out.set(prefix, node);
    return out;
  }
  for (const [key, child] of Object.entries(node)) {
    for (const [path, value] of leaves(child, prefix ? `${prefix}.${key}` : key)) {
      out.set(path, value);
    }
  }
  return out;
}

function placeholders(message: string): string[] {
  return [...new Set([...message.matchAll(/\{([A-Za-z][A-Za-z0-9_]*)\}/g)].map((m) => m[1]))].sort();
}

const VOCABULARY_ERROR_CODES: readonly VocabularyErrorCode[] = [
  "invalid_input",
  "invalid_cursor",
  "not_found",
  "language_not_in_set",
  "onboarding_incomplete",
  "operation_conflict",
  "language_set_changed",
  "knowledge_changed",
  "no_translations",
  "vocabulary_limit_reached",
  "language_not_missing",
  "rate_limited",
  "temporarily_unavailable",
];

const VOCABULARY_SECTIONS = [
  "vocabulary.lookup",
  "vocabulary.meanings",
  "vocabulary.detail",
  "vocabulary.list",
  "vocabulary.missing",
  "vocabulary.attribution",
  "vocabulary.about",
] as const;

describe("i18n locale completeness", () => {
  const reference = leaves(catalogs.en as CatalogNode);

  it.each(PRESENTATION_LOCALES)(
    "%s has every message of the default locale with the same placeholders",
    (locale) => {
      const messages = leaves(catalogs[locale] as CatalogNode);
      expect([...messages.keys()].sort()).toEqual([...reference.keys()].sort());
      for (const [path, value] of messages) {
        expect(value.trim(), `${locale}:${path}`).not.toBe("");
        expect(placeholders(value), `${locale}:${path}`).toEqual(
          placeholders(reference.get(path) ?? ""),
        );
      }
    },
  );

  it.each(PRESENTATION_LOCALES)(
    "%s covers vocabulary sections and every vocabulary error messageId",
    (locale) => {
      const paths = [...leaves(catalogs[locale] as CatalogNode).keys()];
      for (const section of VOCABULARY_SECTIONS) {
        expect(paths.some((path) => path.startsWith(`${section}.`)), section).toBe(true);
      }
      for (const code of VOCABULARY_ERROR_CODES) {
        expect(catalogHasMessage(`error.${code}`, locale), code).toBe(true);
      }
    },
  );

  it.each(["ar", "he"])("requested %s resolves every message from en", (locale) => {
    for (const [path, value] of reference) {
      expect(catalogHasMessage(path, locale), path).toBe(true);
      if (placeholders(value).length === 0) {
        expect(formatMessage(path, { locale }), path).toBe(formatMessage(path, { locale: "en" }));
      }
    }
  });

  it("interpolates vocabulary attribution text arguments", () => {
    expect(
      formatMessage("vocabulary.attribution.entry_link", {
        locale: "en",
        arguments: [
          { kind: "text", name: "source", value: "Wiktionary" },
          { kind: "text", name: "form", value: "dog" },
        ],
      }),
    ).toBe("Wiktionary entry for dog");
  });
});
