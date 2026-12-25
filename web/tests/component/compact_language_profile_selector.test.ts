import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import CompactLanguageProfileSelector from "@/features/onboarding/interface/components/compact_language_profile_selector.vue";
import { parseScreenDocument } from "@/shared/contracts/validate";
import { withCatalogueDocument } from "./catalogue_options";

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
  return withCatalogueDocument(parsed.value as Record<string, unknown>);
}

function compactPrimary(): {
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
  const primary = compact?.primary;
  expect(primary).toEqual(
    expect.objectContaining({
      componentType: "compact_language_profile_selector",
      variant: "compact",
    }),
  );
  return {
    component: primary as Record<string, unknown>,
    catalog: document.catalog,
  };
}

describe("compact_language_profile_selector component", () => {
  it("selects all roles on one screen and emits advance when valid (FR-EXP-003)", async () => {
    const { component, catalog } = compactPrimary();
    const wrapper = mount(CompactLanguageProfileSelector, {
      props: { component, catalog },
    });

    const root = wrapper.get(".compact-language-profile-selector");
    expect(root.attributes("data-component-type")).toBe(
      "compact_language_profile_selector",
    );
    expect(root.attributes("data-variant")).toBe("compact");
    expect(root.attributes("data-component-id")).toBe("compact_profile_primary");
    expect(wrapper.get(".compact-language-profile-selector__heading").text()).toBe(
      "Language profile",
    );
    expect(wrapper.find(".compact-language-profile-selector__native").exists()).toBe(
      true,
    );
    expect(wrapper.find(".compact-language-profile-selector__learning").exists()).toBe(
      true,
    );
    expect(wrapper.find(".compact-language-profile-selector__targets").exists()).toBe(
      true,
    );
    expect(wrapper.find(".language-role-selector").exists()).toBe(false);
    expect(
      wrapper.find('[data-component-type="guided_language_profile_selection_fallback"]')
        .exists(),
    ).toBe(false);
    expect(wrapper.find("a").exists()).toBe(false);

    const nativeGroup = wrapper.get(
      ".compact-language-profile-selector__native .compact-language-profile-selector__options",
    );
    expect(nativeGroup.attributes("role")).toBe("radiogroup");
    expect(
      wrapper
        .get(".compact-language-profile-selector__targets .compact-language-profile-selector__options")
        .attributes("role"),
    ).toBe("group");
    expect(
      wrapper.get('.compact-language-profile-selector__targets [data-option-id="en"] input')
        .attributes("type"),
    ).toBe("checkbox");
    // No catalogue language is right-to-left; each option keeps its own `dir`.
    expect(
      wrapper.get('[data-option-id="sr-Cyrl"]').attributes("dir"),
    ).toBe("ltr");

    const advance = wrapper.get("button");
    expect(advance.attributes("data-action-type")).toBe("advance");
    expect(advance.attributes("href")).toBeUndefined();
    expect(advance.classes()).toContain(
      "compact-language-profile-selector__advance--primary",
    );

    await wrapper
      .get(".compact-language-profile-selector__native [data-option-id=\"en\"] input")
      .setValue(true);
    await wrapper
      .get(".compact-language-profile-selector__learning [data-option-id=\"sr-Latn\"] input")
      .setValue(true);
    await wrapper
      .get(".compact-language-profile-selector__targets [data-option-id=\"ru\"] input")
      .setValue(true);
    await advance.trigger("click");

    expect(wrapper.emitted("advance")).toEqual([
      [
        {
          action: component.advanceAction,
          nativeOptionId: "en",
          learningOptionId: "sr-Latn",
          targetOptionIds: ["ru"],
        },
      ],
    ]);
  });

  it("shows in-place validation and does not emit advance for incomplete or native-as-target selections", async () => {
    const { component, catalog } = compactPrimary();
    const wrapper = mount(CompactLanguageProfileSelector, {
      props: { component, catalog },
    });

    await wrapper.get("button").trigger("click");
    expect(wrapper.emitted("advance")).toBeUndefined();
    expect(
      wrapper
        .get(".compact-language-profile-selector__errors")
        .attributes("role"),
    ).toBe("alert");
    expect(
      wrapper
        .get('[data-issue-code="native_language_required"] a')
        .attributes("href"),
    ).toBe("#onboarding-control-nativeLanguage");
    expect(
      wrapper
        .findAll("[data-issue-code]")
        .map((node) => node.attributes("data-issue-code")),
    ).toEqual(
      expect.arrayContaining([
        "native_language_required",
        "learning_language_required",
        "target_language_required",
      ]),
    );
    expect(
      wrapper
        .get(".compact-language-profile-selector__native .compact-language-profile-selector__options")
        .attributes("id"),
    ).toBe("onboarding-control-nativeLanguage");
    expect(
      wrapper
        .get(".compact-language-profile-selector__native .compact-language-profile-selector__options")
        .attributes("aria-invalid"),
    ).toBe("true");

    await wrapper
      .get(".compact-language-profile-selector__native [data-option-id=\"en\"] input")
      .setValue(true);
    await wrapper
      .get(".compact-language-profile-selector__learning [data-option-id=\"sr-Latn\"] input")
      .setValue(true);
    await wrapper
      .get(".compact-language-profile-selector__targets [data-option-id=\"en\"] input")
      .setValue(true);
    await wrapper.get("button").trigger("click");
    expect(wrapper.emitted("advance")).toBeUndefined();
    expect(
      wrapper
        .findAll('[data-issue-code="native_language_is_target"]')
        .length,
    ).toBeGreaterThan(0);
    expect(
      wrapper
        .get(".compact-language-profile-selector__targets .compact-language-profile-selector__options")
        .attributes("aria-invalid"),
    ).toBe("true");
  });

  it("focuses the linked error summary after a failed advance (FR-A11Y-003)", async () => {
    const { component, catalog } = compactPrimary();
    const attachTo = document.createElement("div");
    document.body.append(attachTo);
    const wrapper = mount(CompactLanguageProfileSelector, {
      attachTo,
      props: { component, catalog },
    });

    await wrapper.get("button").trigger("click");
    expect(document.activeElement).toBe(
      wrapper.get(".compact-language-profile-selector__errors").element,
    );

    wrapper.unmount();
    attachTo.remove();
  });

  it("does not interpret markup in copy and does not render a mismatched variant", () => {
    const { component, catalog } = compactPrimary();
    const withMarkup = {
      ...component,
      heading: {
        messageId: "copy.untranslated.markup",
        fallbackText: "<img src=x onerror=alert(1)>",
      },
    };
    const rendered = mount(CompactLanguageProfileSelector, {
      props: { component: withMarkup, catalog },
    });
    expect(rendered.find("img").exists()).toBe(false);
    expect(rendered.get(".compact-language-profile-selector__heading").text()).toBe(
      "<img src=x onerror=alert(1)>",
    );

    const mismatched = mount(CompactLanguageProfileSelector, {
      props: {
        component: { ...component, variant: "guided" },
        catalog,
      },
    });
    expect(mismatched.find(".compact-language-profile-selector").exists()).toBe(
      false,
    );
    expect(mismatched.find("button").exists()).toBe(false);
    expect(mismatched.emitted("advance")).toBeUndefined();
  });
});
