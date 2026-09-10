import { describe, expect, it } from "vitest";
import { computed, defineComponent, nextTick, ref } from "vue";
import { mount } from "@vue/test-utils";
import {
  controlAccessibilityAttrs,
  controlHrefForField,
  controlIdForField,
  errorIdForIssue,
  errorSummaryFocusKey,
  fieldAttrsForField,
  fieldAttrsForRole,
  fieldForValidationIssueCode,
  fieldsHostedBySection,
  findControlForField,
  findErrorSummary,
  findStepHeading,
  firstInvalidRequiredSectionIndex,
  focusElement,
  focusErrorSummary,
  focusStepHeading,
  followErrorSummaryLink,
  isFailedValidationSubmit,
  joinDescribedBy,
  languageRoleForField,
  atLeastOneSelectionInstructionId,
  selectionContainerRequiredAttr,
  selectionOptionRequiredAttr,
  nextTabTarget,
  sectionHostsField,
  shouldPreventTabKey,
  tabbableElements,
  useOnboardingFocus,
  validationIssuesForSection,
  validationIssuesFromSubmitResult,
} from "@/features/onboarding/interface/focus";

function attachHost(html: string): HTMLElement {
  const host = document.createElement("div");
  host.innerHTML = html;
  document.body.append(host);
  return host;
}

describe("onboarding focus management", () => {
  it("maps language-role fields to control ids, hrefs, and ARIA association (FR-A11Y-004/005)", () => {
    expect(languageRoleForField("nativeLanguage")).toBe("native");
    expect(languageRoleForField("learningLanguage")).toBe("learning");
    expect(languageRoleForField("targetLanguages")).toBe("target");
    expect(languageRoleForField("unknown")).toBeUndefined();
    expect(controlIdForField("nativeLanguage")).toBe(
      "onboarding-control-nativeLanguage",
    );
    expect(controlHrefForField("nativeLanguage")).toBe(
      "#onboarding-control-nativeLanguage",
    );
    expect(controlHrefForField("not-a-field")).toBeUndefined();
    expect(fieldAttrsForRole("native")).toEqual({
      id: "onboarding-control-nativeLanguage",
      "data-focus-field": "nativeLanguage",
    });
    expect(fieldAttrsForField("targetLanguages")).toEqual({
      id: "onboarding-control-targetLanguages",
      "data-focus-field": "targetLanguages",
    });
    expect(joinDescribedBy(undefined, "err-native", "")).toBe("err-native");
    expect(selectionContainerRequiredAttr(false)).toEqual({
      "aria-required": "true",
    });
    expect(selectionContainerRequiredAttr(true)).toEqual({});
    expect(selectionOptionRequiredAttr(true)).toEqual({});
    expect(selectionOptionRequiredAttr(false)).toEqual({});
    expect(
      atLeastOneSelectionInstructionId("onboarding-control-targetLanguages"),
    ).toBe("onboarding-control-targetLanguages-at-least-one");
    expect(
      controlAccessibilityAttrs({
        labelledBy: "native-prompt",
        required: true,
        invalid: true,
        describedBy: "err-native",
      }),
    ).toEqual({
      "aria-labelledby": "native-prompt",
      "aria-required": "true",
      "aria-invalid": "true",
      "aria-describedby": "err-native",
    });
    expect(fieldForValidationIssueCode("native_language_required")).toBe(
      "nativeLanguage",
    );
    expect(
      fieldForValidationIssueCode("unsupported_language", "learningLanguage"),
    ).toBe("learningLanguage");
    expect(
      validationIssuesFromSubmitResult({
        ok: false,
        kind: "validation",
        code: "native_language_required",
        messageId: "error.native_language_required",
      }),
    ).toEqual([
      {
        code: "native_language_required",
        field: "nativeLanguage",
        messageId: "error.native_language_required",
      },
    ]);
    const firstLocal = {
      ok: false as const,
      kind: "local_validation" as const,
      issues: [
        {
          code: "target_language_required",
          field: "targetLanguages",
          messageId: "validation.target_language_required",
        },
      ],
    };
    const secondLocal = { ...firstLocal };
    expect(isFailedValidationSubmit(firstLocal)).toBe(true);
    expect(errorSummaryFocusKey(firstLocal)).toBe(firstLocal);
    expect(errorSummaryFocusKey(secondLocal)).not.toBe(
      errorSummaryFocusKey(firstLocal),
    );
    expect(
      errorSummaryFocusKey({ ok: false, kind: "api_error" }),
    ).toBeUndefined();
    expect(errorIdForIssue("nativeLanguage", "native_language_required")).toBe(
      "onboarding-error-nativeLanguage-native_language_required",
    );
    expect(
      fieldsHostedBySection({
        componentType: "language_role_selector",
        component: { role: "native" },
      }),
    ).toEqual(["nativeLanguage"]);
    expect(
      sectionHostsField(
        {
          componentType: "language_profile_submission",
          component: {},
        },
        "nativeLanguage",
      ),
    ).toBe(false);
    expect(
      firstInvalidRequiredSectionIndex(
        [
          { componentType: "role_explanation", component: {} },
          {
            componentType: "language_role_selector",
            component: { role: "native" },
          },
          {
            componentType: "language_role_selector",
            component: { role: "learning" },
          },
          { componentType: "language_profile_submission", component: {} },
        ],
        [
          { field: "nativeLanguage" },
          { field: "learningLanguage" },
        ],
      ),
    ).toBe(1);
    expect(
      validationIssuesForSection(
        {
          componentType: "language_role_selector",
          component: { role: "native" },
        },
        [
          {
            code: "native_language_required",
            field: "nativeLanguage",
            messageId: "validation.native_language_required",
          },
          {
            code: "learning_language_required",
            field: "learningLanguage",
            messageId: "validation.learning_language_required",
          },
        ],
      ).map((issue) => issue.field),
    ).toEqual(["nativeLanguage"]);
  });

  it("focuses the step heading and a failed-submit error summary linked to invalid controls (FR-A11Y-003)", () => {
    const host = attachHost(`
      <div class="onboarding-view">
        <section class="validation-summary" role="alert" tabindex="-1">
          <h2>Fix the following.</h2>
          <a href="#onboarding-control-nativeLanguage">Choose a native language.</a>
        </section>
        <div class="onboarding-view__required">
          <h2 tabindex="-1">Choose native language.</h2>
          <div id="onboarding-control-nativeLanguage" data-focus-field="nativeLanguage" role="radiogroup">
            <input type="radio" name="native" value="en">
          </div>
          <button type="button">Continue</button>
        </div>
      </div>
    `);

    const heading = findStepHeading(host);
    expect(heading?.textContent?.trim()).toBe("Choose native language.");
    expect(focusStepHeading(host)).toBe(true);
    expect(document.activeElement).toBe(heading);

    const summary = findErrorSummary(host);
    expect(summary?.getAttribute("role")).toBe("alert");
    expect(focusErrorSummary(host)).toBe(true);
    expect(document.activeElement).toBe(summary);

    const control = findControlForField(host, "nativeLanguage");
    expect(control?.id).toBe("onboarding-control-nativeLanguage");
    expect(followErrorSummaryLink(host, "nativeLanguage")).toBe(true);
    expect(document.activeElement).toBe(control);

    host.remove();
  });

  it("makes a non-interactive heading programmatically focusable and keeps focus visible-capable", () => {
    const host = attachHost(`<h2>Language roles</h2>`);
    const heading = host.querySelector("h2");
    expect(heading).toBeInstanceOf(HTMLElement);
    expect(focusElement(heading)).toBe(true);
    expect(heading?.getAttribute("tabindex")).toBe("-1");
    expect(document.activeElement).toBe(heading);
    host.remove();
  });

  it("keeps selection, confirmation, and submission in tab order without wrapping (FR-A11Y-002)", () => {
    const host = attachHost(`
      <div>
        <input type="radio" name="native" value="en">
        <button type="button">Confirm</button>
        <button type="button">Submit</button>
        <button type="button" disabled>Hidden submit</button>
        <h2 tabindex="-1">Heading</h2>
      </div>
    `);
    const stops = tabbableElements(host);
    expect(stops.map((node) => node.tagName)).toEqual([
      "INPUT",
      "BUTTON",
      "BUTTON",
    ]);
    expect(nextTabTarget(host, stops[0] ?? null, false)).toBe(stops[1]);
    expect(nextTabTarget(host, stops[2] ?? null, false)).toBeNull();
    expect(nextTabTarget(host, stops[0] ?? null, true)).toBeNull();
    expect(
      shouldPreventTabKey(
        new KeyboardEvent("keydown", { key: "Tab", bubbles: true }),
      ),
    ).toBe(false);
    host.remove();
  });

  it("moves view focus to the heading on step change and to the error summary on each failed submit", async () => {
    const stepKey = ref("roles:0");
    const summaryFocusKey = ref<unknown>(undefined);
    const Probe = defineComponent({
      setup() {
        const root = ref<HTMLElement | null>(null);
        useOnboardingFocus({
          root,
          stepKey,
          errorSummaryFocusKey: summaryFocusKey,
        });
        const heading = computed(() =>
          stepKey.value === "roles:0"
            ? "Language roles"
            : "Choose native language.",
        );
        const summaryPresent = computed(
          () => summaryFocusKey.value !== undefined,
        );
        return { root, heading, summaryPresent };
      },
      template: `
        <div ref="root">
          <div class="onboarding-view__required">
            <h2>{{ heading }}</h2>
            <button type="button">Continue</button>
          </div>
          <div v-if="summaryPresent" role="alert" tabindex="-1">Fix the following.</div>
        </div>
      `,
    });
    const attachTo = document.createElement("div");
    document.body.append(attachTo);
    const wrapper = mount(Probe, { attachTo });
    await nextTick();
    await nextTick();
    expect(document.activeElement?.textContent).toBe("Language roles");

    stepKey.value = "native:1";
    await nextTick();
    await nextTick();
    expect(document.activeElement?.textContent).toBe("Choose native language.");

    summaryFocusKey.value = { attempt: 1 };
    await nextTick();
    await nextTick();
    const summary = wrapper.get('[role="alert"]').element;
    expect(document.activeElement).toBe(summary);

    const continueButton = wrapper.get("button").element;
    expect(continueButton).toBeInstanceOf(HTMLElement);
    if (!(continueButton instanceof HTMLElement)) {
      return;
    }
    continueButton.focus();
    expect(document.activeElement?.tagName).toBe("BUTTON");

    summaryFocusKey.value = { attempt: 2 };
    await nextTick();
    await nextTick();
    expect(document.activeElement).toBe(summary);
    expect(document.activeElement?.textContent).toBe("Fix the following.");

    stepKey.value = "native:1";
    summaryFocusKey.value = { attempt: 3 };
    await nextTick();
    await nextTick();
    expect(document.activeElement).toBe(summary);

    wrapper.unmount();
    attachTo.remove();
  });
});
