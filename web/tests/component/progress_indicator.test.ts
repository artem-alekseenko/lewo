import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import ProgressIndicator from "@/features/onboarding/interface/components/progress_indicator.vue";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function progressFixture(): Record<string, unknown> {
  return JSON.parse(
    readFileSync(
      join(
        FIXTURES_ROOT,
        "screen-document/known-optional-progress-indicator.json",
      ),
      "utf8",
    ),
  ) as Record<string, unknown>;
}

describe("progress_indicator component", () => {
  it("renders contract step values and accessible name from the known-optional fixture", () => {
    const component = progressFixture();
    const wrapper = mount(ProgressIndicator, { props: { component } });

    const section = wrapper.get("section");
    expect(section.attributes("data-component-type")).toBe("progress_indicator");
    expect(section.attributes("data-variant")).toBe("default");
    expect(section.attributes("data-component-id")).toBe("progress");

    const label = wrapper.get(".progress-indicator__label");
    expect(label.attributes("data-message-id")).toBe("progress.label");
    expect(label.text()).toBe("Step 2 of 6");

    const bar = wrapper.get('[role="progressbar"]');
    expect(bar.attributes("aria-valuemin")).toBe("0");
    expect(bar.attributes("aria-valuemax")).toBe("6");
    expect(bar.attributes("aria-valuenow")).toBe("2");
    expect(bar.attributes("aria-valuetext")).toBe("Step 2 of 6");
    expect(bar.attributes("aria-labelledby")).toBe("progress-label");
    expect(wrapper.get(".progress-indicator__fill").attributes("style")).toContain(
      "33.333",
    );
  });

  it("does not interpret markup in accessible label copy", () => {
    const component: Record<string, unknown> = {
      ...progressFixture(),
      accessibleLabel: {
        messageId: "copy.untranslated.markup",
        fallbackText: "<img src=x onerror=alert(1)>",
      },
    };
    const wrapper = mount(ProgressIndicator, { props: { component } });

    expect(wrapper.find("img").exists()).toBe(false);
    expect(wrapper.get(".progress-indicator__label").text()).toBe(
      "<img src=x onerror=alert(1)>",
    );
  });

  it("renders independent uint8 step fields accepted by ProgressIndicatorComponent, including 0/0", () => {
    const base = progressFixture();
    const empty = mount(ProgressIndicator, {
      props: {
        component: { ...base, currentStep: 0, totalSteps: 0 },
      },
    });
    const emptyRoot = empty.get(".progress-indicator");
    const emptyBar = empty.get('[role="progressbar"]');
    expect(emptyRoot.attributes("data-current-step")).toBe("0");
    expect(emptyRoot.attributes("data-total-steps")).toBe("0");
    expect(emptyBar.attributes("aria-valuemin")).toBe("0");
    expect(emptyBar.attributes("aria-valuemax")).toBe("0");
    expect(emptyBar.attributes("aria-valuenow")).toBe("0");
    expect(empty.get(".progress-indicator__fill").attributes("style")).toContain(
      "0%",
    );
  });

  it("exposes an ARIA-valid progressbar range when currentStep exceeds totalSteps", () => {
    const base = progressFixture();
    const overflow = mount(ProgressIndicator, {
      props: {
        component: { ...base, currentStep: 7, totalSteps: 6 },
      },
    });
    const overflowRoot = overflow.get(".progress-indicator");
    const overflowBar = overflow.get('[role="progressbar"]');
    expect(overflowRoot.attributes("data-current-step")).toBe("7");
    expect(overflowRoot.attributes("data-total-steps")).toBe("6");
    expect(overflowBar.attributes("aria-valuemin")).toBe("0");
    expect(overflowBar.attributes("aria-valuemax")).toBe("6");
    expect(overflowBar.attributes("aria-valuenow")).toBe("6");
    expect(Number(overflowBar.attributes("aria-valuenow"))).toBeLessThanOrEqual(
      Number(overflowBar.attributes("aria-valuemax")),
    );
    expect(
      overflow.get(".progress-indicator__fill").attributes("style"),
    ).toContain("100%");

    const zeroScaleOverflow = mount(ProgressIndicator, {
      props: {
        component: { ...base, currentStep: 3, totalSteps: 0 },
      },
    });
    const zeroScaleRoot = zeroScaleOverflow.get(".progress-indicator");
    const zeroScaleBar = zeroScaleOverflow.get('[role="progressbar"]');
    expect(zeroScaleRoot.attributes("data-current-step")).toBe("3");
    expect(zeroScaleRoot.attributes("data-total-steps")).toBe("0");
    expect(zeroScaleBar.attributes("aria-valuemin")).toBe("0");
    expect(zeroScaleBar.attributes("aria-valuemax")).toBe("0");
    expect(zeroScaleBar.attributes("aria-valuenow")).toBe("0");
    expect(Number(zeroScaleBar.attributes("aria-valuenow"))).toBeLessThanOrEqual(
      Number(zeroScaleBar.attributes("aria-valuemax")),
    );
    expect(
      zeroScaleOverflow.get(".progress-indicator__fill").attributes("style"),
    ).toContain("0%");
  });

  it("renders nothing when the type, variant, or uint8 fields are not the progress contract", () => {
    const base = progressFixture();
    const mismatched = mount(ProgressIndicator, {
      props: {
        component: { ...base, componentType: "validation_summary" },
      },
    });
    expect(mismatched.find(".progress-indicator").exists()).toBe(false);

    const fractional = mount(ProgressIndicator, {
      props: {
        component: { ...base, currentStep: 1.5 },
      },
    });
    expect(fractional.find(".progress-indicator").exists()).toBe(false);

    const outOfRange = mount(ProgressIndicator, {
      props: {
        component: { ...base, totalSteps: 256 },
      },
    });
    expect(outOfRange.find(".progress-indicator").exists()).toBe(false);
  });
});
