import { describe, expect, it } from "vitest";
import {
  compactProfileValidationIssues,
  MAX_TARGET_LANGUAGES,
  optionLabel,
  optionsForNewSelection,
  readCompactLanguageProfileSelector,
  readLanguageCatalog,
  readLanguageRoleSelector,
  readLearningLanguageSelectorFallback,
  readNativeLanguageSelectorFallback,
  readTargetLanguageSelectorFallback,
  selectedIdsInCatalogOrder,
  selectionIsConfirmable,
  toggleSelectedOption,
} from "@/features/onboarding/interface/components/language_selector_model";
import { visibleCopyText } from "@/features/onboarding/interface/components/semantic_copy";
import { parseScreenDocument } from "@/shared/contracts/validate";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function guidedDocument(): Record<string, unknown> {
  const parsed = parseScreenDocument(
    JSON.parse(
      readFileSync(
        join(
          FIXTURES_ROOT,
          "screen-document/guided-without-assignment-no-timing-anchor.json",
        ),
        "utf8",
      ),
    ),
  );
  expect(parsed.ok).toBe(true);
  if (!parsed.ok) {
    throw new Error("expected guided fixture to parse");
  }
  return parsed.value as Record<string, unknown>;
}

function section(
  document: Record<string, unknown>,
  sectionType: string,
): Record<string, unknown> {
  const sections = document.requiredSections;
  expect(Array.isArray(sections)).toBe(true);
  const found = (sections as Record<string, unknown>[]).find(
    (item) => item.sectionType === sectionType,
  );
  expect(found).toBeDefined();
  return found as Record<string, unknown>;
}

describe("language selector model", () => {
  it("reads the embedded catalogue snapshot and hides unsupported-for-new-selection options", () => {
    const document = guidedDocument();
    const catalog = readLanguageCatalog(document.catalog);
    expect(catalog?.snapshotId).toBe("00000000-0000-4000-8000-000000000010");
    expect(catalog?.languages.map((item) => item.optionId)).toEqual([
      "en",
      "es",
      "ar",
      "de",
    ]);

    const withUnsupported = {
      ...(document.catalog as Record<string, unknown>),
      languages: [
        ...((document.catalog as Record<string, unknown>)
          .languages as unknown[]),
        {
          optionId: "retired",
          tag: "xx",
          baseLanguage: "xx",
          direction: "ltr",
          supportedRoles: ["learning"],
          supportStatus: "unsupported_for_new_selection",
          requiresExplicitScript: false,
          displayName: {
            messageId: "language.xx.name",
            fallbackText: "Retired",
          },
        },
        {
          optionId: "native-only",
          tag: "ja",
          baseLanguage: "ja",
          direction: "ltr",
          supportedRoles: ["native"],
          supportStatus: "supported",
          requiresExplicitScript: false,
          displayName: {
            messageId: "language.ja.name",
            fallbackText: "Japanese",
          },
        },
      ],
    };
    const parsed = readLanguageCatalog(withUnsupported);
    expect(parsed).toBeDefined();
    if (parsed === undefined) {
      return;
    }
    expect(
      optionsForNewSelection(parsed, "learning").map((item) => item.optionId),
    ).toEqual(["en", "es", "ar", "de"]);
    expect(
      optionsForNewSelection(parsed, "native").map((item) => item.optionId),
    ).toContain("native-only");
    expect(
      optionsForNewSelection(parsed, "learning").map((item) => item.optionId),
    ).not.toContain("retired");
  });

  it("fails closed when the catalogue snapshot id does not match the selector", () => {
    const document = guidedDocument();
    const learning = section(document, "learning_language_selection");
    expect(
      readLearningLanguageSelectorFallback(learning.fallback, {
        ...(document.catalog as Record<string, unknown>),
        snapshotId: "00000000-0000-4000-8000-000000000099",
      }),
    ).toBeUndefined();
    expect(
      readLanguageRoleSelector(learning.primary, undefined),
    ).toBeUndefined();
  });

  it("parses independently supportable learning fallback without language_role_selector", () => {
    const document = guidedDocument();
    const learning = section(document, "learning_language_selection");
    const view = readLearningLanguageSelectorFallback(
      learning.fallback,
      document.catalog,
    );
    expect(view).toMatchObject({
      componentType: "learning_language_selector_fallback",
      variant: "default",
      role: "learning",
      selectionMode: "single",
      maxSelections: 1,
    });
    expect(view?.options.length).toBeGreaterThan(0);
    expect(
      readLearningLanguageSelectorFallback(
        { ...(learning.fallback as object), role: "native" },
        document.catalog,
      ),
    ).toBeUndefined();
    expect(
      readLearningLanguageSelectorFallback(learning.primary, document.catalog),
    ).toBeUndefined();
  });

  it("parses native and target default fallbacks and guided role selectors", () => {
    const document = guidedDocument();
    const native = section(document, "native_language_selection");
    const target = section(document, "target_languages_selection");
    const learning = section(document, "learning_language_selection");

    expect(
      readNativeLanguageSelectorFallback(native.fallback, document.catalog),
    ).toMatchObject({
      componentType: "native_language_selector_fallback",
      variant: "default",
      role: "native",
      selectionMode: "single",
    });
    expect(
      readTargetLanguageSelectorFallback(target.fallback, document.catalog),
    ).toMatchObject({
      componentType: "target_language_selector_fallback",
      variant: "default",
      role: "target",
      selectionMode: "multiple_up_to_five",
      maxSelections: MAX_TARGET_LANGUAGES,
    });
    expect(
      readLanguageRoleSelector(learning.primary, document.catalog),
    ).toMatchObject({
      componentType: "language_role_selector",
      variant: "guided",
      role: "learning",
      selectionMode: "single",
    });
    expect(
      readLanguageRoleSelector(target.primary, document.catalog),
    ).toMatchObject({
      role: "target",
      selectionMode: "multiple_up_to_five",
    });
    expect(
      readTargetLanguageSelectorFallback(
        { ...(target.fallback as object), maxTargetLanguages: 6 },
        document.catalog,
      ),
    ).toBeUndefined();
  });

  it("keeps option ids opaque and NFC-normalizes visible names and autonyms", () => {
    const option = {
      optionId: "e\u0301",
      tag: "xx",
      baseLanguage: "xx",
      direction: "ltr" as const,
      supportedRoles: ["learning" as const],
      supportStatus: "supported" as const,
      requiresExplicitScript: false,
      displayName: {
        messageId: "language.xx.name",
        fallbackText: "Name e\u0301",
      },
      nativeName: "Autonym e\u0301",
    };
    const catalog = readLanguageCatalog({
      snapshotId: "snap",
      version: 1,
      generatedAt: "2026-07-20T12:00:00Z",
      languages: [option],
    });
    expect(catalog?.languages[0]?.optionId).toBe("e\u0301");
    const label = optionLabel(catalog!.languages[0]!);
    expect(label.name).toBe(visibleCopyText(option.displayName));
    expect(label.autonym).toBe("Autonym \u00e9");
  });

  it("caps multiple selection at five and confirms only non-empty unique sets", () => {
    const allowed = new Set(["a", "b", "c", "d", "e", "f"]);
    let selected: string[] = [];
    for (const id of ["a", "b", "c", "d", "e", "f"]) {
      selected = toggleSelectedOption(
        "multiple_up_to_five",
        selected,
        id,
        allowed,
        MAX_TARGET_LANGUAGES,
      );
    }
    expect(selected).toEqual(["a", "b", "c", "d", "e"]);
    expect(
      selectionIsConfirmable("multiple_up_to_five", selected, MAX_TARGET_LANGUAGES),
    ).toBe(true);
    expect(selectionIsConfirmable("multiple_up_to_five", [], MAX_TARGET_LANGUAGES)).toBe(
      false,
    );
    expect(selectionIsConfirmable("single", ["a"], 1)).toBe(true);
    expect(selectionIsConfirmable("single", [], 1)).toBe(false);
    const catalog = readLanguageCatalog({
      snapshotId: "snap-order",
      version: 1,
      generatedAt: "2026-07-20T12:00:00Z",
      languages: [
        {
          optionId: "b",
          tag: "bb",
          baseLanguage: "bb",
          direction: "ltr",
          supportedRoles: ["target"],
          supportStatus: "supported",
          requiresExplicitScript: false,
          displayName: { messageId: "b", fallbackText: "B" },
        },
        {
          optionId: "a",
          tag: "aa",
          baseLanguage: "aa",
          direction: "ltr",
          supportedRoles: ["target"],
          supportStatus: "supported",
          requiresExplicitScript: false,
          displayName: { messageId: "a", fallbackText: "A" },
        },
      ],
    });
    expect(
      selectedIdsInCatalogOrder(catalog!.languages, ["a", "b"]),
    ).toEqual(["b", "a"]);
  });
});

function compactDocument(): Record<string, unknown> {
  const parsed = parseScreenDocument(
    JSON.parse(
      readFileSync(
        join(
          FIXTURES_ROOT,
          "screen-document/compact-with-guided-fallback.json",
        ),
        "utf8",
      ),
    ),
  );
  expect(parsed.ok).toBe(true);
  if (!parsed.ok) {
    throw new Error("expected compact-with-guided-fallback fixture to parse");
  }
  return parsed.value as Record<string, unknown>;
}

describe("compact language profile selector model", () => {
  it("parses the compact primary and rejects mismatched type, variant, or snapshot", () => {
    const document = compactDocument();
    const compact = section(document, "compact_language_profile_selection");
    const view = readCompactLanguageProfileSelector(
      compact.primary,
      document.catalog,
    );
    expect(view).toMatchObject({
      componentType: "compact_language_profile_selector",
      variant: "compact",
      componentId: "compact_profile_primary",
      maxTargetLanguages: MAX_TARGET_LANGUAGES,
    });
    expect(view?.nativeOptions.map((item) => item.optionId)).toEqual([
      "en",
      "es",
      "ar",
      "de",
    ]);
    expect(view?.advanceAction.actionType).toBe("advance");

    expect(
      readCompactLanguageProfileSelector(compact.fallback, document.catalog),
    ).toBeUndefined();
    expect(
      readCompactLanguageProfileSelector(
        { ...(compact.primary as object), variant: "guided" },
        document.catalog,
      ),
    ).toBeUndefined();
    expect(
      readCompactLanguageProfileSelector(compact.primary, {
        ...(document.catalog as Record<string, unknown>),
        snapshotId: "00000000-0000-4000-8000-000000000099",
      }),
    ).toBeUndefined();
    expect(
      readCompactLanguageProfileSelector(
        { ...(compact.primary as object), maxTargetLanguages: 6 },
        document.catalog,
      ),
    ).toBeUndefined();
  });

  it("returns in-place validation codes for missing roles and native-as-target", () => {
    const allowed = new Set(["en", "es", "de"]);
    expect(
      compactProfileValidationIssues({
        nativeOptionId: undefined,
        learningOptionId: undefined,
        targetOptionIds: [],
        nativeOptionIds: allowed,
        learningOptionIds: allowed,
        targetOptionIdsAllowed: allowed,
        maxTargetLanguages: MAX_TARGET_LANGUAGES,
      }).map((issue) => issue.code),
    ).toEqual([
      "native_language_required",
      "learning_language_required",
      "target_language_required",
    ]);

    expect(
      compactProfileValidationIssues({
        nativeOptionId: "en",
        learningOptionId: "de",
        targetOptionIds: ["en", "es"],
        nativeOptionIds: allowed,
        learningOptionIds: allowed,
        targetOptionIdsAllowed: allowed,
        maxTargetLanguages: MAX_TARGET_LANGUAGES,
      }).map((issue) => issue.code),
    ).toEqual(["native_language_is_target"]);

    expect(
      compactProfileValidationIssues({
        nativeOptionId: "en",
        learningOptionId: "de",
        targetOptionIds: ["es", "de"],
        nativeOptionIds: allowed,
        learningOptionIds: allowed,
        targetOptionIdsAllowed: allowed,
        maxTargetLanguages: MAX_TARGET_LANGUAGES,
      }),
    ).toEqual([]);

    expect(
      compactProfileValidationIssues({
        nativeOptionId: "en",
        learningOptionId: "en",
        targetOptionIds: ["de"],
        nativeOptionIds: allowed,
        learningOptionIds: allowed,
        targetOptionIdsAllowed: allowed,
        maxTargetLanguages: MAX_TARGET_LANGUAGES,
      }),
    ).toEqual([]);

    expect(
      compactProfileValidationIssues({
        nativeOptionId: "en",
        learningOptionId: "en",
        targetOptionIds: ["de", "de"],
        nativeOptionIds: allowed,
        learningOptionIds: allowed,
        targetOptionIdsAllowed: allowed,
        maxTargetLanguages: MAX_TARGET_LANGUAGES,
      }).map((issue) => issue.code),
    ).toEqual(["duplicate_target_language"]);

    expect(
      compactProfileValidationIssues({
        nativeOptionId: "en",
        learningOptionId: "de",
        targetOptionIds: ["es", "ar", "de", "xx"],
        nativeOptionIds: allowed,
        learningOptionIds: allowed,
        targetOptionIdsAllowed: allowed,
        maxTargetLanguages: 3,
      }).map((issue) => issue.code),
    ).toEqual(["target_language_limit_exceeded", "unsupported_language"]);
  });
});
