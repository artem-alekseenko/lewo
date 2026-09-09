import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import RoleExplanation from "@/features/onboarding/interface/components/role_explanation.vue";
import {
  GUIDED_BASELINE_COMPONENT_TYPES,
  SCREEN_COMPONENT_TYPES,
  createGuidedRendererRegistry,
  createRendererRegistry,
  registerGuidedBaselineComponents,
} from "@/features/onboarding/interface/renderer";
import { parseScreenDocument } from "@/shared/contracts/validate";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function guidedDocument(): Record<string, unknown> {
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
  return JSON.parse(JSON.stringify(parsed.value)) as Record<string, unknown>;
}

describe("guided-baseline renderer registry index", () => {
  it("registers every guided-baseline component and leaves compact for T203", () => {
    const registry = createGuidedRendererRegistry();

    expect(GUIDED_BASELINE_COMPONENT_TYPES).not.toContain(
      "compact_language_profile_selector",
    );
    expect(GUIDED_BASELINE_COMPONENT_TYPES).toHaveLength(
      SCREEN_COMPONENT_TYPES.length - 1,
    );

    for (const componentType of GUIDED_BASELINE_COMPONENT_TYPES) {
      expect(registry.isRegistered(componentType)).toBe(true);
    }
    expect(registry.isRegistered("compact_language_profile_selector")).toBe(
      false,
    );
    expect(registry.rendererFor("role_explanation")).toBe(RoleExplanation);
  });

  it("renders allowlisted primary components from a parsed guided document", () => {
    const registry = createGuidedRendererRegistry();
    const plan = registry.resolveDocument(guidedDocument());

    expect(plan.kind).toBe("render");
    if (plan.kind !== "render") {
      return;
    }
    expect(plan.required.length).toBeGreaterThan(0);
    expect(plan.required.every((section) => section.source === "primary")).toBe(
      true,
    );
    const guidedTypes = new Set<string>(GUIDED_BASELINE_COMPONENT_TYPES);
    expect(
      plan.required.every((section) =>
        guidedTypes.has(section.componentType),
      ),
    ).toBe(true);
  });

  it("does not populate an empty registry until guided registration runs", () => {
    const empty = createRendererRegistry();
    expect(empty.isRegistered("role_explanation")).toBe(false);

    registerGuidedBaselineComponents(empty);
    expect(empty.isRegistered("role_explanation")).toBe(true);
    expect(empty.isRegistered("compact_language_profile_selector")).toBe(false);
  });

  it("does not import compact selector, a router, or a global state library", () => {
    const source = readFileSync(
      "src/features/onboarding/interface/renderer/index.ts",
      "utf8",
    );
    expect(source).not.toMatch(
      /from\s+["'][^"']*compact_language_profile_selector\.vue["']/,
    );
    expect(source).not.toMatch(/vue-router|pinia|vuex|redux/i);
    expect(source).not.toMatch(/\beval\s*\(|new Function\s*\(|document\.write/);

    const pkg = JSON.parse(readFileSync("package.json", "utf8")) as {
      dependencies?: Record<string, string>;
      devDependencies?: Record<string, string>;
    };
    for (const name of ["vue-router", "pinia", "vuex", "redux"]) {
      expect(pkg.dependencies ?? {}).not.toHaveProperty(name);
      expect(pkg.devDependencies ?? {}).not.toHaveProperty(name);
    }
  });
});
