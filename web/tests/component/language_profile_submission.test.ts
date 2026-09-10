import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import LanguageProfileSubmission from "@/features/onboarding/interface/components/language_profile_submission.vue";
import { parseScreenDocument } from "@/shared/contracts/validate";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function guidedSubmissionPrimary(): Record<string, unknown> {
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
    (item) => item.sectionType === "language_profile_submission",
  );
  expect(section).toBeDefined();
  const primary = section?.primary;
  expect(primary).toEqual(
    expect.objectContaining({
      componentType: "language_profile_submission",
      variant: "default",
    }),
  );
  return primary as Record<string, unknown>;
}

describe("language_profile_submission component", () => {
  it("renders contract heading, body, and native submit/exit controls from ScreenDocument data", () => {
    const component = guidedSubmissionPrimary();
    const wrapper = mount(LanguageProfileSubmission, { props: { component } });

    const heading = wrapper.get(".language-profile-submission__heading");
    expect(heading.element.tagName).toBe("H2");
    expect(heading.attributes("tabindex")).toBe("-1");
    expect(heading.attributes("data-message-id")).toBe(
      "onboarding.submit.heading",
    );
    expect(heading.text()).toBe("Submit profile");
    expect(wrapper.get(".language-profile-submission__body").text()).toBe(
      "Save your language profile.",
    );
    expect(wrapper.get("section").attributes("data-component-type")).toBe(
      "language_profile_submission",
    );
    expect(wrapper.get("section").attributes("data-variant")).toBe("default");

    const submit = wrapper.get('[data-action-type="submit_language_profile"]');
    expect(submit.attributes("type")).toBe("button");
    expect(submit.attributes("href")).toBeUndefined();
    expect(submit.classes()).toContain(
      "language-profile-submission__submit--primary",
    );
    expect(submit.text()).toBe("Submit");

    const exit = wrapper.get('[data-action-type="exit_onboarding"]');
    expect(exit.attributes("type")).toBe("button");
    expect(exit.classes()).toContain(
      "language-profile-submission__exit--quiet",
    );
    expect(exit.text()).toBe("Exit");
  });

  it("emits allowlisted submit and exit actions and does not interpret markup in copy", async () => {
    const base = guidedSubmissionPrimary();
    const component: Record<string, unknown> = {
      ...base,
      body: {
        messageId: "copy.untranslated.markup",
        fallbackText: "<img src=x onerror=alert(1)>",
      },
    };
    const wrapper = mount(LanguageProfileSubmission, { props: { component } });

    expect(wrapper.find("img").exists()).toBe(false);
    expect(wrapper.get(".language-profile-submission__body").text()).toBe(
      "<img src=x onerror=alert(1)>",
    );

    await wrapper
      .get('[data-action-type="submit_language_profile"]')
      .trigger("click");
    expect(wrapper.emitted("submitLanguageProfile")).toEqual([
      [base.submitAction],
    ]);

    await wrapper.get('[data-action-type="exit_onboarding"]').trigger("click");
    expect(wrapper.emitted("exitOnboarding")).toEqual([[base.exitAction]]);
  });

  it("renders nothing when the component type, variant, or action is not the submission contract", () => {
    const base = guidedSubmissionPrimary();
    const mismatched = mount(LanguageProfileSubmission, {
      props: {
        component: { ...base, componentType: "submission_fallback" },
      },
    });
    expect(mismatched.find(".language-profile-submission").exists()).toBe(false);

    const forbiddenAction = mount(LanguageProfileSubmission, {
      props: {
        component: {
          ...base,
          submitAction: {
            ...(base.submitAction as Record<string, unknown>),
            actionType: "advance",
          },
        },
      },
    });
    expect(forbiddenAction.find("button").exists()).toBe(false);
    expect(forbiddenAction.emitted("submitLanguageProfile")).toBeUndefined();
    expect(forbiddenAction.emitted("exitOnboarding")).toBeUndefined();
  });
});
