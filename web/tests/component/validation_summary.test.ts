import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import ValidationSummary from "@/features/onboarding/interface/components/validation_summary.vue";

function validationSummary(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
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
    ],
    ...overrides,
  };
}

describe("validation_summary component", () => {
  it("renders the heading and closed-union issues as an error summary", () => {
    const wrapper = mount(ValidationSummary, {
      props: { component: validationSummary() },
    });

    const section = wrapper.get("section");
    expect(section.attributes("data-component-type")).toBe("validation_summary");
    expect(section.attributes("data-variant")).toBe("default");
    expect(section.attributes("role")).toBe("alert");
    expect(section.attributes("tabindex")).toBe("-1");

    const heading = wrapper.get(".validation-summary__heading");
    expect(heading.element.tagName).toBe("H2");
    expect(heading.attributes("tabindex")).toBe("-1");
    expect(heading.attributes("data-message-id")).toBe(
      "onboarding.validation.heading",
    );
    expect(heading.text()).toBe("Fix these language choices");

    const items = wrapper.findAll(".validation-summary__issue");
    expect(items).toHaveLength(2);
    expect(items[0]?.attributes("data-issue-code")).toBe(
      "native_language_required",
    );
    expect(items[0]?.attributes("data-issue-field")).toBe("nativeLanguage");
    expect(items[0]?.attributes("data-message-id")).toBe(
      "validation.native_language_required",
    );
    expect(items[0]?.text()).toBe("Choose a native language.");
    expect(items[0]?.attributes("data-language-role")).toBe("native");
    expect(items[0]?.attributes("id")).toBe(
      "onboarding-error-nativeLanguage-native_language_required",
    );
    expect(items[0]?.get("a").attributes("href")).toBe(
      "#onboarding-control-nativeLanguage",
    );
    expect(items[1]?.attributes("data-issue-code")).toBe(
      "writing_system_required",
    );
    expect(items[1]?.attributes("data-issue-field")).toBe("learningLanguage");
    expect(items[1]?.text()).toBe("Choose a writing system for learning.");
  });

  it("does not interpret markup in heading copy and still lists issues as text", () => {
    const wrapper = mount(ValidationSummary, {
      props: {
        component: validationSummary({
          heading: {
            messageId: "copy.untranslated.markup",
            fallbackText: "<script>window.pwned=1</script>",
          },
        }),
      },
    });

    expect(wrapper.find("script").exists()).toBe(false);
    expect(wrapper.get(".validation-summary__heading").text()).toBe(
      "<script>window.pwned=1</script>",
    );
    expect(wrapper.findAll(".validation-summary__issue")).toHaveLength(2);
  });

  it("renders the heading without an alert list when issues are empty", () => {
    const wrapper = mount(ValidationSummary, {
      props: { component: validationSummary({ issues: [] }) },
    });

    expect(wrapper.get("section").attributes("role")).toBeUndefined();
    expect(wrapper.get(".validation-summary__heading").text()).toBe(
      "Fix these language choices",
    );
    expect(wrapper.find(".validation-summary__issues").exists()).toBe(false);
  });

  it("renders nothing for a mismatched type or an unknown issue code", () => {
    const mismatched = mount(ValidationSummary, {
      props: {
        component: validationSummary({ variant: "guided" }),
      },
    });
    expect(mismatched.find(".validation-summary").exists()).toBe(false);

    const unknownCode = mount(ValidationSummary, {
      props: {
        component: validationSummary({
          issues: [
            {
              code: "run_command",
              field: "nativeLanguage",
              messageId: "validation.run_command",
            },
          ],
        }),
      },
    });
    expect(unknownCode.find(".validation-summary").exists()).toBe(false);

    const duplicate = mount(ValidationSummary, {
      props: {
        component: validationSummary({
          issues: [
            {
              code: "native_language_required",
              field: "nativeLanguage",
              messageId: "validation.native_language_required",
            },
            {
              code: "native_language_required",
              field: "nativeLanguage",
              messageId: "validation.native_language_required",
            },
          ],
        }),
      },
    });
    expect(duplicate.find(".validation-summary").exists()).toBe(false);
  });
});
