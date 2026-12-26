import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import LanguageRoleSelector from "@/features/onboarding/interface/components/language_role_selector.vue";
import NativeLanguageSelectorFallback from "@/features/onboarding/interface/components/native_language_selector_fallback.vue";
import LearningLanguageSelectorFallback from "@/features/onboarding/interface/components/learning_language_selector_fallback.vue";
import TargetLanguageSelectorFallback from "@/features/onboarding/interface/components/target_language_selector_fallback.vue";
import { parseScreenDocument } from "@/shared/contracts/validate";
import { withCatalogueDocument } from "./catalogue_options";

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
  return withCatalogueDocument(parsed.value as Record<string, unknown>);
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

describe("language_role_selector component", () => {
  it("renders guided native options from the catalogue and emits confirm_role", async () => {
    const document = guidedDocument();
    const native = section(document, "native_language_selection");
    const wrapper = mount(LanguageRoleSelector, {
      props: { component: native.primary, catalog: document.catalog },
    });

    expect(wrapper.get("section").attributes("data-component-type")).toBe(
      "language_role_selector",
    );
    expect(wrapper.get("section").attributes("data-variant")).toBe("guided");
    expect(wrapper.get("section").attributes("data-role")).toBe("native");
    expect(wrapper.get(".language-role-selector__prompt").text()).toBe(
      "Choose native language.",
    );
    expect(wrapper.get(".language-role-selector__options").attributes("role")).toBe(
      "radiogroup",
    );
    expect(
      wrapper.get(".language-role-selector__options").attributes("id"),
    ).toBe("onboarding-control-nativeLanguage");
    expect(
      wrapper.get(".language-role-selector__options").attributes("data-focus-field"),
    ).toBe("nativeLanguage");
    // No catalogue language is right-to-left; each option keeps its own `dir`.
    expect(wrapper.get('[data-option-id="sr-Cyrl"]').attributes("dir")).toBe("ltr");
    expect(wrapper.get("button").attributes("data-action-type")).toBe(
      "confirm_role",
    );
    expect(wrapper.get("button").attributes("disabled")).toBeDefined();

    await wrapper.get('[data-option-id="en"] input').setValue(true);
    expect(wrapper.get("button").attributes("disabled")).toBeUndefined();
    await wrapper.get("button").trigger("click");
    expect(wrapper.emitted("confirmRole")).toEqual([
      [
        {
          action: (native.primary as Record<string, unknown>).confirmAction,
          role: "native",
          selectedOptionIds: ["en"],
        },
      ],
    ]);
  });

  it("uses checkboxes for target multiple_up_to_five and does not interpret markup", async () => {
    const document = guidedDocument();
    const target = section(document, "target_languages_selection");
    const component = {
      ...(target.primary as Record<string, unknown>),
        prompt: {
          messageId: "copy.untranslated.markup",
          fallbackText: "<img src=x onerror=alert(1)>",
        },
    };
    const wrapper = mount(LanguageRoleSelector, {
      props: { component, catalog: document.catalog },
    });

    expect(wrapper.find("img").exists()).toBe(false);
    expect(wrapper.get(".language-role-selector__prompt").text()).toBe(
      "<img src=x onerror=alert(1)>",
    );
    expect(wrapper.get(".language-role-selector__options").attributes("role")).toBe(
      "group",
    );
    expect(wrapper.get('[data-option-id="en"] input').attributes("type")).toBe(
      "checkbox",
    );

    await wrapper.get('[data-option-id="en"] input').setValue(true);
    await wrapper.get('[data-option-id="ru"] input').setValue(true);
    await wrapper.get("button").trigger("click");
    expect(wrapper.emitted("confirmRole")?.[0]?.[0]).toMatchObject({
      role: "target",
      selectedOptionIds: ["en", "ru"],
    });
  });

  it("renders nothing for a mismatched type or non-confirm_role action", () => {
    const document = guidedDocument();
    const native = section(document, "native_language_selection");
    const mismatched = mount(LanguageRoleSelector, {
      props: {
        component: {
          ...(native.primary as Record<string, unknown>),
          componentType: "learning_language_selector_fallback",
        },
        catalog: document.catalog,
      },
    });
    expect(mismatched.find(".language-role-selector").exists()).toBe(false);

    const forbiddenAction = mount(LanguageRoleSelector, {
      props: {
        component: {
          ...(native.primary as Record<string, unknown>),
          confirmAction: {
            ...((native.primary as Record<string, unknown>)
              .confirmAction as Record<string, unknown>),
            actionType: "advance",
          },
        },
        catalog: document.catalog,
      },
    });
    expect(forbiddenAction.find("button").exists()).toBe(false);
    expect(forbiddenAction.emitted("confirmRole")).toBeUndefined();
  });
});

describe("native_language_selector_fallback component", () => {
  it("renders the default native fallback independently of guided variant", async () => {
    const document = guidedDocument();
    const native = section(document, "native_language_selection");
    const wrapper = mount(NativeLanguageSelectorFallback, {
      props: { component: native.fallback, catalog: document.catalog },
    });

    expect(wrapper.get("section").attributes("data-component-type")).toBe(
      "native_language_selector_fallback",
    );
    expect(wrapper.get("section").attributes("data-variant")).toBe("default");
    expect(wrapper.get("section").attributes("data-role")).toBe("native");
    expect(wrapper.get(".native-language-selector-fallback__prompt").text()).toBe(
      "Choose native language.",
    );

    await wrapper.get('[data-option-id="ru"] input').setValue(true);
    await wrapper.get("button").trigger("click");
    expect(wrapper.emitted("confirmRole")?.[0]?.[0]).toMatchObject({
      role: "native",
      selectedOptionIds: ["ru"],
    });
  });
});

describe("learning_language_selector_fallback component", () => {
  it("renders the independently supportable learning fallback without language_role_selector", async () => {
    const document = guidedDocument();
    const learning = section(document, "learning_language_selection");
    const wrapper = mount(LearningLanguageSelectorFallback, {
      props: { component: learning.fallback, catalog: document.catalog },
    });

    expect(wrapper.get("section").attributes("data-component-type")).toBe(
      "learning_language_selector_fallback",
    );
    expect(wrapper.get("section").attributes("data-variant")).toBe("default");
    expect(wrapper.get("section").attributes("data-role")).toBe("learning");
    expect(
      wrapper.get(".learning-language-selector-fallback__prompt").text(),
    ).toBe("Choose learning language.");
    expect(wrapper.find(".language-role-selector").exists()).toBe(false);

    await wrapper.get('[data-option-id="sr-Latn"] input').setValue(true);
    await wrapper.get("button").trigger("click");
    expect(wrapper.emitted("confirmRole")).toEqual([
      [
        {
          action: (learning.fallback as Record<string, unknown>).confirmAction,
          role: "learning",
          selectedOptionIds: ["sr-Latn"],
        },
      ],
    ]);
  });

  it("does not render when given the guided primary selector payload", () => {
    const document = guidedDocument();
    const learning = section(document, "learning_language_selection");
    const wrapper = mount(LearningLanguageSelectorFallback, {
      props: { component: learning.primary, catalog: document.catalog },
    });
    expect(
      wrapper.find(".learning-language-selector-fallback").exists(),
    ).toBe(false);
  });
});

describe("target_language_selector_fallback component", () => {
  it("renders default multi-select fallback with max five and allowlisted confirm_role", async () => {
    const document = guidedDocument();
    const target = section(document, "target_languages_selection");
    const wrapper = mount(TargetLanguageSelectorFallback, {
      props: { component: target.fallback, catalog: document.catalog },
    });

    expect(wrapper.get("section").attributes("data-component-type")).toBe(
      "target_language_selector_fallback",
    );
    expect(wrapper.get("section").attributes("data-variant")).toBe("default");
    expect(wrapper.get("section").attributes("data-selection-mode")).toBe(
      "multiple_up_to_five",
    );
    expect(
      wrapper.get('[data-option-id="en"] input').attributes("type"),
    ).toBe("checkbox");
    expect(wrapper.get("button").attributes("href")).toBeUndefined();

    await wrapper.get('[data-option-id="en"] input').setValue(true);
    await wrapper.get('[data-option-id="sr-Cyrl"] input').setValue(true);
    await wrapper.get("button").trigger("click");
    expect(wrapper.emitted("confirmRole")?.[0]?.[0]).toMatchObject({
      role: "target",
      selectedOptionIds: ["en", "sr-Cyrl"],
    });
  });
});
