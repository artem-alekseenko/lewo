import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import LanguageProfileConfirmation from "@/features/onboarding/interface/components/language_profile_confirmation.vue";
import { parseScreenDocument } from "@/shared/contracts/validate";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function guidedConfirmationPrimary(): Record<string, unknown> {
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
  const sections = parsed.value.requiredSections;
  expect(Array.isArray(sections)).toBe(true);
  const section = (sections as Record<string, unknown>[]).find(
    (item) => item.sectionType === "language_profile_confirmation",
  );
  expect(section).toBeDefined();
  const primary = section?.primary;
  expect(primary).toEqual(
    expect.objectContaining({
      componentType: "language_profile_confirmation",
      variant: "default",
    }),
  );
  return primary as Record<string, unknown>;
}

describe("language_profile_confirmation component", () => {
  it("renders contract labels and native confirm/back controls from ScreenDocument data", () => {
    const component = guidedConfirmationPrimary();
    const wrapper = mount(LanguageProfileConfirmation, {
      props: {
        component,
        nativeLanguageDisplay: "English e\u0301",
        learningLanguageDisplay: "Russian",
        targetLanguagesDisplay: ["Serbian (Cyrillic)", "Serbian (Latin)"],
      },
    });

    const heading = wrapper.get(".language-profile-confirmation__heading");
    expect(heading.element.tagName).toBe("H2");
    expect(heading.attributes("tabindex")).toBe("-1");
    expect(heading.attributes("data-message-id")).toBe(
      "onboarding.confirm.heading",
    );
    expect(heading.text()).toBe("Confirm profile");

    const terms = wrapper.findAll(".language-profile-confirmation__term");
    expect(terms.map((term) => term.text())).toEqual([
      "Native",
      "Learning",
      "Targets",
    ]);
    expect(
      wrapper.findAll(".language-profile-confirmation__value")[0]?.text(),
    ).toBe("English \u00e9");
    expect(
      wrapper
        .findAll(".language-profile-confirmation__target")
        .map((item) => item.text()),
    ).toEqual(["Serbian (Cyrillic)", "Serbian (Latin)"]);

    const root = wrapper.get("section");
    expect(root.attributes("data-component-type")).toBe(
      "language_profile_confirmation",
    );
    expect(root.attributes("data-variant")).toBe("default");

    const back = wrapper.get(
      '[data-action-type="go_back"]',
    );
    expect(back.attributes("type")).toBe("button");
    expect(back.attributes("href")).toBeUndefined();
    expect(back.classes()).toContain(
      "language-profile-confirmation__back--secondary",
    );
    expect(back.text()).toBe("Back");

    const confirm = wrapper.get('[data-action-type="advance"]');
    expect(confirm.attributes("type")).toBe("button");
    expect(confirm.classes()).toContain(
      "language-profile-confirmation__confirm--primary",
    );
    expect(confirm.text()).toBe("Confirm");
  });

  it("emits allowlisted advance and go_back actions and does not interpret markup in copy", async () => {
    const base = guidedConfirmationPrimary();
    const component: Record<string, unknown> = {
      ...base,
      heading: {
        messageId: "copy.untranslated.markup",
        fallbackText: "<img src=x onerror=alert(1)>",
      },
    };
    const wrapper = mount(LanguageProfileConfirmation, {
      props: { component },
    });

    expect(wrapper.find("img").exists()).toBe(false);
    expect(wrapper.get(".language-profile-confirmation__heading").text()).toBe(
      "<img src=x onerror=alert(1)>",
    );

    await wrapper.get('[data-action-type="advance"]').trigger("click");
    expect(wrapper.emitted("advance")).toEqual([[base.confirmAction]]);

    await wrapper.get('[data-action-type="go_back"]').trigger("click");
    expect(wrapper.emitted("goBack")).toEqual([[base.backAction]]);
  });

  it("renders nothing when the component type, variant, or action is not the confirmation contract", () => {
    const base = guidedConfirmationPrimary();
    const mismatched = mount(LanguageProfileConfirmation, {
      props: {
        component: { ...base, componentType: "profile_summary_fallback" },
      },
    });
    expect(mismatched.find(".language-profile-confirmation").exists()).toBe(
      false,
    );

    const forbiddenAction = mount(LanguageProfileConfirmation, {
      props: {
        component: {
          ...base,
          backAction: {
            ...(base.backAction as Record<string, unknown>),
            actionType: "exit_onboarding",
          },
        },
      },
    });
    expect(forbiddenAction.find("button").exists()).toBe(false);
    expect(forbiddenAction.emitted("advance")).toBeUndefined();
    expect(forbiddenAction.emitted("goBack")).toBeUndefined();
  });
});
