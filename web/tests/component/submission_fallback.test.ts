import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import SubmissionFallback from "@/features/onboarding/interface/components/submission_fallback.vue";
import { parseScreenDocument } from "@/shared/contracts/validate";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function guidedSubmissionFallback(): Record<string, unknown> {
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
  const fallback = section?.fallback;
  expect(fallback).toEqual(
    expect.objectContaining({
      componentType: "submission_fallback",
      variant: "default",
    }),
  );
  return fallback as Record<string, unknown>;
}

describe("submission_fallback component", () => {
  it("renders the declared submission fallback from ScreenDocument data", () => {
    const component = guidedSubmissionFallback();
    const wrapper = mount(SubmissionFallback, { props: { component } });

    const body = wrapper.get(".submission-fallback__body");
    expect(body.element.tagName).toBe("P");
    expect(body.attributes("tabindex")).toBe("-1");
    expect(body.text()).toBe("Save your language profile.");
    expect(wrapper.get("section").attributes("data-component-type")).toBe(
      "submission_fallback",
    );
    expect(wrapper.get("section").attributes("data-variant")).toBe("default");

    const submit = wrapper.get('[data-action-type="submit_language_profile"]');
    expect(submit.attributes("type")).toBe("button");
    expect(submit.classes()).toContain("submission-fallback__submit--primary");
    expect(submit.text()).toBe("Submit");

    const exit = wrapper.get('[data-action-type="exit_onboarding"]');
    expect(exit.attributes("type")).toBe("button");
    expect(exit.classes()).toContain("submission-fallback__exit--quiet");
    expect(exit.text()).toBe("Exit");
  });

  it("emits allowlisted submit and exit actions without treating copy as HTML", async () => {
    const base = guidedSubmissionFallback();
    const component: Record<string, unknown> = {
      ...base,
      body: {
        messageId: "copy.untranslated.markup",
        fallbackText: "<script>window.pwned=1</script>",
      },
    };
    const wrapper = mount(SubmissionFallback, { props: { component } });

    expect(wrapper.find("script").exists()).toBe(false);
    expect(wrapper.get(".submission-fallback__body").text()).toBe(
      "<script>window.pwned=1</script>",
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

  it("renders nothing for a mismatched type or a non-submit action", () => {
    const base = guidedSubmissionFallback();
    const mismatched = mount(SubmissionFallback, {
      props: {
        component: { ...base, variant: "guided" },
      },
    });
    expect(mismatched.find(".submission-fallback").exists()).toBe(false);

    const forbiddenAction = mount(SubmissionFallback, {
      props: {
        component: {
          ...base,
          submitAction: {
            ...(base.submitAction as Record<string, unknown>),
            actionType: "confirm_role",
          },
        },
      },
    });
    expect(forbiddenAction.find("button").exists()).toBe(false);
    expect(forbiddenAction.emitted("submitLanguageProfile")).toBeUndefined();
    expect(forbiddenAction.emitted("exitOnboarding")).toBeUndefined();
  });
});
