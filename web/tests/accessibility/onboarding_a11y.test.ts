/**
 * Automated WCAG 2.2 AA checks for guided, compact, and fallback onboarding
 * (T239, FR-A11Y-001, AC-US5-001/002, RISK-015).
 *
 * axe-core covers applicable WCAG 2.2 AA rules on the composed Vue application.
 * Keyboard completion and trap-freedom use T237 tab-order helpers. Control
 * name/role/state/required/error association is asserted from the rendered
 * tree. Manual screen-reader matrix evidence remains T245.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import axe from "axe-core";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import App from "@/App.vue";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import { parseProfileMutationRequest } from "@/shared/contracts/validate";
import { createOnboardingController } from "@/features/onboarding/application/onboarding_controller";
import { createOnboardingEventClient } from "@/features/onboarding/application/events";
import { createOperationIdLifecycle } from "@/features/onboarding/application/operation_id";
import {
  SCREEN_RESOLVE_PATH,
  createScreenResolveClient,
} from "@/features/onboarding/application/resolve_screen";
import { createSubmitProfileMutation } from "@/features/onboarding/application/submit_profile_mutation";
import { LANGUAGE_PROFILE_MUTATIONS_PATH } from "@/features/onboarding/infrastructure/profile_api";
import { createLanguageProfileForm } from "@/features/onboarding/domain/language_profile_form";
import { createGuidedRendererRegistry } from "@/features/onboarding/interface/renderer";
import {
  eligiblePolicyState,
  isAccountPolicySyncRequest,
} from "../account/policy_test_support";
import {
  AT_LEAST_ONE_TARGET_INSTRUCTION_FALLBACK,
  atLeastOneSelectionInstructionId,
  nextTabTarget,
  shouldPreventTabKey,
  tabbableElements,
} from "@/features/onboarding/interface/focus";

const APPLICATION_ORIGIN = "https://app.example.test";
const ONBOARDING_EVENTS_PATH = "/api/v1/onboarding/events";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

const WCAG_22_AA_TAGS = [
  "wcag2a",
  "wcag2aa",
  "wcag21a",
  "wcag21aa",
  "wcag22aa",
] as const;

/**
 * Layout-dependent axe rules are incomplete in jsdom (no real box model or
 * canvas). They are not disabled as product exceptions; browser evidence
 * remains T242/T245. Applicable non-layout WCAG 2.2 AA rules still fail the
 * suite when they report violations.
 */
const JSDOM_INCOMPLETE_RULES = ["color-contrast", "target-size"] as const;

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function cloneRecord(value: unknown): Record<string, unknown> {
  return JSON.parse(JSON.stringify(value)) as Record<string, unknown>;
}

function operationIdFromInit(init: RequestInit | undefined): string | undefined {
  if (init === undefined || init.body === undefined) {
    return undefined;
  }
  const parsed = JSON.parse(String(init.body)) as Record<string, unknown>;
  return typeof parsed.operationId === "string" ? parsed.operationId : undefined;
}

function documentForResolve(
  base: Record<string, unknown>,
  init: RequestInit | undefined,
): Record<string, unknown> {
  const clone = cloneRecord(base);
  const operationId = operationIdFromInit(init);
  if (operationId !== undefined) {
    clone.operationId = operationId;
  }
  return clone;
}

function firstSaveDocument(): Record<string, unknown> {
  const document = cloneRecord(
    readFixture("screen-document/guided-without-assignment-no-timing-anchor.json"),
  );
  delete document.currentProfile;
  return document;
}

function compactAssignedDocument(): Record<string, unknown> {
  const document = cloneRecord(
    readFixture("screen-document/compact-with-guided-fallback.json"),
  );
  delete document.currentProfile;
  return document;
}

function fetchForDocument(
  document: Record<string, unknown>,
): ReturnType<typeof vi.fn<typeof fetch>> {
  const accepted = readFixture("mutations/accepted.json");
  return vi.fn<typeof fetch>(async (input, init) => {
    if (isAccountPolicySyncRequest(input)) {
      return jsonResponse(eligiblePolicyState());
    }
    const url = input instanceof URL ? input : new URL(String(input));
    if (url.pathname === SCREEN_RESOLVE_PATH) {
      return jsonResponse(documentForResolve(document, init));
    }
    if (url.pathname === ONBOARDING_EVENTS_PATH) {
      const posted = JSON.parse(String(init?.body)) as Record<string, unknown>;
      if (posted.eventType === "experiment_variant_rendered") {
        return jsonResponse(readFixture("ingestion/counted.json"));
      }
      return jsonResponse(readFixture("ingestion/recorded.json"));
    }
    return jsonResponse(accepted);
  });
}

function mountApp(
  fetchImpl: typeof fetch,
  extras: {
    readonly controller?: ReturnType<typeof createOnboardingController>;
  } = {},
) {
  const attachTo = document.createElement("div");
  document.body.append(attachTo);
  return mount(App, {
    attachTo,
    props: {
      ...(extras.controller === undefined
        ? {}
        : { controller: extras.controller }),
      authTokenProvider: new FakeAuthTokenProvider({
        kind: "valid",
        token: FAKE_AUTH_TOKEN,
      }),
      fetch: fetchImpl,
      origin: APPLICATION_ORIGIN,
    },
  });
}

function createGuidedFallbackController(fetchImpl: typeof fetch) {
  const api = new AuthenticatedApiClient({
    auth: new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    }),
    fetch: fetchImpl,
    origin: APPLICATION_ORIGIN,
  });
  const operationIds = createOperationIdLifecycle();
  return createOnboardingController({
    resolve: createScreenResolveClient(api),
    submit: createSubmitProfileMutation(api, operationIds),
    operationIds,
    form: createLanguageProfileForm(),
    registry: createGuidedRendererRegistry(),
    events: createOnboardingEventClient(api),
    eventApi: api,
    applicationVersion: "0.1.0",
  });
}

async function waitForPhase(
  wrapper: ReturnType<typeof mount>,
  phase: string,
): Promise<void> {
  await vi.waitFor(() => {
    expect(wrapper.get(".onboarding-view").attributes("data-phase")).toBe(phase);
  });
}

async function waitForRequiredType(
  wrapper: ReturnType<typeof mount>,
  componentType: string,
): Promise<void> {
  await vi.waitFor(() => {
    expect(
      wrapper.get(".onboarding-view__required").attributes("data-component-type"),
    ).toBe(componentType);
  });
}

function asHtmlElement(value: unknown): HTMLElement {
  expect(value).toBeInstanceOf(HTMLElement);
  if (!(value instanceof HTMLElement)) {
    throw new Error("expected HTMLElement");
  }
  return value;
}

function accessibleName(element: HTMLElement): string {
  const labelledBy = element.getAttribute("aria-labelledby");
  if (labelledBy !== null && labelledBy.length > 0) {
    const fromIds = labelledBy
      .split(/\s+/)
      .map((id) => document.getElementById(id)?.textContent?.trim() ?? "")
      .join(" ")
      .trim();
    if (fromIds.length > 0) {
      return fromIds;
    }
  }
  const ariaLabel = element.getAttribute("aria-label");
  if (ariaLabel !== null && ariaLabel.trim().length > 0) {
    return ariaLabel.trim();
  }
  const wrappingLabel = element.closest("label");
  if (wrappingLabel !== null) {
    return wrappingLabel.textContent?.trim() ?? "";
  }
  if (element instanceof HTMLInputElement && element.labels !== null) {
    return Array.from(element.labels)
      .map((label) => label.textContent?.trim() ?? "")
      .join(" ")
      .trim();
  }
  return element.textContent?.trim() ?? "";
}

function implicitRole(element: HTMLElement): string {
  const explicit = element.getAttribute("role");
  if (explicit !== null && explicit.length > 0) {
    return explicit;
  }
  const tag = element.tagName;
  if (tag === "BUTTON") {
    return "button";
  }
  if (tag === "A" && element.hasAttribute("href")) {
    return "link";
  }
  if (element instanceof HTMLInputElement) {
    if (element.type === "radio") {
      return "radio";
    }
    if (element.type === "checkbox") {
      return "checkbox";
    }
    return "textbox";
  }
  if (tag === "H1" || tag === "H2" || tag === "H3") {
    return "heading";
  }
  return tag.toLowerCase();
}

function assertNoKeyboardTrap(root: HTMLElement): HTMLElement[] {
  const stops = tabbableElements(root);
  expect(stops.length).toBeGreaterThan(0);
  expect(
    shouldPreventTabKey(
      new KeyboardEvent("keydown", { key: "Tab", bubbles: true }),
    ),
  ).toBe(false);
  expect(nextTabTarget(root, stops[0] ?? null, true)).toBeNull();
  expect(nextTabTarget(root, stops[stops.length - 1] ?? null, false)).toBeNull();
  for (let index = 0; index < stops.length - 1; index += 1) {
    expect(nextTabTarget(root, stops[index] ?? null, false)).toBe(
      stops[index + 1],
    );
  }
  return stops;
}

async function activateWithKeyboard(element: HTMLElement): Promise<void> {
  element.focus();
  expect(document.activeElement).toBe(element);
  const key =
    element instanceof HTMLInputElement &&
    (element.type === "radio" || element.type === "checkbox")
      ? " "
      : "Enter";
  element.dispatchEvent(
    new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }),
  );
  element.click();
  await flushPromises();
}

function mutationBodies(
  fetchImpl: ReturnType<typeof vi.fn<typeof fetch>>,
): Record<string, unknown>[] {
  return fetchImpl.mock.calls
    .filter((call) => {
      const input = call[0];
      return (
        input instanceof URL && input.pathname === LANGUAGE_PROFILE_MUTATIONS_PATH
      );
    })
    .map((call) => JSON.parse(String(call[1]?.body)) as Record<string, unknown>);
}

async function expectWcag22Aa(root: HTMLElement): Promise<void> {
  const results = await axe.run(root, {
    runOnly: {
      type: "tag",
      values: [...WCAG_22_AA_TAGS],
    },
    rules: Object.fromEntries(
      JSDOM_INCOMPLETE_RULES.map((id) => [id, { enabled: false }]),
    ),
  });
  const details = results.violations.map((violation) => ({
    id: violation.id,
    impact: violation.impact,
    help: violation.help,
    nodes: violation.nodes.map((node) => ({
      target: node.target,
      failureSummary: node.failureSummary,
    })),
  }));
  expect(details, JSON.stringify(details, null, 2)).toEqual([]);
}

function targetCheckboxes(control: HTMLElement): HTMLInputElement[] {
  return Array.from(control.querySelectorAll('input[type="checkbox"]')).filter(
    (node): node is HTMLInputElement => node instanceof HTMLInputElement,
  );
}

function assertOptionsAreNotIndividuallyRequired(control: HTMLElement): void {
  expect(
    control.querySelectorAll('input[aria-required="true"], input[required]')
      .length,
  ).toBe(0);
  for (const checkbox of targetCheckboxes(control)) {
    expect(checkbox.getAttribute("aria-required")).toBeNull();
    expect(checkbox.required).toBe(false);
  }
}

function assertNamedRequiredRadiogroup(control: HTMLElement): void {
  expect(accessibleName(control).length).toBeGreaterThan(0);
  expect(implicitRole(control)).toBe("radiogroup");
  expect(control.getAttribute("aria-required")).toBe("true");
  assertOptionsAreNotIndividuallyRequired(control);
}

function assertAtLeastOneTargetGroup(control: HTMLElement): void {
  expect(accessibleName(control).length).toBeGreaterThan(0);
  expect(implicitRole(control)).toBe("group");
  expect(control.getAttribute("aria-required")).toBeNull();
  expect(targetCheckboxes(control).length).toBeGreaterThan(1);
  assertOptionsAreNotIndividuallyRequired(control);
  const instructionId = atLeastOneSelectionInstructionId(control.id);
  expect(control.getAttribute("aria-describedby") ?? "").toContain(
    instructionId,
  );
  const instruction = document.getElementById(instructionId);
  expect(instruction).not.toBeNull();
  expect(instruction?.textContent?.trim()).toBe(
    AT_LEAST_ONE_TARGET_INSTRUCTION_FALLBACK,
  );
}

function assertSingleTargetSatisfiesAtLeastOneRequirement(
  control: HTMLElement,
): void {
  const checkboxes = targetCheckboxes(control);
  expect(checkboxes.length).toBeGreaterThan(1);
  expect(checkboxes.filter((box) => box.checked).length).toBe(1);
  expect(control.getAttribute("aria-invalid")).toBeNull();
  assertOptionsAreNotIndividuallyRequired(control);
  expect(control.getAttribute("aria-describedby")).toBe(
    atLeastOneSelectionInstructionId(control.id),
  );
}

describe("onboarding WCAG 2.2 AA automated checks (T239)", () => {
  afterEach(() => {
    document.body.replaceChildren();
    vi.restoreAllMocks();
  });

  it("completes the guided flow by keyboard with WCAG 2.2 AA and no trap (FR-A11Y-001, AC-US5-001)", async () => {
    const fetchImpl = fetchForDocument(firstSaveDocument());
    const wrapper = mountApp(fetchImpl);
    await waitForPhase(wrapper, "editing");
    await flushPromises();

    const appRoot = asHtmlElement(wrapper.get(".app").element);
    const viewRoot = asHtmlElement(wrapper.get(".onboarding-view").element);

    await waitForRequiredType(wrapper, "role_explanation");
    await expectWcag22Aa(appRoot);
    assertNoKeyboardTrap(viewRoot);
    await activateWithKeyboard(
      asHtmlElement(wrapper.get('[data-action-type="advance"]').element),
    );

    await waitForRequiredType(wrapper, "language_role_selector");
    expect(wrapper.get(".language-role-selector").attributes("data-role")).toBe(
      "native",
    );
    await expectWcag22Aa(appRoot);
    assertNoKeyboardTrap(viewRoot);
    const nativeGroup = asHtmlElement(
      wrapper.get("#onboarding-control-nativeLanguage").element,
    );
    assertNamedRequiredRadiogroup(nativeGroup);
    await activateWithKeyboard(
      asHtmlElement(wrapper.get('[data-option-id="en"] input').element),
    );
    await activateWithKeyboard(
      asHtmlElement(wrapper.get('[data-action-type="confirm_role"]').element),
    );

    await waitForRequiredType(wrapper, "language_role_selector");
    expect(wrapper.get(".language-role-selector").attributes("data-role")).toBe(
      "learning",
    );
    await expectWcag22Aa(appRoot);
    await activateWithKeyboard(
      asHtmlElement(wrapper.get('[data-option-id="es"] input').element),
    );
    await activateWithKeyboard(
      asHtmlElement(wrapper.get('[data-action-type="confirm_role"]').element),
    );

    await waitForRequiredType(wrapper, "language_role_selector");
    expect(wrapper.get(".language-role-selector").attributes("data-role")).toBe(
      "target",
    );
    await expectWcag22Aa(appRoot);
    const targetGroup = asHtmlElement(
      wrapper.get("#onboarding-control-targetLanguages").element,
    );
    assertAtLeastOneTargetGroup(targetGroup);
    await activateWithKeyboard(
      asHtmlElement(wrapper.get('[data-option-id="de"] input').element),
    );
    assertSingleTargetSatisfiesAtLeastOneRequirement(targetGroup);
    await activateWithKeyboard(
      asHtmlElement(wrapper.get('[data-action-type="confirm_role"]').element),
    );

    await waitForRequiredType(wrapper, "language_profile_confirmation");
    await expectWcag22Aa(appRoot);
    assertNoKeyboardTrap(viewRoot);
    await activateWithKeyboard(
      asHtmlElement(wrapper.get('[data-action-type="advance"]').element),
    );

    await waitForRequiredType(wrapper, "language_profile_submission");
    await expectWcag22Aa(appRoot);
    await activateWithKeyboard(
      asHtmlElement(
        wrapper.get('[data-action-type="submit_language_profile"]').element,
      ),
    );
    await waitForPhase(wrapper, "completed");
    expect(wrapper.get(".onboarding-view__status").text()).toBe(
      "Language profile saved.",
    );
    await expectWcag22Aa(appRoot);
    wrapper.unmount();
  });

  it("completes compact by keyboard, associates errors, and meets WCAG 2.2 AA (FR-A11Y-001, AC-US5-001/002)", async () => {
    const fetchImpl = fetchForDocument(compactAssignedDocument());
    const wrapper = mountApp(fetchImpl);
    await waitForPhase(wrapper, "editing");
    await flushPromises();
    await waitForRequiredType(wrapper, "compact_language_profile_selector");

    const appRoot = asHtmlElement(wrapper.get(".app").element);
    const viewRoot = asHtmlElement(wrapper.get(".onboarding-view").element);
    await expectWcag22Aa(appRoot);
    assertNoKeyboardTrap(viewRoot);

    const nativeGroup = asHtmlElement(
      wrapper.get("#onboarding-control-nativeLanguage").element,
    );
    const learningGroup = asHtmlElement(
      wrapper.get("#onboarding-control-learningLanguage").element,
    );
    const targetGroup = asHtmlElement(
      wrapper.get("#onboarding-control-targetLanguages").element,
    );
    assertNamedRequiredRadiogroup(nativeGroup);
    assertNamedRequiredRadiogroup(learningGroup);
    assertAtLeastOneTargetGroup(targetGroup);

    await activateWithKeyboard(
      asHtmlElement(wrapper.get('[data-action-type="advance"]').element),
    );
    const errors = wrapper.get(".compact-language-profile-selector__errors");
    expect(errors.attributes("role")).toBe("alert");
    expect(document.activeElement).toBe(errors.element);
    expect(nativeGroup.getAttribute("aria-invalid")).toBe("true");
    expect(nativeGroup.getAttribute("aria-describedby")).toContain(
      "compact_profile_primary-nativeLanguage-error",
    );
    expect(targetGroup.getAttribute("aria-invalid")).toBe("true");
    expect(targetGroup.getAttribute("aria-describedby") ?? "").toContain(
      atLeastOneSelectionInstructionId("onboarding-control-targetLanguages"),
    );
    expect(targetGroup.getAttribute("aria-describedby") ?? "").toContain(
      "compact_profile_primary-targetLanguages-error",
    );
    assertOptionsAreNotIndividuallyRequired(targetGroup);
    expect(
      wrapper.get('[data-issue-code="native_language_required"] a').attributes(
        "href",
      ),
    ).toBe("#onboarding-control-nativeLanguage");
    await expectWcag22Aa(appRoot);

    await activateWithKeyboard(
      asHtmlElement(
        wrapper.get(
          '.compact-language-profile-selector__native [data-option-id="en"] input',
        ).element,
      ),
    );
    await activateWithKeyboard(
      asHtmlElement(
        wrapper.get(
          '.compact-language-profile-selector__learning [data-option-id="de"] input',
        ).element,
      ),
    );
    await activateWithKeyboard(
      asHtmlElement(
        wrapper.get(
          '.compact-language-profile-selector__targets [data-option-id="es"] input',
        ).element,
      ),
    );
    expect(nativeGroup.getAttribute("aria-invalid")).toBeNull();
    assertSingleTargetSatisfiesAtLeastOneRequirement(targetGroup);
    await activateWithKeyboard(
      asHtmlElement(wrapper.get('[data-action-type="advance"]').element),
    );

    await waitForRequiredType(wrapper, "language_profile_confirmation");
    await expectWcag22Aa(appRoot);
    await activateWithKeyboard(
      asHtmlElement(wrapper.get('[data-action-type="advance"]').element),
    );
    await waitForRequiredType(wrapper, "language_profile_submission");
    await activateWithKeyboard(
      asHtmlElement(
        wrapper.get('[data-action-type="submit_language_profile"]').element,
      ),
    );
    await waitForPhase(wrapper, "completed");

    const mutations = mutationBodies(fetchImpl);
    expect(mutations).toHaveLength(1);
    expect(parseProfileMutationRequest(mutations[0]).ok).toBe(true);
    expect(mutations[0]).toMatchObject({
      nativeLanguageOptionId: "en",
      learningLanguageOptionId: "de",
      targetLanguageOptionIds: ["es"],
    });
    wrapper.unmount();
  });

  it("meets WCAG 2.2 AA and keyboard completion for guided selection fallback (FR-A11Y-001, AC-US5-001)", async () => {
    const fetchImpl = fetchForDocument(compactAssignedDocument());
    const controller = createGuidedFallbackController(fetchImpl);
    const wrapper = mountApp(fetchImpl, { controller });
    await waitForPhase(wrapper, "editing");
    await flushPromises();
    await waitForRequiredType(
      wrapper,
      "guided_language_profile_selection_fallback",
    );

    const appRoot = asHtmlElement(wrapper.get(".app").element);
    const viewRoot = asHtmlElement(wrapper.get(".onboarding-view").element);
    await expectWcag22Aa(appRoot);
    assertNoKeyboardTrap(viewRoot);

    const nativeGroup = asHtmlElement(
      wrapper.get("#onboarding-control-nativeLanguage").element,
    );
    const targetGroup = asHtmlElement(
      wrapper.get("#onboarding-control-targetLanguages").element,
    );
    assertNamedRequiredRadiogroup(nativeGroup);
    assertAtLeastOneTargetGroup(targetGroup);
    expect(
      wrapper.get(".native-language-selector-fallback").attributes(
        "data-component-type",
      ),
    ).toBe("native_language_selector_fallback");
    expect(
      wrapper.get(".learning-language-selector-fallback").attributes(
        "data-component-type",
      ),
    ).toBe("learning_language_selector_fallback");
    expect(
      wrapper.get(".target-language-selector-fallback").attributes(
        "data-component-type",
      ),
    ).toBe("target_language_selector_fallback");

    await activateWithKeyboard(
      asHtmlElement(
        wrapper.get(
          '.guided-language-profile-selection-fallback__native [data-option-id="en"] input',
        ).element,
      ),
    );
    await activateWithKeyboard(
      asHtmlElement(
        wrapper
          .get(".guided-language-profile-selection-fallback__native")
          .get('[data-action-type="confirm_role"]').element,
      ),
    );
    await waitForRequiredType(
      wrapper,
      "guided_language_profile_selection_fallback",
    );
    await expectWcag22Aa(appRoot);
    assertNoKeyboardTrap(viewRoot);

    await activateWithKeyboard(
      asHtmlElement(
        wrapper.get(
          '.guided-language-profile-selection-fallback__learning [data-option-id="de"] input',
        ).element,
      ),
    );
    await activateWithKeyboard(
      asHtmlElement(
        wrapper
          .get(".guided-language-profile-selection-fallback__learning")
          .get('[data-action-type="confirm_role"]').element,
      ),
    );
    await waitForRequiredType(
      wrapper,
      "guided_language_profile_selection_fallback",
    );
    await expectWcag22Aa(appRoot);
    assertNoKeyboardTrap(viewRoot);

    await activateWithKeyboard(
      asHtmlElement(
        wrapper.get(
          '.guided-language-profile-selection-fallback__target [data-option-id="es"] input',
        ).element,
      ),
    );
    assertSingleTargetSatisfiesAtLeastOneRequirement(targetGroup);
    await activateWithKeyboard(
      asHtmlElement(
        wrapper
          .get(".guided-language-profile-selection-fallback__target")
          .get('[data-action-type="confirm_role"]').element,
      ),
    );

    await waitForRequiredType(wrapper, "language_profile_confirmation");
    await expectWcag22Aa(appRoot);
    assertNoKeyboardTrap(viewRoot);
    await activateWithKeyboard(
      asHtmlElement(wrapper.get('[data-action-type="advance"]').element),
    );

    await waitForRequiredType(wrapper, "language_profile_submission");
    await expectWcag22Aa(appRoot);
    assertNoKeyboardTrap(viewRoot);
    await activateWithKeyboard(
      asHtmlElement(
        wrapper.get('[data-action-type="submit_language_profile"]').element,
      ),
    );
    await waitForPhase(wrapper, "completed");
    expect(wrapper.get(".onboarding-view__status").text()).toBe(
      "Language profile saved.",
    );

    const mutations = mutationBodies(fetchImpl);
    expect(mutations).toHaveLength(1);
    expect(parseProfileMutationRequest(mutations[0]).ok).toBe(true);
    expect(mutations[0]).toMatchObject({
      nativeLanguageOptionId: "en",
      learningLanguageOptionId: "de",
      targetLanguageOptionIds: ["es"],
    });
    await expectWcag22Aa(appRoot);
    wrapper.unmount();
  });

  it("meets WCAG 2.2 AA and keyboard completion for the safe local fallback (FR-A11Y-001, AC-US5-001/002)", async () => {
    const errorBody = readFixture("errors/screen-compatibility-unavailable.json");
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return jsonResponse(eligiblePolicyState());
      }
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === ONBOARDING_EVENTS_PATH) {
        return jsonResponse(readFixture("ingestion/recorded.json"));
      }
      return jsonResponse(errorBody, 406);
    });
    const wrapper = mountApp(fetchImpl);
    await waitForPhase(wrapper, "compatibility_fallback");
    await flushPromises();

    const appRoot = asHtmlElement(wrapper.get(".app").element);
    const viewRoot = asHtmlElement(wrapper.get(".onboarding-view").element);
    await expectWcag22Aa(appRoot);
    const stops = assertNoKeyboardTrap(viewRoot);
    const continueControl = asHtmlElement(
      wrapper.get('[data-action="continue-safe-local-fallback"]').element,
    );
    expect(stops).toContain(continueControl);
    expect(accessibleName(continueControl)).toBe("Continue");
    expect(implicitRole(continueControl)).toBe("button");
    expect(continueControl.getAttribute("aria-pressed")).toBe("false");

    await activateWithKeyboard(continueControl);
    expect(
      wrapper.get(".onboarding-view__safe-fallback").attributes(
        "data-fallback-continued",
      ),
    ).toBe("true");
    expect(continueControl.getAttribute("aria-pressed")).toBe("true");
    expect(wrapper.get("[data-fallback-screen='limited_local']").text()).toBe(
      "This local fallback is the active onboarding screen.",
    );
    await expectWcag22Aa(appRoot);
    assertNoKeyboardTrap(viewRoot);
    wrapper.unmount();
  });
});
