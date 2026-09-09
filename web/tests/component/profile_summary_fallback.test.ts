import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import ProfileSummaryFallback from "@/features/onboarding/interface/components/profile_summary_fallback.vue";
import { parseScreenDocument } from "@/shared/contracts/validate";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function guidedConfirmationFallback(): Record<string, unknown> {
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
  const fallback = section?.fallback;
  expect(fallback).toEqual(
    expect.objectContaining({
      componentType: "profile_summary_fallback",
      variant: "default",
    }),
  );
  return fallback as Record<string, unknown>;
}

describe("profile_summary_fallback component", () => {
  it("renders the declared confirmation fallback from ScreenDocument data", () => {
    const component = guidedConfirmationFallback();
    const wrapper = mount(ProfileSummaryFallback, { props: { component } });

    const heading = wrapper.get(".profile-summary-fallback__heading");
    expect(heading.element.tagName).toBe("H2");
    expect(heading.attributes("tabindex")).toBe("-1");
    expect(heading.text()).toBe("Confirm profile");
    expect(wrapper.get("section").attributes("data-component-type")).toBe(
      "profile_summary_fallback",
    );
    expect(wrapper.get("section").attributes("data-variant")).toBe("default");

    const back = wrapper.get('[data-action-type="go_back"]');
    expect(back.attributes("type")).toBe("button");
    expect(back.classes()).toContain("profile-summary-fallback__back--secondary");
    expect(back.text()).toBe("Back");

    const confirm = wrapper.get('[data-action-type="advance"]');
    expect(confirm.attributes("type")).toBe("button");
    expect(confirm.classes()).toContain(
      "profile-summary-fallback__confirm--primary",
    );
    expect(confirm.text()).toBe("Confirm");
  });

  it("emits allowlisted advance and go_back actions without treating copy as HTML", async () => {
    const base = guidedConfirmationFallback();
    const component: Record<string, unknown> = {
      ...base,
      heading: {
        messageId: "onboarding.confirm.heading",
        fallbackText: "<script>window.pwned=1</script>",
      },
    };
    const wrapper = mount(ProfileSummaryFallback, { props: { component } });

    expect(wrapper.find("script").exists()).toBe(false);
    expect(wrapper.get(".profile-summary-fallback__heading").text()).toBe(
      "<script>window.pwned=1</script>",
    );

    await wrapper.get('[data-action-type="advance"]').trigger("click");
    expect(wrapper.emitted("advance")).toEqual([[base.confirmAction]]);
    await wrapper.get('[data-action-type="go_back"]').trigger("click");
    expect(wrapper.emitted("goBack")).toEqual([[base.backAction]]);
  });

  it("renders nothing for a mismatched type or a non-go_back back action", () => {
    const base = guidedConfirmationFallback();
    const mismatched = mount(ProfileSummaryFallback, {
      props: {
        component: { ...base, variant: "guided" },
      },
    });
    expect(mismatched.find(".profile-summary-fallback").exists()).toBe(false);

    const forbiddenAction = mount(ProfileSummaryFallback, {
      props: {
        component: {
          ...base,
          backAction: {
            ...(base.backAction as Record<string, unknown>),
            actionType: "submit_language_profile",
          },
        },
      },
    });
    expect(forbiddenAction.find("button").exists()).toBe(false);
    expect(forbiddenAction.emitted("advance")).toBeUndefined();
    expect(forbiddenAction.emitted("goBack")).toBeUndefined();
  });
});
