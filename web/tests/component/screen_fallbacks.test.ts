/**
 * Component-level ScreenDocument fallback tests (T220).
 *
 * FM-SCR-002: an unsupported required section uses its declared independent
 * fallback (T197 selector fallbacks); if none exists, the client uses the
 * specified safe local fallback.
 * FM-SCR-003: forbidden actions and values are never executed.
 * AC-US3-001: a capability fixture that cannot render a primary type still
 * receives mutually supported declared fallbacks or the specified safe local
 * fallback.
 *
 * Depends on T195 (renderer registry) and T197 (selector Vue components).
 * Fallback *behavior* lives here; T219 covers the contract-level capability
 * matrix without asserting non-execution of forbidden actions.
 */
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mount } from "@vue/test-utils";
import type { Component } from "vue";
import {
  createSemanticActionDispatcher,
  dispatchSemanticAction,
  type SemanticActionHandlers,
} from "@/features/onboarding/application/action_dispatch";
import LanguageRoleSelector from "@/features/onboarding/interface/components/language_role_selector.vue";
import LearningLanguageSelectorFallback from "@/features/onboarding/interface/components/learning_language_selector_fallback.vue";
import NativeLanguageSelectorFallback from "@/features/onboarding/interface/components/native_language_selector_fallback.vue";
import TargetLanguageSelectorFallback from "@/features/onboarding/interface/components/target_language_selector_fallback.vue";
import {
  SCREEN_ACTION_TYPES,
  SCREEN_COMPONENT_TYPES,
  classifyDeclarativeAction,
  createRendererRegistry,
  findForbiddenContent,
  readScreenAllowlists,
  type DocumentRenderPlan,
  type RenderedSection,
  type ScreenAllowlistsView,
  type ScreenComponentType,
} from "@/features/onboarding/interface/renderer/registry";
import type { ClientCapabilities, ScreenDocument } from "@/shared/contracts/types";
import {
  parseClientCapabilities,
  parseScreenDocument,
} from "@/shared/contracts/validate";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

const T197_RENDERERS: {
  readonly [Type in
    | "language_role_selector"
    | "native_language_selector_fallback"
    | "learning_language_selector_fallback"
    | "target_language_selector_fallback"]: Component;
} = {
  language_role_selector: LanguageRoleSelector,
  native_language_selector_fallback: NativeLanguageSelectorFallback,
  learning_language_selector_fallback: LearningLanguageSelectorFallback,
  target_language_selector_fallback: TargetLanguageSelectorFallback,
};

const T197_FALLBACK_TYPES = [
  "native_language_selector_fallback",
  "learning_language_selector_fallback",
  "target_language_selector_fallback",
] as const satisfies readonly ScreenComponentType[];

const SELECTOR_SECTION_IDS = [
  "native_language_selection",
  "learning_language_selection",
  "target_languages_selection",
] as const;

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function stubRenderer(name: string): { readonly name: string } {
  return { name };
}

function isVueRenderer(value: unknown): value is Component {
  return (
    typeof value === "object" &&
    value !== null &&
    ("setup" in value || "render" in value)
  );
}

function capabilityFiles(): string[] {
  return readdirSync(join(FIXTURES_ROOT, "capabilities"))
    .filter((name) => name.endsWith(".json"))
    .map((name) => `capabilities/${name}`)
    .sort();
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

function guidedDocument(): Record<string, unknown> {
  return clone(parseDocument(
    "screen-document/guided-without-assignment-no-timing-anchor.json",
  ));
}

function readStringArray(value: unknown): string[] {
  if (!Array.isArray(value)) {
    return [];
  }
  return value.filter((item): item is string => typeof item === "string");
}

function allowlistsOf(document: Record<string, unknown>): ScreenAllowlistsView {
  const allowlists = readScreenAllowlists(document);
  expect(allowlists).toBeDefined();
  if (allowlists === undefined) {
    throw new Error("expected allowlists");
  }
  return allowlists;
}

function requiredSection(
  document: Record<string, unknown>,
  sectionId: string,
): Record<string, unknown> {
  const sections = document.requiredSections;
  expect(Array.isArray(sections)).toBe(true);
  if (!Array.isArray(sections)) {
    throw new Error("expected required sections");
  }
  const found = sections.find(
    (item) => isRecord(item) && item.sectionId === sectionId,
  );
  expect(found, sectionId).toBeDefined();
  if (!isRecord(found)) {
    throw new Error(`expected section ${sectionId}`);
  }
  return found;
}

function registryForSupportedComponents(
  supportedComponents: readonly string[],
): ReturnType<typeof createRendererRegistry> {
  const registry = createRendererRegistry();
  for (const componentType of SCREEN_COMPONENT_TYPES) {
    if (!supportedComponents.includes(componentType)) {
      continue;
    }
    const vue = T197_RENDERERS[componentType as keyof typeof T197_RENDERERS];
    registry.register(componentType, vue ?? stubRenderer(componentType));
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

function recordingHandlers(): {
  readonly handlers: SemanticActionHandlers;
  readonly calls: Record<string, unknown[]>;
} {
  const calls: Record<string, unknown[]> = {};
  const handlers = Object.fromEntries(
    SCREEN_ACTION_TYPES.map((actionType) => [
      actionType,
      (dispatched: unknown) => {
        const bucket = calls[actionType] ?? [];
        bucket.push(dispatched);
        calls[actionType] = bucket;
      },
    ]),
  ) as SemanticActionHandlers;
  return { handlers, calls };
}

function mountSelectorSection(section: RenderedSection, catalog: unknown) {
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

function assertUsableSelectorFallback(
  section: RenderedSection,
  catalog: unknown,
): void {
  const wrapper = mountSelectorSection(section, catalog);
  expect(wrapper.get("[data-component-type]").attributes("data-component-type")).toBe(
    section.componentType,
  );
  expect(wrapper.find("script").exists()).toBe(false);
  expect(wrapper.find("[href]").exists()).toBe(false);
  expect(wrapper.html()).not.toMatch(/javascript:/i);
  const button = wrapper.get("button");
  expect(button.attributes("type")).toBe("button");
  expect(button.attributes("href")).toBeUndefined();
  expect(button.attributes("data-action-type")).toBe("confirm_role");
  wrapper.unmount();
}

describe("screen fallbacks (AC-US3-001, FM-SCR-002/003)", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("uses T197 declared independent fallbacks when language_role_selector is unsupported (FM-SCR-002)", () => {
    const document = guidedDocument();
    const registry = registryForSupportedComponents([
      "text_notice_fallback",
      "native_language_selector_fallback",
      "learning_language_selector_fallback",
      "target_language_selector_fallback",
      "profile_summary_fallback",
      "submission_fallback",
    ]);

    const plan = registry.resolveDocument(document);
    expect(plan.kind).toBe("render");
    if (plan.kind !== "render") {
      return;
    }

    const expectedFallback: Record<string, ScreenComponentType> = {
      native_language_selection: "native_language_selector_fallback",
      learning_language_selection: "learning_language_selector_fallback",
      target_languages_selection: "target_language_selector_fallback",
    };
    for (const [sectionId, componentType] of Object.entries(expectedFallback)) {
      const section = plan.required.find((item) => item.sectionId === sectionId);
      expect(section).toMatchObject({
        kind: "render",
        source: "fallback",
        componentType,
        variant: "default",
      });
      expect(section?.renderer).toBe(
        T197_RENDERERS[componentType as keyof typeof T197_RENDERERS],
      );
      if (section !== undefined) {
        assertUsableSelectorFallback(section, document.catalog);
      }
    }
  });

  it("uses the specified safe local fallback when a required section has no independent fallback (FM-SCR-002)", () => {
    const document = guidedDocument();
    const evalSpy = vi.spyOn(globalThis, "eval");
    const registry = createRendererRegistry();
    registry.register(
      "native_language_selector_fallback",
      NativeLanguageSelectorFallback,
    );

    const plan = registry.resolveDocument(document);
    expect(plan).toEqual({
      kind: "safe_local_fallback",
      reason: "unsupported_required_component",
      failedSectionId: "role_explanation",
      emitDiagnostic: true,
    });
    expect(evalSpy).not.toHaveBeenCalled();
  });

  it("gives every capability fixture a mutually supported render plan or specified safe local fallback (AC-US3-001)", () => {
    const document = parseDocument(
      "screen-document/guided-without-assignment-no-timing-anchor.json",
    );
    const files = capabilityFiles();
    expect(files.length).toBeGreaterThan(0);
    for (const capabilityPath of files) {
      const capabilities = parseCapabilities(capabilityPath);
      const plan = clientOutcome(document, capabilities);
      expect(["render", "safe_local_fallback"]).toContain(plan.kind);
      if (plan.kind === "safe_local_fallback") {
        expect(plan.emitDiagnostic).toBe(true);
        continue;
      }
      expect(plan.required.length).toBeGreaterThan(0);
      const supported = new Set(readStringArray(capabilities.supportedComponents));
      for (const section of plan.required) {
        expect(supported.has(section.componentType)).toBe(true);
      }
    }
  });

  it("uses declared T197 fallbacks for the learning-fallback-only capability fixture (AC-US3-001, FM-SCR-002)", async () => {
    const capabilities = parseCapabilities(
      "capabilities/learning-fallback-only-v1.json",
    );
    const document = parseDocument(
      "screen-document/guided-without-assignment-no-timing-anchor.json",
    );
    const plan = clientOutcome(document, capabilities);
    expect(plan.kind).toBe("render");
    if (plan.kind !== "render") {
      return;
    }
    expect(plan.required.every((section) => section.source === "fallback")).toBe(
      true,
    );

    const learning = plan.required.find(
      (section) => section.sectionId === "learning_language_selection",
    );
    expect(learning).toMatchObject({
      source: "fallback",
      componentType: "learning_language_selector_fallback",
      variant: "default",
    });
    expect(isVueRenderer(learning?.renderer)).toBe(true);
    if (learning === undefined) {
      return;
    }

    const wrapper = mountSelectorSection(learning, document.catalog);
    expect(wrapper.find(".language-role-selector").exists()).toBe(false);
    await wrapper.get('[data-option-id="de"] input').setValue(true);
    await wrapper.get("button").trigger("click");
    expect(wrapper.emitted("confirmRole")?.[0]?.[0]).toMatchObject({
      role: "learning",
      selectedOptionIds: ["de"],
    });

    const allowlists = allowlistsOf(document);
    const { handlers, calls } = recordingHandlers();
    const runScript = vi.fn();
    const result = dispatchSemanticAction(
      wrapper.emitted("confirmRole")?.[0]?.[0],
      allowlists,
      { ...handlers, run_script: runScript } as SemanticActionHandlers,
    );
    expect(result).toMatchObject({
      kind: "dispatched",
      actionType: "confirm_role",
    });
    expect(calls.confirm_role).toHaveLength(1);
    expect(calls.submit_language_profile).toBeUndefined();
    expect(runScript).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it("uses the specified safe local fallback for a future-native capability fixture (AC-US3-001)", () => {
    const baseline = parseCapabilities("capabilities/baseline-v1.json");
    const future = clone(baseline);
    future.applicationVersion = "2.0.0-future";
    future.documentSchemaVersions = ["2"];
    const parsed = parseClientCapabilities(future);
    expect(parsed.ok).toBe(true);
    if (!parsed.ok) {
      throw new Error("future-native capability matrix must remain schema-valid");
    }
    const document = parseDocument(
      "screen-document/guided-without-assignment-no-timing-anchor.json",
    );
    const plan = clientOutcome(document, parsed.value);
    expect(plan).toEqual({
      kind: "safe_local_fallback",
      reason: "document_incompatible",
      emitDiagnostic: true,
    });
  });

  it("does not execute a forbidden primary action and uses the declared T197 fallback instead (FM-SCR-002/003)", async () => {
    const document = guidedDocument();
    const learning = requiredSection(document, "learning_language_selection");
    const primary = learning.primary;
    expect(isRecord(primary) && isRecord(primary.confirmAction)).toBe(true);
    if (!isRecord(primary) || !isRecord(primary.confirmAction)) {
      return;
    }
    primary.confirmAction.actionType = "run_script";
    primary.confirmAction.script = "alert(1)";

    const evalSpy = vi.spyOn(globalThis, "eval");
    const registry = registryForSupportedComponents([
      "text_notice_fallback",
      ...T197_FALLBACK_TYPES,
      "profile_summary_fallback",
      "submission_fallback",
    ]);
    const plan = registry.resolveDocument(document);
    expect(plan.kind).toBe("safe_local_fallback");
    if (plan.kind === "safe_local_fallback") {
      expect(plan.emitDiagnostic).toBe(true);
    }
    expect(evalSpy).not.toHaveBeenCalled();

    delete primary.confirmAction.script;
    const planWithoutForbiddenKey = registry.resolveDocument(document);
    expect(planWithoutForbiddenKey.kind).toBe("render");
    if (planWithoutForbiddenKey.kind !== "render") {
      return;
    }
    const fallback = planWithoutForbiddenKey.required.find(
      (section) => section.sectionId === "learning_language_selection",
    );
    expect(fallback).toMatchObject({
      source: "fallback",
      componentType: "learning_language_selector_fallback",
    });
    if (fallback === undefined) {
      return;
    }
    const wrapper = mountSelectorSection(fallback, document.catalog);
    await wrapper.get('[data-option-id="de"] input').setValue(true);
    await wrapper.get("button").trigger("click");
    const forbiddenHandler = vi.fn();
    const { handlers, calls } = recordingHandlers();
    const result = dispatchSemanticAction(
      wrapper.emitted("confirmRole")?.[0]?.[0],
      allowlistsOf(document),
      {
        ...handlers,
        run_script: forbiddenHandler,
        navigate_url: forbiddenHandler,
      } as SemanticActionHandlers,
    );
    expect(result.kind).toBe("dispatched");
    expect(calls.confirm_role).toHaveLength(1);
    expect(forbiddenHandler).not.toHaveBeenCalled();
    expect(evalSpy).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it("does not execute forbidden actions when both primary and declared fallback are incompatible (FM-SCR-003)", () => {
    const document = guidedDocument();
    const evalSpy = vi.spyOn(globalThis, "eval");
    for (const sectionId of SELECTOR_SECTION_IDS) {
      const section = requiredSection(document, sectionId);
      for (const source of ["primary", "fallback"] as const) {
        const component = section[source];
        expect(isRecord(component) && isRecord(component.confirmAction)).toBe(
          true,
        );
        if (!isRecord(component) || !isRecord(component.confirmAction)) {
          continue;
        }
        component.confirmAction.actionType = "navigate_url";
        component.confirmAction.href = "https://evil.example/navigate";
      }
    }

    expect(findForbiddenContent(document.requiredSections)).toBe(true);
    const registry = registryForSupportedComponents(SCREEN_COMPONENT_TYPES);
    const plan = registry.resolveDocument(document);
    expect(plan.kind).toBe("safe_local_fallback");
    if (plan.kind === "safe_local_fallback") {
      expect(plan.reason).toBe("document_incompatible");
      expect(plan.emitDiagnostic).toBe(true);
    }

    const allowlists = allowlistsOf(document);
    const forbiddenHandler = vi.fn();
    const { handlers, calls } = recordingHandlers();
    const dispatcher = createSemanticActionDispatcher({
      ...handlers,
      navigate_url: forbiddenHandler,
      run_script: forbiddenHandler,
    } as SemanticActionHandlers);
    const rejected = dispatcher.dispatch(
      { actionType: "navigate_url", actionId: "go", href: "https://evil.example" },
      allowlists,
    );
    expect(rejected).toEqual({
      kind: "rejected",
      reason: "forbidden",
      actionType: "navigate_url",
      emitDiagnostic: true,
    });
    expect(forbiddenHandler).not.toHaveBeenCalled();
    expect(calls.submit_language_profile).toBeUndefined();
    expect(evalSpy).not.toHaveBeenCalled();
    expect(classifyDeclarativeAction({ actionType: "run_script" }, allowlists).kind).toBe(
      "forbidden",
    );
  });

  it("does not render or emit a forbidden confirm action from a mounted T197 fallback (FM-SCR-003)", async () => {
    const document = guidedDocument();
    const learning = requiredSection(document, "learning_language_selection");
    const fallback = clone(learning.fallback);
    expect(isRecord(fallback) && isRecord(fallback.confirmAction)).toBe(true);
    if (!isRecord(fallback) || !isRecord(fallback.confirmAction)) {
      return;
    }
    fallback.confirmAction.actionType = "run_command";
    fallback.confirmAction.command = "window.close()";

    const evalSpy = vi.spyOn(globalThis, "eval");
    const wrapper = mount(LearningLanguageSelectorFallback, {
      props: { component: fallback, catalog: document.catalog },
    });
    expect(wrapper.find(".learning-language-selector-fallback").exists()).toBe(
      false,
    );
    expect(wrapper.find("button").exists()).toBe(false);
    expect(wrapper.emitted("confirmRole")).toBeUndefined();
    expect(evalSpy).not.toHaveBeenCalled();

    const allowlists = allowlistsOf(document);
    const { handlers, calls } = recordingHandlers();
    const commandHandler = vi.fn();
    const result = dispatchSemanticAction(
      fallback.confirmAction,
      allowlists,
      { ...handlers, run_command: commandHandler } as SemanticActionHandlers,
    );
    expect(result.kind).toBe("rejected");
    if (result.kind === "rejected") {
      expect(result.reason).toBe("forbidden");
      expect(result.emitDiagnostic).toBe(true);
    }
    expect(commandHandler).not.toHaveBeenCalled();
    expect(calls.confirm_role).toBeUndefined();
    expect(evalSpy).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it("does not execute unknown, non-allowlisted, or extra handler keys after a declared fallback is mounted (FM-SCR-003)", async () => {
    const document = guidedDocument();
    const registry = registryForSupportedComponents([
      "text_notice_fallback",
      ...T197_FALLBACK_TYPES,
      "profile_summary_fallback",
      "submission_fallback",
    ]);
    const plan = registry.resolveDocument(document);
    expect(plan.kind).toBe("render");
    if (plan.kind !== "render") {
      return;
    }
    const native = plan.required.find(
      (section) => section.sectionId === "native_language_selection",
    );
    expect(native?.componentType).toBe("native_language_selector_fallback");
    if (native === undefined) {
      return;
    }

    const wrapper = mountSelectorSection(native, document.catalog);
    await wrapper.get('[data-option-id="es"] input').setValue(true);
    await wrapper.get("button").trigger("click");

    const allowlists = allowlistsOf(document);
    const advance = vi.fn();
    const forbiddenHandler = vi.fn();
    const handlers = {
      advance,
      navigate_url: forbiddenHandler,
      run_script: forbiddenHandler,
      run_command: forbiddenHandler,
    } as SemanticActionHandlers;

    expect(
      dispatchSemanticAction(
        { actionType: "navigate_url", actionId: "go", href: "https://evil.example" },
        allowlists,
        handlers,
      ).kind,
    ).toBe("rejected");
    expect(
      dispatchSemanticAction(
        { actionType: "run_script", actionId: "x", script: "alert(1)" },
        allowlists,
        handlers,
      ).kind,
    ).toBe("rejected");

    const narrowed: ScreenAllowlistsView = {
      ...allowlists,
      actions: new Set(["go_back"]),
    };
    expect(
      dispatchSemanticAction(
        wrapper.emitted("confirmRole")?.[0]?.[0],
        narrowed,
        handlers,
      ),
    ).toEqual({
      kind: "rejected",
      reason: "forbidden",
      actionType: "confirm_role",
      emitDiagnostic: true,
    });

    expect(advance).not.toHaveBeenCalled();
    expect(forbiddenHandler).not.toHaveBeenCalled();
    expect(SCREEN_ACTION_TYPES).not.toContain("navigate_url");
    wrapper.unmount();
  });
});
