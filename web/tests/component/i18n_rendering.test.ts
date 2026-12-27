import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import LanguageRoleSelector from "@/features/onboarding/interface/components/language_role_selector.vue";
import LanguageProfileConfirmation from "@/features/onboarding/interface/components/language_profile_confirmation.vue";
import ProgressIndicator from "@/features/onboarding/interface/components/progress_indicator.vue";
import RoleExplanation from "@/features/onboarding/interface/components/role_explanation.vue";
import ValidationSummary from "@/features/onboarding/interface/components/validation_summary.vue";
import CompactLanguageProfileSelector from "@/features/onboarding/interface/components/compact_language_profile_selector.vue";
import { parseScreenDocument } from "@/shared/contracts/validate";
import { formatNumber, formatTargetCount } from "@/shared/i18n";
import { withCatalogueLanguages } from "./catalogue_options";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../contracts/onboarding/fixtures/v1",
);

function loadDocument(relativePath: string): Record<string, unknown> {
  const parsed = parseScreenDocument(
    JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8")),
  );
  expect(parsed.ok).toBe(true);
  if (!parsed.ok) {
    throw new Error(`expected ${relativePath} to parse`);
  }
  return parsed.value as Record<string, unknown>;
}

function requiredSection(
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

/** The fixture catalog with the catalogue options and the autonyms of en and ru. */
function catalogWithAutonyms(catalog: unknown): Record<string, unknown> {
  expect(typeof catalog).toBe("object");
  expect(catalog).not.toBeNull();
  const record = withCatalogueLanguages(catalog);
  const languages = record.languages;
  expect(Array.isArray(languages)).toBe(true);
  return {
    ...record,
    languages: (languages as Record<string, unknown>[]).map((option) =>
      option.optionId === "ru"
        ? { ...option, nativeName: "Русский" }
        : option.optionId === "en"
          ? { ...option, nativeName: "English" }
          : option,
    ),
  };
}

describe("i18n rendering paths", () => {
  it("renders English catalog copy when ar or he is requested", () => {
    const document = loadDocument(
      "screen-document/guided-without-assignment-no-timing-anchor.json",
    );
    const roles = requiredSection(document, "role_explanation");
    for (const locale of ["ar", "he"]) {
      const wrapper = mount(RoleExplanation, {
        props: { component: roles.primary, locale },
      });
      expect(wrapper.get(".role-explanation__heading").text()).toBe("Language roles");
      expect(wrapper.get(".role-explanation__body").text()).toBe(
        "Each language has a role.",
      );
      expect(wrapper.get("button").text()).toBe("Continue");
    }
  });

  it("renders localized language names and autonyms from catalogs", () => {
    const document = loadDocument(
      "screen-document/guided-without-assignment-no-timing-anchor.json",
    );
    const native = requiredSection(document, "native_language_selection");
    const catalog = catalogWithAutonyms(document.catalog);

    const english = mount(LanguageRoleSelector, {
      props: {
        component: native.primary,
        catalog,
        locale: "en",
      },
    });
    const russianOptionEn = english.get('[data-option-id="ru"]');
    expect(russianOptionEn.get(".language-role-selector__option-name").text()).toBe(
      "Russian",
    );
    expect(
      russianOptionEn.get(".language-role-selector__option-autonym").text(),
    ).toBe("Русский");
    expect(russianOptionEn.get(".language-role-selector__option-name").text()).not.toBe(
      "RU",
    );
    const englishOptionEn = english.get('[data-option-id="en"]');
    expect(englishOptionEn.get(".language-role-selector__option-name").text()).toBe(
      "English",
    );
    expect(englishOptionEn.find(".language-role-selector__option-autonym").exists()).toBe(
      false,
    );

    const arabic = mount(LanguageRoleSelector, {
      props: {
        component: native.primary,
        catalog,
        locale: "ar",
      },
    });
    const russianOptionAr = arabic.get('[data-option-id="ru"]');
    expect(russianOptionAr.get(".language-role-selector__option-name").text()).toBe(
      "Russian",
    );
    expect(
      russianOptionAr.get(".language-role-selector__option-autonym").text(),
    ).toBe("Русский");
    expect(
      arabic
        .get('[data-option-id="sr-Latn"]')
        .get(".language-role-selector__option-name")
        .text(),
    ).toBe("Serbian (Latin)");
    expect(arabic.get(".language-role-selector__prompt").text()).toBe(
      "Choose native language.",
    );
  });

  it("formats guided-step counts with presentation-locale number formatting", () => {
    const component = {
      componentType: "progress_indicator",
      variant: "default",
      componentId: "progress",
      currentStep: 2,
      totalSteps: 6,
      accessibleLabel: {
        messageId: "progress.label",
        fallbackText: "Step 2 of 6",
      },
    };

    const english = mount(ProgressIndicator, {
      props: { component, locale: "en" },
    });
    expect(english.get(".progress-indicator__label").text()).toBe(
      `Step ${formatNumber(2, "en")} of ${formatNumber(6, "en")}`,
    );

    expect(english.get('[role="progressbar"]').attributes("aria-valuetext")).toBe(
      `Step ${formatNumber(2, "en")} of ${formatNumber(6, "en")}`,
    );

    for (const locale of ["ar", "he"]) {
      const wrapper = mount(ProgressIndicator, {
        props: { component, locale },
      });
      expect(wrapper.get(".progress-indicator__label").text()).toBe(
        `Step ${formatNumber(2, "en")} of ${formatNumber(6, "en")}`,
      );
    }
  });

  it("formats validation copy and interpolated arguments from catalogs", () => {
    const component = {
      componentType: "validation_summary",
      variant: "default",
      componentId: "validation",
      heading: {
        messageId: "onboarding.validation.heading",
        fallbackText: "Fix these language choices",
      },
      issues: [
        {
          code: "native_language_required",
          field: "nativeLanguage",
          messageId: "validation.native_language_required",
        },
        {
          code: "writing_system_required",
          field: "learningLanguage",
          messageId: "validation.writing_system_required",
          arguments: [{ kind: "text", name: "role", value: "learning" }],
        },
        {
          code: "target_language_limit_exceeded",
          field: "targetLanguages",
          messageId: "validation.target_language_limit_exceeded",
          arguments: [{ kind: "integer", name: "n", value: 5 }],
        },
      ],
    };

    const english = mount(ValidationSummary, {
      props: { component, locale: "en" },
    });
    expect(english.get(".validation-summary__heading").text()).toBe(
      "Fix these language choices",
    );
    const englishIssues = english.findAll(".validation-summary__issue");
    expect(englishIssues[0]?.text()).toBe("Choose a native language.");
    expect(englishIssues[1]?.text()).toBe("Choose a writing system for learning.");
    expect(englishIssues[2]?.text()).toBe(
      `Choose at most ${formatNumber(5, "en")} target languages.`,
    );

    const hebrew = mount(ValidationSummary, {
      props: { component, locale: "he" },
    });
    expect(hebrew.get(".validation-summary__heading").text()).toBe(
      "Fix these language choices",
    );
    expect(hebrew.findAll(".validation-summary__issue")[0]?.text()).toBe(
      "Choose a native language.",
    );
  });

  it("formats target counts on confirmation and compact selectors", () => {
    const document = loadDocument(
      "screen-document/guided-without-assignment-no-timing-anchor.json",
    );
    const confirmation = requiredSection(document, "language_profile_confirmation");
    const arabicConfirm = mount(LanguageProfileConfirmation, {
      props: {
        component: confirmation.primary,
        targetLanguagesDisplay: ["Serbian (Cyrillic)", "Serbian (Latin)"],
        locale: "ar",
      },
    });
    expect(arabicConfirm.get(".language-profile-confirmation__heading").text()).toBe(
      "Confirm profile",
    );
    expect(
      arabicConfirm.get(".language-profile-confirmation__target-count").text(),
    ).toBe(`${formatNumber(2, "en")} target languages`);

    const hebrewConfirm = mount(LanguageProfileConfirmation, {
      props: {
        component: confirmation.primary,
        targetLanguagesDisplay: ["Serbian (Cyrillic)", "Serbian (Latin)"],
        locale: "he",
      },
    });
    expect(
      hebrewConfirm.get(".language-profile-confirmation__target-count").text(),
    ).toBe(formatTargetCount(2, "en"));

    const compactDocument = loadDocument(
      "screen-document/compact-with-guided-fallback.json",
    );
    const compact = requiredSection(
      compactDocument,
      "compact_language_profile_selection",
    );
    const compactWrapper = mount(CompactLanguageProfileSelector, {
      props: {
        component: compact.primary,
        catalog: compactDocument.catalog,
        locale: "ar",
      },
    });
    expect(compactWrapper.get(".compact-language-profile-selector__heading").text()).toBe(
      "Language profile",
    );
    expect(
      compactWrapper.get(".compact-language-profile-selector__target-count").text(),
    ).toBe(formatTargetCount(0, "en"));
  });
});
