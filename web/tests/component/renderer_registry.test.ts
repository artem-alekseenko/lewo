import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { parseScreenDocument } from "@/shared/contracts/validate";
import {
  FORBIDDEN_COMPONENT_KEYS,
  RendererRegistryError,
  SCREEN_ACTION_TYPES,
  SCREEN_COMPONENT_TYPES,
  classifyDeclarativeAction,
  createRendererRegistry,
  findForbiddenContent,
  isRendererRegistryError,
  isScreenActionType,
  isScreenComponentType,
  readScreenAllowlists,
  type ScreenAllowlistsView,
  type ScreenComponentType,
} from "@/features/onboarding/interface/renderer/registry";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

function stubRenderer(name: string): { readonly name: string } {
  return { name };
}

function guidedDocument(): Record<string, unknown> {
  const parsed = parseScreenDocument(
    readFixture("screen-document/guided-without-assignment-no-timing-anchor.json"),
  );
  expect(parsed.ok).toBe(true);
  if (!parsed.ok) {
    throw new Error("expected guided fixture to parse");
  }
  return clone(parsed.value);
}

function allowlistsOf(document: Record<string, unknown>): ScreenAllowlistsView {
  const allowlists = readScreenAllowlists(document);
  expect(allowlists).toBeDefined();
  if (allowlists === undefined) {
    throw new Error("expected allowlists");
  }
  return allowlists;
}

function registerAll(
  types: readonly ScreenComponentType[] = SCREEN_COMPONENT_TYPES,
): ReturnType<typeof createRendererRegistry> {
  const registry = createRendererRegistry();
  for (const componentType of types) {
    registry.register(componentType, stubRenderer(componentType));
  }
  return registry;
}

describe("renderer registry", () => {
  it("rejects unknown, duplicate, and missing renderer registrations", () => {
    const registry = createRendererRegistry();
    expect(() =>
      registry.register(
        "not_a_component" as ScreenComponentType,
        stubRenderer("x"),
      ),
    ).toThrow(RendererRegistryError);
    try {
      registry.register(
        "not_a_component" as ScreenComponentType,
        stubRenderer("x"),
      );
    } catch (error) {
      expect(isRendererRegistryError(error)).toBe(true);
      if (isRendererRegistryError(error)) {
        expect(error.code).toBe("unknown_component_type");
      }
    }

    registry.register("role_explanation", stubRenderer("role_explanation"));
    expect(registry.isRegistered("role_explanation")).toBe(true);
    expect(() =>
      registry.register("role_explanation", stubRenderer("again")),
    ).toThrowError(/duplicate_component_type/);
    expect(() => registry.register("text_notice_fallback", null)).toThrowError(
      /missing_renderer/,
    );
    expect(registry.rendererFor("text_notice_fallback")).toBeUndefined();
  });

  it("renders allowlisted primary components from a parsed guided document", () => {
    const document = guidedDocument();
    const registry = registerAll();
    const plan = registry.resolveDocument(document);

    expect(plan.kind).toBe("render");
    if (plan.kind !== "render") {
      return;
    }
    expect(plan.required.length).toBeGreaterThan(0);
    expect(plan.required.every((section) => section.source === "primary")).toBe(
      true,
    );
    expect(
      plan.required.every((section) =>
        isScreenComponentType(section.componentType),
      ),
    ).toBe(true);
    expect(plan.optional).toEqual([]);
  });

  it("skips an unknown optional section without breaking required sections (FM-SCR-001)", () => {
    const document = guidedDocument();
    document.optionalSections = [
      {
        componentType: "future_tips_banner",
        variant: "default",
        componentId: "unknown_optional",
        heading: { messageId: "tips", fallbackText: "Tips" },
      },
    ];
    const registry = registerAll();
    const plan = registry.resolveDocument(document);

    expect(plan.kind).toBe("render");
    if (plan.kind !== "render") {
      return;
    }
    expect(plan.required.length).toBeGreaterThan(0);
    expect(plan.optional).toEqual([
      {
        kind: "skip",
        reason: "unknown_optional",
        sectionId: "unknown_optional",
      },
    ]);
  });

  it("uses a declared independent fallback when the primary type is unregistered (FM-SCR-002)", () => {
    const document = guidedDocument();
    const registry = createRendererRegistry();
    for (const componentType of SCREEN_COMPONENT_TYPES) {
      if (componentType === "language_role_selector") {
        continue;
      }
      registry.register(componentType, stubRenderer(componentType));
    }

    const plan = registry.resolveDocument(document);
    expect(plan.kind).toBe("render");
    if (plan.kind !== "render") {
      return;
    }
    const learning = plan.required.find(
      (section) => section.sectionId === "learning_language_selection",
    );
    expect(learning).toMatchObject({
      kind: "render",
      source: "fallback",
      componentType: "learning_language_selector_fallback",
      variant: "default",
    });
    expect(learning?.renderer).toEqual(
      stubRenderer("learning_language_selector_fallback"),
    );
  });

  it("invokes safe local fallback when a required section has no independent fallback", () => {
    const document = guidedDocument();
    const registry = createRendererRegistry();
    registry.register("role_explanation", stubRenderer("role_explanation"));

    const plan = registry.resolveDocument(document);
    expect(plan).toEqual({
      kind: "safe_local_fallback",
      reason: "unsupported_required_component",
      failedSectionId: "native_language_selection",
      emitDiagnostic: true,
    });
  });

  it("does not execute forbidden keys and values (FR-SCR-005, FM-SCR-003)", () => {
    const document = guidedDocument();
    const sections = document.requiredSections;
    expect(Array.isArray(sections)).toBe(true);
    if (!Array.isArray(sections) || !isRecord(sections[0])) {
      throw new Error("expected required section");
    }
    const primary = sections[0].primary;
    expect(isRecord(primary)).toBe(true);
    if (!isRecord(primary)) {
      return;
    }
    primary.script = "alert(1)";
    primary.href = "https://evil.example/navigate";

    expect(findForbiddenContent(primary)).toBe(true);
    expect(FORBIDDEN_COMPONENT_KEYS).toContain("script");

    const registry = registerAll();
    const plan = registry.resolveDocument(document);
    expect(plan.kind).toBe("safe_local_fallback");
    if (plan.kind === "safe_local_fallback") {
      expect(plan.reason).toBe("document_incompatible");
      expect(plan.emitDiagnostic).toBe(true);
      expect(plan.failedSectionId).toBeUndefined();
    }
    expect(registry.rendererFor("role_explanation")).toEqual(
      stubRenderer("role_explanation"),
    );
  });

  it("classifies unknown and non-allowlisted actions as forbidden and never allowlisted", () => {
    const document = guidedDocument();
    const allowlists = allowlistsOf(document);
    const allowed = classifyDeclarativeAction(
      {
        actionId: "advance_roles",
        actionType: "advance",
        label: { messageId: "action.continue", fallbackText: "Continue" },
        emphasis: "primary",
      },
      allowlists,
    );
    expect(allowed).toEqual({ kind: "allowlisted", actionType: "advance" });

    expect(
      classifyDeclarativeAction(
        { actionType: "run_script", href: "javascript:alert(1)" },
        allowlists,
      ).kind,
    ).toBe("forbidden");
    expect(
      classifyDeclarativeAction({ actionType: "navigate_url" }, allowlists).kind,
    ).toBe("forbidden");

    const narrowed: ScreenAllowlistsView = {
      ...allowlists,
      actions: new Set(["go_back"]),
    };
    const registry = registerAll();
    expect(
      registry.classifyAction({ actionType: "advance" }, narrowed).kind,
    ).toBe("forbidden");
    expect(isScreenActionType("advance")).toBe(true);
    expect(SCREEN_ACTION_TYPES).not.toContain("navigate_url");
  });

  it("uses safe local fallback for a forbidden action on a required primary with no independent fallback", () => {
    const document = guidedDocument();
    const sections = document.requiredSections;
    if (!Array.isArray(sections) || !isRecord(sections[0])) {
      throw new Error("expected required section");
    }
    const primary = sections[0].primary;
    if (!isRecord(primary) || !isRecord(primary.advanceAction)) {
      throw new Error("expected advance action");
    }
    primary.advanceAction.actionType = "run_command";
    const fallback = sections[0].fallback;
    if (!isRecord(fallback) || !isRecord(fallback.advanceAction)) {
      throw new Error("expected fallback action");
    }
    fallback.advanceAction.actionType = "run_command";

    const registry = registerAll();
    const plan = registry.resolveDocument(document);
    expect(plan.kind).toBe("safe_local_fallback");
    if (plan.kind === "safe_local_fallback") {
      expect(plan.reason).toBe("document_incompatible");
      expect(plan.emitDiagnostic).toBe(true);
      expect(plan.failedSectionId).toBe("role_explanation");
    }
  });

  it("skips a known optional component that is not registered", () => {
    const document = guidedDocument();
    document.optionalSections = [
      readFixture("screen-document/known-optional-progress-indicator.json"),
    ];
    const registry = createRendererRegistry();
    for (const componentType of SCREEN_COMPONENT_TYPES) {
      if (componentType === "progress_indicator") {
        continue;
      }
      registry.register(componentType, stubRenderer(componentType));
    }

    const plan = registry.resolveDocument(document);
    expect(plan.kind).toBe("render");
    if (plan.kind !== "render") {
      return;
    }
    expect(plan.optional).toEqual([
      {
        kind: "skip",
        reason: "unsupported_optional",
        sectionId: "progress",
      },
    ]);
  });

  it("does not import a router, global state library, or evaluate document scripts", () => {
    const source = readFileSync(
      "src/features/onboarding/interface/renderer/registry.ts",
      "utf8",
    );
    expect(source).not.toMatch(/vue-router|pinia|vuex|redux/i);
    expect(source).not.toMatch(/\beval\s*\(|new Function\s*\(|document\.write/);
    expect(source).toMatch(/createRendererRegistry/);
  });
});

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
