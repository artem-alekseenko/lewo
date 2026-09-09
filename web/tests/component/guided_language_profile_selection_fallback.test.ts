import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import GuidedLanguageProfileSelectionFallback from "@/features/onboarding/interface/components/guided_language_profile_selection_fallback.vue";
import { readGuidedLanguageProfileSelectionFallback } from "@/features/onboarding/interface/components/language_selector_model";
import { parseScreenDocument } from "@/shared/contracts/validate";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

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

function compactGuidedFallback(): {
  readonly component: Record<string, unknown>;
  readonly catalog: unknown;
} {
  const document = compactDocument();
  const sections = document.requiredSections;
  expect(Array.isArray(sections)).toBe(true);
  const compact = (sections as Record<string, unknown>[]).find(
    (item) => item.sectionType === "compact_language_profile_selection",
  );
  expect(compact).toBeDefined();
  const fallback = compact?.fallback;
  expect(fallback).toEqual(
    expect.objectContaining({
      componentType: "guided_language_profile_selection_fallback",
      variant: "guided",
    }),
  );
  return {
    component: fallback as Record<string, unknown>,
    catalog: document.catalog,
  };
}

function schemaNegativeDefaultVariant(): Record<string, unknown> {
  return JSON.parse(
    readFileSync(
      join(
        FIXTURES_ROOT,
        "screen-document/schema-negative/guided-fallback-variant-default.json",
      ),
      "utf8",
    ),
  ) as Record<string, unknown>;
}

describe("readGuidedLanguageProfileSelectionFallback", () => {
  it("accepts the compact section declared fallback when nested selectors parse", () => {
    const { component, catalog } = compactGuidedFallback();
    const view = readGuidedLanguageProfileSelectionFallback(component, catalog);
    expect(view).toMatchObject({
      componentType: "guided_language_profile_selection_fallback",
      variant: "guided",
      componentId: "guided_profile_fallback",
    });
    expect(view?.nativeLanguageSelector).toBe(component.nativeLanguageSelector);
    expect(view?.learningLanguageSelector).toBe(
      component.learningLanguageSelector,
    );
    expect(view?.targetLanguagesSelector).toBe(
      component.targetLanguagesSelector,
    );
  });

  it("rejects variant default, missing nested selectors, and catalogue mismatch", () => {
    const { component, catalog } = compactGuidedFallback();
    expect(
      readGuidedLanguageProfileSelectionFallback(
        schemaNegativeDefaultVariant(),
        catalog,
      ),
    ).toBeUndefined();

    expect(
      readGuidedLanguageProfileSelectionFallback(
        { ...component, nativeLanguageSelector: undefined },
        catalog,
      ),
    ).toBeUndefined();

    expect(
      readGuidedLanguageProfileSelectionFallback(component, {
        ...(catalog as Record<string, unknown>),
        snapshotId: "00000000-0000-4000-8000-000000000099",
      }),
    ).toBeUndefined();
  });
});

describe("guided_language_profile_selection_fallback component", () => {
  it("composes independently supportable native/learning/target fallbacks (FR-SCR-009)", async () => {
    const { component, catalog } = compactGuidedFallback();
    const wrapper = mount(GuidedLanguageProfileSelectionFallback, {
      props: { component, catalog },
    });

    const root = wrapper.get(".guided-language-profile-selection-fallback");
    expect(root.attributes("data-component-type")).toBe(
      "guided_language_profile_selection_fallback",
    );
    expect(root.attributes("data-variant")).toBe("guided");
    expect(root.attributes("data-component-id")).toBe("guided_profile_fallback");
    expect(root.attributes("role")).toBe("group");

    expect(
      wrapper.get(".native-language-selector-fallback").attributes(
        "data-component-type",
      ),
    ).toBe("native_language_selector_fallback");
    expect(
      wrapper.get(".learning-language-selector-fallback").attributes(
        "data-component-type",
      ),
    ).toBe("learning_language_selector_fallback");
    expect(
      wrapper.get(".target-language-selector-fallback").attributes(
        "data-component-type",
      ),
    ).toBe("target_language_selector_fallback");

    expect(wrapper.find(".language-role-selector").exists()).toBe(false);
    expect(
      wrapper.find('[data-component-type="compact_language_profile_selector"]')
        .exists(),
    ).toBe(false);
    expect(wrapper.find("a").exists()).toBe(false);

    await wrapper
      .get(
        ".guided-language-profile-selection-fallback__native [data-option-id=\"en\"] input",
      )
      .setValue(true);
    await wrapper
      .get(".guided-language-profile-selection-fallback__native button")
      .trigger("click");
    expect(wrapper.emitted("confirmRole")?.[0]?.[0]).toMatchObject({
      role: "native",
      selectedOptionIds: ["en"],
    });

    await wrapper
      .get(
        ".guided-language-profile-selection-fallback__learning [data-option-id=\"de\"] input",
      )
      .setValue(true);
    await wrapper
      .get(".guided-language-profile-selection-fallback__learning button")
      .trigger("click");
    expect(wrapper.emitted("confirmRole")?.[1]?.[0]).toMatchObject({
      role: "learning",
      selectedOptionIds: ["de"],
    });

    await wrapper
      .get(
        ".guided-language-profile-selection-fallback__target [data-option-id=\"es\"] input",
      )
      .setValue(true);
    await wrapper
      .get(".guided-language-profile-selection-fallback__target button")
      .trigger("click");
    expect(wrapper.emitted("confirmRole")?.[2]?.[0]).toMatchObject({
      role: "target",
      selectedOptionIds: ["es"],
    });
  });

  it("does not interpret markup in nested copy and does not render a mismatched variant", () => {
    const { component, catalog } = compactGuidedFallback();
    const native = component.nativeLanguageSelector as Record<string, unknown>;
    const withMarkup = {
      ...component,
      nativeLanguageSelector: {
        ...native,
        prompt: {
          messageId: "onboarding.native.prompt",
          fallbackText: "<img src=x onerror=alert(1)>",
        },
      },
    };
    const rendered = mount(GuidedLanguageProfileSelectionFallback, {
      props: { component: withMarkup, catalog },
    });
    expect(rendered.find("img").exists()).toBe(false);
    expect(
      rendered.get(".native-language-selector-fallback__prompt").text(),
    ).toBe("<img src=x onerror=alert(1)>");

    const mismatched = mount(GuidedLanguageProfileSelectionFallback, {
      props: { component: schemaNegativeDefaultVariant(), catalog },
    });
    expect(
      mismatched.find(".guided-language-profile-selection-fallback").exists(),
    ).toBe(false);
    expect(mismatched.find("button").exists()).toBe(false);
    expect(mismatched.emitted("confirmRole")).toBeUndefined();
  });
});
