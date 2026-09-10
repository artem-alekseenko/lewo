import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import TextNoticeFallback from "@/features/onboarding/interface/components/text_notice_fallback.vue";
import { parseScreenDocument } from "@/shared/contracts/validate";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function guidedRoleExplanationFallback(): Record<string, unknown> {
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
    (item) => item.sectionType === "role_explanation",
  );
  expect(section).toBeDefined();
  const fallback = section?.fallback;
  expect(fallback).toEqual(expect.objectContaining({
    componentType: "text_notice_fallback",
    variant: "default",
  }));
  return fallback as Record<string, unknown>;
}

describe("text_notice_fallback component", () => {
  it("renders the declared text-notice fallback from ScreenDocument data", () => {
    const component = guidedRoleExplanationFallback();
    const wrapper = mount(TextNoticeFallback, { props: { component } });

    const heading = wrapper.get(".text-notice-fallback__heading");
    expect(heading.element.tagName).toBe("H2");
    expect(heading.attributes("tabindex")).toBe("-1");
    expect(heading.text()).toBe("Language roles");
    expect(wrapper.get(".text-notice-fallback__body").text()).toBe(
      "Each language has a role.",
    );
    expect(wrapper.get("section").attributes("data-component-type")).toBe(
      "text_notice_fallback",
    );
    expect(wrapper.get("section").attributes("data-variant")).toBe("default");

    const button = wrapper.get("button");
    expect(button.attributes("type")).toBe("button");
    expect(button.attributes("data-action-type")).toBe("advance");
    expect(button.classes()).toContain("text-notice-fallback__advance--primary");
    expect(button.text()).toBe("Continue");
  });

  it("emits the allowlisted advance action without treating copy as HTML", async () => {
    const base = guidedRoleExplanationFallback();
    const component: Record<string, unknown> = {
      ...base,
      body: {
        messageId: "copy.untranslated.markup",
        fallbackText: "<script>window.pwned=1</script>",
      },
    };
    const wrapper = mount(TextNoticeFallback, { props: { component } });

    expect(wrapper.find("script").exists()).toBe(false);
    expect(wrapper.get(".text-notice-fallback__body").text()).toBe(
      "<script>window.pwned=1</script>",
    );

    await wrapper.get("button").trigger("click");
    expect(wrapper.emitted("advance")).toEqual([[base.advanceAction]]);
  });

  it("renders nothing for a mismatched type or a non-advance action", () => {
    const base = guidedRoleExplanationFallback();
    const mismatched = mount(TextNoticeFallback, {
      props: {
        component: { ...base, variant: "guided" },
      },
    });
    expect(mismatched.find(".text-notice-fallback").exists()).toBe(false);

    const forbiddenAction = mount(TextNoticeFallback, {
      props: {
        component: {
          ...base,
          advanceAction: {
            ...(base.advanceAction as Record<string, unknown>),
            actionType: "exit_onboarding",
          },
        },
      },
    });
    expect(forbiddenAction.find("button").exists()).toBe(false);
    expect(forbiddenAction.emitted("advance")).toBeUndefined();
  });
});
