/**
 * Component-level ScreenDocument contract tests (T219).
 *
 * ADR-0003: Vue renderers consume allowlisted semantic components/actions only;
 * layout stays client-owned; forbidden executable/navigation content is never
 * interpreted. In-page `#onboarding-control-*` fragment links are client-owned
 * error-summary targets (T237 / FR-A11Y-003), not ScreenDocument URLs.
 * AC-US3-001: every capability fixture yields a mutually supported
 * render plan or the specified safe local fallback.
 *
 * Fallback *behavior* for unsupported required sections and non-execution of
 * forbidden actions is T220 (`screen_fallbacks.test.ts`), not this file.
 */
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import type { Component } from "vue";
import {
  COMPACT_SELECTOR_COMPONENT_TYPE,
  GUIDED_BASELINE_COMPONENT_TYPES,
  SCREEN_ACTION_TYPES,
  SCREEN_COMPONENT_TYPES,
  createCompactRendererRegistry,
  createGuidedRendererRegistry,
  createRendererRegistry,
  isScreenComponentType,
  isScreenVariant,
  type DocumentRenderPlan,
  type RenderedSection,
  type ScreenComponentType,
} from "@/features/onboarding/interface/renderer";
import type { ClientCapabilities, ScreenDocument } from "@/shared/contracts/types";
import { classifyExtensionSection } from "@/shared/contracts/extensions";
import {
  parseClientCapabilities,
  parseOptionalExtensionSection,
  parseScreenDocument,
} from "@/shared/contracts/validate";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);
const MANIFEST_PATH = join(FIXTURES_ROOT, "manifest.json");
const SCREEN_DOCUMENT_SCHEMA = "v1/screen-document.schema.json";

type FixtureEntry = {
  path: string;
  rootSchema: string;
  expected: "valid" | "invalid";
};

type FixtureManifest = {
  version: number;
  fixtures: FixtureEntry[];
};

const manifest = JSON.parse(readFileSync(MANIFEST_PATH, "utf8")) as FixtureManifest;

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

function readStringArray(value: unknown): string[] {
  if (!Array.isArray(value)) {
    return [];
  }
  return value.filter((item): item is string => typeof item === "string");
}

function capabilityFiles(): string[] {
  return readdirSync(join(FIXTURES_ROOT, "capabilities"))
    .filter((name) => name.endsWith(".json"))
    .map((name) => `capabilities/${name}`)
    .sort();
}

function validScreenDocumentPaths(): string[] {
  return manifest.fixtures
    .filter(
      (entry) =>
        entry.expected === "valid" && entry.rootSchema === SCREEN_DOCUMENT_SCHEMA,
    )
    .map((entry) => entry.path);
}

function parseCapabilities(relativePath: string): ClientCapabilities {
  const parsed = parseClientCapabilities(readFixture(relativePath));
  expect(parsed.ok, relativePath).toBe(true);
  if (!parsed.ok) {
    throw new Error(`expected capabilities fixture to parse: ${relativePath}`);
  }
  return parsed.value;
}

function parseDocument(relativePath: string): ScreenDocument {
  const parsed = parseScreenDocument(readFixture(relativePath));
  expect(parsed.ok, relativePath).toBe(true);
  if (!parsed.ok) {
    throw new Error(`expected screen document fixture to parse: ${relativePath}`);
  }
  return parsed.value;
}

function isVueRenderer(value: unknown): value is Component {
  return (
    typeof value === "object" &&
    value !== null &&
    ("setup" in value || "render" in value)
  );
}

function registryForSupportedComponents(
  supportedComponents: readonly string[],
): ReturnType<typeof createRendererRegistry> {
  const catalog = createCompactRendererRegistry();
  const registry = createRendererRegistry();
  for (const componentType of SCREEN_COMPONENT_TYPES) {
    if (!supportedComponents.includes(componentType)) {
      continue;
    }
    const renderer = catalog.rendererFor(componentType);
    if (renderer === undefined) {
      continue;
    }
    registry.register(componentType, renderer);
  }
  return registry;
}

function schemaSupported(
  document: ScreenDocument,
  capabilities: ClientCapabilities,
): boolean {
  const schemaVersion = document.schemaVersion;
  return (
    typeof schemaVersion === "string" &&
    readStringArray(capabilities.documentSchemaVersions).includes(schemaVersion)
  );
}

/**
 * Client-side AC-US3-001: a capability fixture either shares a schema and can
 * render declared components, or the specified safe local fallback is used.
 */
function clientOutcome(
  document: ScreenDocument,
  capabilities: ClientCapabilities,
): DocumentRenderPlan {
  if (!schemaSupported(document, capabilities)) {
    return {
      kind: "safe_local_fallback",
      reason: "document_incompatible",
      emitDiagnostic: true,
    };
  }
  return registryForSupportedComponents(
    readStringArray(capabilities.supportedComponents),
  ).resolveDocument(document);
}

function assertMutuallySupportedOrSafeFallback(
  plan: DocumentRenderPlan,
  capabilities: ClientCapabilities,
): void {
  expect(["render", "safe_local_fallback"]).toContain(plan.kind);
  if (plan.kind !== "render") {
    expect(plan.emitDiagnostic).toBe(true);
    return;
  }
  const supported = new Set(readStringArray(capabilities.supportedComponents));
  const variants = new Set(readStringArray(capabilities.supportedVariants));
  const rendered: RenderedSection[] = [
    ...plan.required,
    ...plan.optional.filter((section): section is RenderedSection => section.kind === "render"),
  ];
  expect(plan.required.length).toBeGreaterThan(0);
  for (const section of rendered) {
    expect(supported.has(section.componentType)).toBe(true);
    expect(variants.has(section.variant)).toBe(true);
    expect(isScreenComponentType(section.componentType)).toBe(true);
    expect(isScreenVariant(section.variant)).toBe(true);
    expect(isVueRenderer(section.renderer)).toBe(true);
  }
}

function mountRenderedSection(
  section: RenderedSection,
  catalog: unknown,
) {
  expect(isVueRenderer(section.renderer)).toBe(true);
  if (!isVueRenderer(section.renderer)) {
    throw new Error(`expected Vue renderer for ${section.componentType}`);
  }
  return mount(section.renderer, {
    props: {
      component: section.component,
      catalog,
    },
  });
}

function assertSemanticMount(section: RenderedSection, catalog: unknown): void {
  const wrapper = mountRenderedSection(section, catalog);
  const typed = wrapper.get("[data-component-type]");
  expect(typed.attributes("data-component-type")).toBe(section.componentType);
  expect(wrapper.find("script").exists()).toBe(false);
  for (const href of wrapper.findAll("[href]").map((node) => node.attributes("href") ?? "")) {
    expect(href.startsWith("#onboarding-control-")).toBe(true);
    expect(href).not.toMatch(/^https?:/i);
    expect(href).not.toMatch(/javascript:/i);
  }
  expect(wrapper.html()).not.toMatch(/javascript:/i);
  expect(wrapper.html()).not.toMatch(/android\.widget|uiviewcontroller/i);
  for (const button of wrapper.findAll("button")) {
    expect(button.attributes("type")).toBe("button");
    expect(button.attributes("href")).toBeUndefined();
    const actionType = button.attributes("data-action-type");
    if (actionType !== undefined) {
      expect(SCREEN_ACTION_TYPES as readonly string[]).toContain(actionType);
    }
  }
  wrapper.unmount();
}

function olderCapabilityMatrix(baseline: ClientCapabilities): ClientCapabilities {
  const older = clone(baseline);
  older.applicationVersion = "0.0.0-older";
  older.documentSchemaVersions = ["1"];
  older.supportedComponents = [
    "text_notice_fallback",
    "native_language_selector_fallback",
    "learning_language_selector_fallback",
    "target_language_selector_fallback",
    "guided_language_profile_selection_fallback",
    "profile_summary_fallback",
    "submission_fallback",
  ];
  const parsed = parseClientCapabilities(older);
  expect(parsed.ok).toBe(true);
  if (!parsed.ok) {
    throw new Error("older capability matrix must remain schema-valid");
  }
  return parsed.value;
}

function newerCapabilityMatrix(baseline: ClientCapabilities): ClientCapabilities {
  const newer = clone(baseline);
  newer.applicationVersion = "0.1.0-newer";
  newer.documentSchemaVersions = ["1", "2"];
  const components = readStringArray(newer.supportedComponents);
  if (!components.includes("language_role_selector")) {
    components.splice(1, 0, "language_role_selector");
  }
  newer.supportedComponents = components;
  const parsed = parseClientCapabilities(newer);
  expect(parsed.ok).toBe(true);
  if (!parsed.ok) {
    throw new Error("newer capability matrix must remain schema-valid");
  }
  return parsed.value;
}

function futureCapabilityMatrix(baseline: ClientCapabilities): ClientCapabilities {
  const future = clone(baseline);
  future.applicationVersion = "2.0.0-future";
  future.documentSchemaVersions = ["2"];
  const parsed = parseClientCapabilities(future);
  expect(parsed.ok).toBe(true);
  if (!parsed.ok) {
    throw new Error("future-native capability matrix must remain schema-valid");
  }
  return parsed.value;
}

describe("screen component contract (ADR-0003, AC-US3-001)", () => {
  it("registers every closed-union semantic type as a Vue renderer (T202/T203)", () => {
    const compact = createCompactRendererRegistry();
    const guided = createGuidedRendererRegistry();

    expect(GUIDED_BASELINE_COMPONENT_TYPES).not.toContain(
      COMPACT_SELECTOR_COMPONENT_TYPE,
    );
    expect(GUIDED_BASELINE_COMPONENT_TYPES).toHaveLength(
      SCREEN_COMPONENT_TYPES.length - 1,
    );

    for (const componentType of SCREEN_COMPONENT_TYPES) {
      expect(compact.isRegistered(componentType)).toBe(true);
      expect(isVueRenderer(compact.rendererFor(componentType))).toBe(true);
    }
    expect(guided.isRegistered(COMPACT_SELECTOR_COMPONENT_TYPE)).toBe(false);
    for (const componentType of GUIDED_BASELINE_COMPONENT_TYPES) {
      expect(guided.isRegistered(componentType)).toBe(true);
      expect(guided.rendererFor(componentType)).toBe(
        compact.rendererFor(componentType),
      );
    }
  });

  it("parses every capability fixture as ClientCapabilities", () => {
    const files = capabilityFiles();
    expect(files.length).toBeGreaterThan(0);
    for (const relativePath of files) {
      parseCapabilities(relativePath);
    }
  });

  it("gives every capability fixture a mutually supported document or safe local fallback (AC-US3-001)", () => {
    const documents = validScreenDocumentPaths();
    expect(documents.length).toBeGreaterThan(0);
    for (const capabilityPath of capabilityFiles()) {
      const capabilities = parseCapabilities(capabilityPath);
      for (const documentPath of documents) {
        const document = parseDocument(documentPath);
        const plan = clientOutcome(document, capabilities);
        assertMutuallySupportedOrSafeFallback(plan, capabilities);
      }
    }
  });

  it("covers older, current, newer, and future-native capability matrices", () => {
    const baseline = parseCapabilities("capabilities/baseline-v1.json");
    const older = olderCapabilityMatrix(baseline);
    const current = baseline;
    const newer = newerCapabilityMatrix(baseline);
    const future = futureCapabilityMatrix(baseline);
    const guided = parseDocument(
      "screen-document/guided-without-assignment-no-timing-anchor.json",
    );

    expect(older.applicationVersion).not.toEqual(current.applicationVersion);
    expect(readStringArray(current.documentSchemaVersions)).not.toEqual(
      readStringArray(newer.documentSchemaVersions),
    );
    expect(readStringArray(older.supportedComponents)).not.toContain(
      "role_explanation",
    );
    expect(readStringArray(current.supportedComponents)).toContain(
      "role_explanation",
    );
    expect(readStringArray(current.supportedComponents)).not.toContain(
      "language_role_selector",
    );
    expect(readStringArray(newer.supportedComponents)).toContain(
      "language_role_selector",
    );

    const olderPlan = clientOutcome(guided, older);
    expect(olderPlan.kind).toBe("render");
    if (olderPlan.kind === "render") {
      const learning = olderPlan.required.find(
        (section) => section.sectionId === "learning_language_selection",
      );
      expect(learning).toMatchObject({
        source: "fallback",
        componentType: "learning_language_selector_fallback",
        variant: "default",
      });
      expect(
        olderPlan.required.every((section) => section.source === "fallback"),
      ).toBe(true);
    }

    const currentPlan = clientOutcome(guided, current);
    expect(currentPlan.kind).toBe("render");
    if (currentPlan.kind === "render") {
      const role = currentPlan.required.find(
        (section) => section.componentType === "role_explanation",
      );
      expect(role).toMatchObject({ source: "primary" });
      const learning = currentPlan.required.find(
        (section) => section.sectionId === "learning_language_selection",
      );
      expect(learning).toMatchObject({
        source: "fallback",
        componentType: "learning_language_selector_fallback",
      });
    }

    const newerPlan = clientOutcome(guided, newer);
    expect(newerPlan.kind).toBe("render");
    if (newerPlan.kind === "render") {
      const learning = newerPlan.required.find(
        (section) => section.sectionId === "learning_language_selection",
      );
      expect(learning).toMatchObject({
        source: "primary",
        componentType: "language_role_selector",
        variant: "guided",
      });
    }

    const futurePlan = clientOutcome(guided, future);
    expect(futurePlan.kind).toBe("safe_local_fallback");
    if (futurePlan.kind === "safe_local_fallback") {
      expect(futurePlan.reason).toBe("document_incompatible");
      expect(futurePlan.emitDiagnostic).toBe(true);
    }
  });

  it("uses compact primary when the compact-capable fixture supports it", () => {
    const capabilities = parseCapabilities("capabilities/compact-capable-v1.json");
    const compactDocument = parseDocument(
      "screen-document/compact-with-guided-fallback.json",
    );
    const guidedDocument = parseDocument(
      "screen-document/guided-without-assignment-no-timing-anchor.json",
    );

    const compactPlan = clientOutcome(compactDocument, capabilities);
    expect(compactPlan.kind).toBe("render");
    if (compactPlan.kind === "render") {
      expect(compactPlan.required[0]).toMatchObject({
        source: "primary",
        componentType: COMPACT_SELECTOR_COMPONENT_TYPE,
        variant: "compact",
      });
    }

    const guidedPlan = clientOutcome(guidedDocument, capabilities);
    expect(guidedPlan.kind).toBe("safe_local_fallback");
  });

  it("downgrades compact documents to the declared guided fallback when compact is unsupported", () => {
    const capabilities = parseCapabilities(
      "capabilities/downgrade-compact-to-guided-fallback.json",
    );
    const document = parseDocument(
      "screen-document/compact-with-guided-fallback.json",
    );
    const plan = clientOutcome(document, capabilities);
    expect(plan.kind).toBe("render");
    if (plan.kind !== "render") {
      return;
    }
    expect(plan.required[0]).toMatchObject({
      source: "fallback",
      componentType: "guided_language_profile_selection_fallback",
      variant: "guided",
    });
  });

  it("mounts registered Vue components from mutually supported documents without executing forbidden content", () => {
    const compact = createCompactRendererRegistry();
    const guided = parseDocument(
      "screen-document/guided-without-assignment-no-timing-anchor.json",
    );
    const compactDocument = parseDocument(
      "screen-document/compact-with-guided-fallback.json",
    );
    const rtl = parseDocument("screen-document/rtl-locale.json");
    const withExtension = parseDocument(
      "screen-document/optional-extension-skippable.json",
    );
    const withProgress = clone(guided);
    withProgress.optionalSections = [
      readFixture("screen-document/known-optional-progress-indicator.json"),
    ];

    const guidedPlan = compact.resolveDocument(guided);
    expect(guidedPlan.kind).toBe("render");
    if (guidedPlan.kind === "render") {
      expect(
        guidedPlan.required.every((section) => section.source === "primary"),
      ).toBe(true);
      for (const section of guidedPlan.required) {
        assertSemanticMount(section, guided.catalog);
      }
    }

    const compactPlan = compact.resolveDocument(compactDocument);
    expect(compactPlan.kind).toBe("render");
    if (compactPlan.kind === "render") {
      for (const section of compactPlan.required) {
        assertSemanticMount(section, compactDocument.catalog);
      }
    }

    const rtlPlan = compact.resolveDocument(rtl);
    expect(rtlPlan.kind).toBe("render");
    if (rtlPlan.kind === "render") {
      for (const section of rtlPlan.required) {
        assertSemanticMount(section, rtl.catalog);
      }
    }

    const extensionPlan = compact.resolveDocument(withExtension);
    expect(extensionPlan.kind).toBe("render");
    if (extensionPlan.kind === "render") {
      expect(extensionPlan.optional).toEqual([]);
      for (const section of extensionPlan.required) {
        assertSemanticMount(section, withExtension.catalog);
      }
    }
    const extensions = withExtension.extensions;
    expect(Array.isArray(extensions)).toBe(true);
    if (Array.isArray(extensions)) {
      expect(extensions.length).toBeGreaterThan(0);
      const extension = extensions[0];
      expect(parseOptionalExtensionSection(extension).ok).toBe(true);
      const classified = classifyExtensionSection(extension, []);
      expect(classified.ok).toBe(true);
      if (classified.ok) {
        expect(classified.value.kind).toBe("skipped_unsupported");
      }
    }

    const progressPlan = compact.resolveDocument(withProgress);
    expect(progressPlan.kind).toBe("render");
    if (progressPlan.kind === "render") {
      const progress = progressPlan.optional.find(
        (section): section is RenderedSection =>
          section.kind === "render" &&
          section.componentType === "progress_indicator",
      );
      expect(progress).toBeDefined();
      if (progress !== undefined) {
        assertSemanticMount(progress, withProgress.catalog);
      }
    }
  });

  it("covers every registered component type in a mutually supported mount or skippable optional", () => {
    const compact = createCompactRendererRegistry();
    const guided = clone(
      parseDocument(
        "screen-document/guided-without-assignment-no-timing-anchor.json",
      ),
    );
    const compactDocument = parseDocument(
      "screen-document/compact-with-guided-fallback.json",
    );
    guided.optionalSections = [
      readFixture("screen-document/known-optional-progress-indicator.json"),
    ];

    const seen = new Set<ScreenComponentType>();
    const guidedPlan = compact.resolveDocument(guided);
    expect(guidedPlan.kind).toBe("render");
    if (guidedPlan.kind === "render") {
      const rendered = [
        ...guidedPlan.required,
        ...guidedPlan.optional.filter(
          (section): section is RenderedSection => section.kind === "render",
        ),
      ];
      for (const section of rendered) {
        assertSemanticMount(section, guided.catalog);
        seen.add(section.componentType);
      }
    }

    const compactPlan = compact.resolveDocument(compactDocument);
    expect(compactPlan.kind).toBe("render");
    if (compactPlan.kind === "render") {
      for (const section of compactPlan.required) {
        assertSemanticMount(section, compactDocument.catalog);
        seen.add(section.componentType);
      }
    }

    const fallbackOnly = registryForSupportedComponents([
      "text_notice_fallback",
      "native_language_selector_fallback",
      "learning_language_selector_fallback",
      "target_language_selector_fallback",
      "guided_language_profile_selection_fallback",
      "profile_summary_fallback",
      "submission_fallback",
    ]);
    const fallbackPlan = fallbackOnly.resolveDocument(guided);
    expect(fallbackPlan.kind).toBe("render");
    if (fallbackPlan.kind === "render") {
      for (const section of fallbackPlan.required) {
        assertSemanticMount(section, guided.catalog);
        seen.add(section.componentType);
      }
    }

    const compactFallbackPlan = fallbackOnly.resolveDocument(compactDocument);
    expect(compactFallbackPlan.kind).toBe("render");
    if (compactFallbackPlan.kind === "render") {
      expect(compactFallbackPlan.required[0]).toMatchObject({
        source: "fallback",
        componentType: "guided_language_profile_selection_fallback",
      });
      for (const section of compactFallbackPlan.required) {
        assertSemanticMount(section, compactDocument.catalog);
        seen.add(section.componentType);
      }
    }

    const validationRenderer = compact.rendererFor("validation_summary");
    expect(isVueRenderer(validationRenderer)).toBe(true);
    if (isVueRenderer(validationRenderer)) {
      const validationSection: RenderedSection = {
        kind: "render",
        sectionId: "validation",
        source: "optional",
        componentType: "validation_summary",
        variant: "default",
        renderer: validationRenderer,
        component: {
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
          ],
        },
      };
      assertSemanticMount(validationSection, undefined);
      seen.add("validation_summary");
    }

    for (const componentType of SCREEN_COMPONENT_TYPES) {
      expect(seen.has(componentType), componentType).toBe(true);
    }
  });
});
