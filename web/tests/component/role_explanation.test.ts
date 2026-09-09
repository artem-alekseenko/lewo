import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import RoleExplanation from "@/features/onboarding/interface/components/role_explanation.vue";
import { parseScreenDocument } from "@/shared/contracts/validate";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function guidedRoleExplanationPrimary(): Record<string, unknown> {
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
  const primary = section?.primary;
  expect(primary).toEqual(expect.objectContaining({
    componentType: "role_explanation",
    variant: "guided",
  }));
  return primary as Record<string, unknown>;
}

describe("role_explanation component", () => {
  it("renders contract heading, body, and native advance control from ScreenDocument data", () => {
    const component = guidedRoleExplanationPrimary();
    const wrapper = mount(RoleExplanation, { props: { component } });

    const heading = wrapper.get(".role-explanation__heading");
    expect(heading.element.tagName).toBe("H2");
    expect(heading.attributes("tabindex")).toBe("-1");
    expect(heading.attributes("data-message-id")).toBe("onboarding.roles.heading");
    expect(heading.text()).toBe("Language roles");

    const body = wrapper.get(".role-explanation__body");
    expect(body.text()).toBe("Each language has a role.");
    expect(wrapper.get("section").attributes("data-component-type")).toBe(
      "role_explanation",
    );

    const button = wrapper.get("button");
    expect(button.attributes("type")).toBe("button");
    expect(button.attributes("data-action-type")).toBe("advance");
    expect(button.attributes("href")).toBeUndefined();
    expect(button.classes()).toContain("role-explanation__advance--primary");
    expect(button.text()).toBe("Continue");
  });

  it("emits the allowlisted advance action and does not interpret markup in copy", async () => {
    const base = guidedRoleExplanationPrimary();
    const component: Record<string, unknown> = {
      ...base,
      heading: {
        messageId: "onboarding.roles.heading",
        fallbackText: "<img src=x onerror=alert(1)>",
      },
    };
    const wrapper = mount(RoleExplanation, { props: { component } });

    expect(wrapper.find("img").exists()).toBe(false);
    expect(wrapper.get(".role-explanation__heading").text()).toBe(
      "<img src=x onerror=alert(1)>",
    );

    await wrapper.get("button").trigger("click");
    expect(wrapper.emitted("advance")).toEqual([[base.advanceAction]]);
  });

  it("renders nothing when the component type, variant, or action is not the role-explanation contract", () => {
    const base = guidedRoleExplanationPrimary();
    const mismatched = mount(RoleExplanation, {
      props: {
        component: { ...base, componentType: "text_notice_fallback" },
      },
    });
    expect(mismatched.find(".role-explanation").exists()).toBe(false);

    const forbiddenAction = mount(RoleExplanation, {
      props: {
        component: {
          ...base,
          advanceAction: {
            ...(base.advanceAction as Record<string, unknown>),
            actionType: "submit_language_profile",
          },
        },
      },
    });
    expect(forbiddenAction.find("button").exists()).toBe(false);
    expect(forbiddenAction.emitted("advance")).toBeUndefined();
  });
});
