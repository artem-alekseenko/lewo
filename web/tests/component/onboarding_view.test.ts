import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import OnboardingView from "@/features/onboarding/interface/OnboardingView.vue";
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
import { createRendererRegistry } from "@/features/onboarding/interface/renderer/registry";

const APPLICATION_ORIGIN = "https://app.example.test";
const ONBOARDING_EVENTS_PATH = "/api/v1/onboarding/events";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

function viewSource(): string {
  return readFileSync(
    join(
      import.meta.dirname,
      "../../src/features/onboarding/interface/OnboardingView.vue",
    ),
    "utf8",
  );
}

function composeSource(): string {
  return readFileSync(
    join(
      import.meta.dirname,
      "../../src/features/onboarding/interface/compose_guided_onboarding.ts",
    ),
    "utf8",
  );
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function firstSaveDocument(): Record<string, unknown> {
  const document = readFixture(
    "screen-document/guided-without-assignment-no-timing-anchor.json",
  ) as Record<string, unknown>;
  const clone = JSON.parse(JSON.stringify(document)) as Record<string, unknown>;
  delete clone.currentProfile;
  return clone;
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

function assignedFirstSaveDocument(): Record<string, unknown> {
  const document = cloneRecord(
    readFixture(
      "screen-document/guided-assigned-with-timing-anchor.json",
    ),
  );
  delete document.currentProfile;
  return document;
}

function limitedFallbackRegistry(): ReturnType<typeof createRendererRegistry> {
  const registry = createRendererRegistry();
  registry.register("progress_indicator", { name: "progress_indicator" });
  return registry;
}

function createAssignedFallbackController(fetchImpl: typeof fetch) {
  const api = new AuthenticatedApiClient({
    auth: new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    }),
    fetch: fetchImpl,
    origin: APPLICATION_ORIGIN,
  });
  const operationIds = createOperationIdLifecycle();
  const form = createLanguageProfileForm();
  const registry = limitedFallbackRegistry();
  return createOnboardingController({
    resolve: createScreenResolveClient(api),
    submit: createSubmitProfileMutation(api, operationIds),
    operationIds,
    form,
    registry,
    events: createOnboardingEventClient(api),
    eventApi: api,
    applicationVersion: "0.1.0",
  });
}

function eventBodiesFromFetch(
  fetchImpl: ReturnType<typeof vi.fn<typeof fetch>>,
): Record<string, unknown>[] {
  return fetchImpl.mock.calls
    .filter((call) => {
      const input = call[0];
      return input instanceof URL && input.pathname === ONBOARDING_EVENTS_PATH;
    })
    .map((call) => JSON.parse(String(call[1]?.body)) as Record<string, unknown>);
}

function mountView(
  fetchImpl: typeof fetch,
  extras: { readonly controller?: ReturnType<typeof createOnboardingController> } = {},
) {
  const attachTo = document.createElement("div");
  document.body.append(attachTo);
  return mount(OnboardingView, {
    attachTo,
    props:
      extras.controller === undefined
        ? {
            authTokenProvider: new FakeAuthTokenProvider({
              kind: "valid",
              token: FAKE_AUTH_TOKEN,
            }),
            fetch: fetchImpl,
            origin: APPLICATION_ORIGIN,
          }
        : { controller: extras.controller },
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

describe("OnboardingView guided baseline composition", () => {
  afterEach(() => {
    document.body.replaceChildren();
    vi.restoreAllMocks();
  });

  it("does not import a router or a global store", () => {
    const sources = `${viewSource()}\n${composeSource()}`;
    expect(sources).not.toMatch(/vue-router/);
    expect(sources).not.toMatch(/pinia/);
    expect(composeSource()).toMatch(/createAppDependencies/);
    expect(composeSource()).toMatch(/createCompactRendererRegistry/);
    expect(composeSource()).toMatch(/createOnboardingController/);
    expect(composeSource()).toMatch(/createScreenResolveClient/);
    expect(composeSource()).toMatch(/createSubmitProfileMutation/);
    expect(composeSource()).toMatch(/createLanguageProfileForm/);
    expect(composeSource()).toMatch(/createOnboardingEventClient/);
    expect(viewSource()).toMatch(/exposure_gate/);
    expect(viewSource()).toMatch(/acknowledgeRendered/);
    expect(viewSource()).toMatch(/continueSafeLocalFallback/);
  });

  it("shows resolving before the screen document arrives (FR-SCR-001)", async () => {
    let release: ((value: Response) => void) | undefined;
    const fetchImpl = vi.fn<typeof fetch>(
      () =>
        new Promise<Response>((resolve) => {
          release = resolve;
        }),
    );
    const wrapper = mountView(fetchImpl);
    expect(wrapper.get(".onboarding-view").attributes("data-phase")).toBe(
      "resolving",
    );
    expect(wrapper.get(".onboarding-view__status").text()).toBe(
      "Loading onboarding.",
    );
    await vi.waitFor(() => {
      expect(release).toBeDefined();
    });
    release?.(jsonResponse(firstSaveDocument()));
    await waitForPhase(wrapper, "editing");
    wrapper.unmount();
  });

  it("renders guided sections from the T202 registry and submits through the controller (FR-SCR-003/004, AC-US1-003)", async () => {
    const document = firstSaveDocument();
    expect(document).not.toHaveProperty("timingAnchor");
    expect(document.experimentDelivery).toMatchObject({
      kind: "guided_without_assignment",
    });
    const accepted = readFixture("mutations/accepted.json");
    const fetchImpl = vi.fn<typeof fetch>(async (input, init) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === SCREEN_RESOLVE_PATH) {
        return jsonResponse(documentForResolve(document, init));
      }
      return jsonResponse(accepted);
    });
    const wrapper = mountView(fetchImpl);
    await waitForPhase(wrapper, "editing");
    await flushPromises();

    expect(
      wrapper.get(".onboarding-view__required").attributes("data-component-type"),
    ).toBe("role_explanation");
    expect(wrapper.get('[data-action-type="advance"]').text()).toBe("Continue");

    await wrapper.get('[data-action-type="advance"]').trigger("click");
    await flushPromises();
    expect(
      wrapper.get(".onboarding-view__required").attributes("data-component-type"),
    ).toBe("language_role_selector");
    expect(wrapper.get("section").attributes("data-role")).toBe("native");

    await wrapper.get('[data-option-id="en"] input').setValue(true);
    await wrapper.get('[data-action-type="confirm_role"]').trigger("click");
    await flushPromises();
    expect(wrapper.get("section").attributes("data-role")).toBe("learning");

    await wrapper.get('[data-option-id="es"] input').setValue(true);
    await wrapper.get('[data-action-type="confirm_role"]').trigger("click");
    await flushPromises();
    expect(wrapper.get("section").attributes("data-role")).toBe("target");

    await wrapper.get('[data-option-id="de"] input').setValue(true);
    await wrapper.get('[data-action-type="confirm_role"]').trigger("click");
    await flushPromises();
    expect(
      wrapper.get(".onboarding-view__required").attributes("data-component-type"),
    ).toBe("language_profile_confirmation");

    await wrapper.get('[data-action-type="advance"]').trigger("click");
    await flushPromises();
    expect(
      wrapper.get(".onboarding-view__required").attributes("data-component-type"),
    ).toBe("language_profile_submission");

    await wrapper
      .get('[data-action-type="submit_language_profile"]')
      .trigger("click");
    await flushPromises();
    await waitForPhase(wrapper, "completed");
    expect(wrapper.get(".onboarding-view__status").text()).toBe(
      "Language profile saved.",
    );

    expect(fetchImpl).toHaveBeenCalledTimes(2);
    const resolveInput = fetchImpl.mock.calls[0]?.[0];
    const mutateInput = fetchImpl.mock.calls[1]?.[0];
    expect(resolveInput).toBeInstanceOf(URL);
    expect(mutateInput).toBeInstanceOf(URL);
    expect((resolveInput as URL).pathname).toBe(SCREEN_RESOLVE_PATH);
    expect((mutateInput as URL).pathname).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
    expect((resolveInput as URL).pathname).not.toBe(ONBOARDING_EVENTS_PATH);
    expect((mutateInput as URL).pathname).not.toBe(ONBOARDING_EVENTS_PATH);

    const resolveBody = JSON.parse(
      String(fetchImpl.mock.calls[0]?.[1]?.body),
    ) as Record<string, unknown>;
    const mutationBody = JSON.parse(
      String(fetchImpl.mock.calls[1]?.[1]?.body),
    ) as Record<string, unknown>;
    expect(parseProfileMutationRequest(mutationBody).ok).toBe(true);
    expect(mutationBody.operationId).toBe(resolveBody.operationId);
    expect(typeof mutationBody.operationId).toBe("string");
    expect(mutationBody).not.toHaveProperty("observedVersion");
    expect(mutationBody).not.toHaveProperty("productUserId");
    expect(mutationBody).not.toHaveProperty("accountBindingId");
    wrapper.unmount();
  });

  it("composes the exposure gate for assigned documents and does not count assignment as exposure (FR-EXP-007, RISK-007)", async () => {
    const document = cloneRecord(
      readFixture(
        "screen-document/guided-assigned-with-timing-anchor.json",
      ),
    );
    delete document.currentProfile;
    expect(document.experimentDelivery).toMatchObject({ kind: "assigned" });
    const accepted = readFixture("mutations/accepted.json");
    const fetchImpl = vi.fn<typeof fetch>(async (input, init) => {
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
    const wrapper = mountView(fetchImpl);
    await waitForPhase(wrapper, "editing");
    await flushPromises();

    const postedEvents = fetchImpl.mock.calls
      .filter((call) => {
        const input = call[0];
        return input instanceof URL && input.pathname === ONBOARDING_EVENTS_PATH;
      })
      .map((call) => JSON.parse(String(call[1]?.body)) as Record<string, unknown>);
    expect(postedEvents.map((event) => event.eventType)).toEqual([
      "onboarding_started",
      "experiment_variant_rendered",
    ]);
    expect(postedEvents[1]).toMatchObject({
      renderEvidence: {
        visible: true,
        inAccessibilityTree: true,
        operable: true,
      },
    });
    expect(
      (postedEvents[1]?.renderEvidence as Record<string, unknown> | undefined)
        ?.timing,
    ).toMatchObject({
      anchorId: "00000000-0000-4000-8000-000000000012",
      token: "opaque-timing-token-v1-fixture",
    });
    expect(postedEvents[1]).not.toHaveProperty("accountBindingId");
    expect(postedEvents[1]).not.toHaveProperty("productUserId");
    expect(
      wrapper.get(".onboarding-view__required").attributes("data-component-type"),
    ).toBe("role_explanation");
    wrapper.unmount();
  });

  it("declares compact capability, renders a compact assigned document, and gates compact exposure (FR-EXP-002/003/007)", async () => {
    const document = cloneRecord(
      readFixture("screen-document/compact-with-guided-fallback.json"),
    );
    delete document.currentProfile;
    expect(document.experimentDelivery).toMatchObject({
      kind: "assigned",
      variant: "compact",
    });
    const accepted = readFixture("mutations/accepted.json");
    const fetchImpl = vi.fn<typeof fetch>(async (input, init) => {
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
    const wrapper = mountView(fetchImpl);
    await waitForPhase(wrapper, "editing");
    await flushPromises();

    const resolveBody = JSON.parse(
      String(fetchImpl.mock.calls[0]?.[1]?.body),
    ) as Record<string, unknown>;
    const capabilities = resolveBody.capabilities as Record<string, unknown>;
    expect(capabilities.supportedComponents).toEqual(
      expect.arrayContaining(["compact_language_profile_selector"]),
    );
    expect(capabilities.supportedVariants).toEqual(
      expect.arrayContaining(["compact", "guided"]),
    );
    expect(
      wrapper.get(".onboarding-view__required").attributes("data-component-type"),
    ).toBe("compact_language_profile_selector");
    expect(wrapper.get('[data-action-type="advance"]').text()).toBe("Continue");

    const postedEvents = fetchImpl.mock.calls
      .filter((call) => {
        const input = call[0];
        return input instanceof URL && input.pathname === ONBOARDING_EVENTS_PATH;
      })
      .map((call) => JSON.parse(String(call[1]?.body)) as Record<string, unknown>);
    expect(postedEvents.map((event) => event.eventType)).toEqual([
      "onboarding_started",
      "experiment_variant_rendered",
    ]);
    expect(postedEvents[1]).toMatchObject({
      experiment: {
        variant: "compact",
        experimentKey: "onboarding_layout",
        assignmentId: "00000000-0000-4000-8000-000000000013",
      },
      renderEvidence: {
        visible: true,
        inAccessibilityTree: true,
        operable: true,
      },
    });
    expect(postedEvents[1]).not.toHaveProperty("accountBindingId");
    expect(postedEvents[1]).not.toHaveProperty("productUserId");
    wrapper.unmount();
  });

  it("renders a safe local fallback on compatibility failure without posting events (FR-EXP-009, FR-SCR-009)", async () => {
    const errorBody = readFixture("errors/screen-compatibility-unavailable.json");
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === ONBOARDING_EVENTS_PATH) {
        return jsonResponse(readFixture("ingestion/recorded.json"));
      }
      return jsonResponse(errorBody, 406);
    });
    const wrapper = mountView(fetchImpl);
    await waitForPhase(wrapper, "compatibility_fallback");
    await flushPromises();

    expect(wrapper.get(".onboarding-view__safe-fallback").attributes("data-fallback-kind")).toBe(
      "safe_local_fallback",
    );
    expect(wrapper.get(".onboarding-view__safe-fallback-control").text()).toBe("Continue");
    expect(wrapper.find(".onboarding-view__document").exists()).toBe(false);
    expect(wrapper.find("[data-fallback-screen='limited_local']").exists()).toBe(false);
    expect(eventBodiesFromFetch(fetchImpl)).toEqual([]);

    await wrapper.get('[data-action="continue-safe-local-fallback"]').trigger("click");
    await flushPromises();

    expect(wrapper.get(".onboarding-view__safe-fallback").attributes("data-fallback-continued")).toBe(
      "true",
    );
    expect(wrapper.get("[data-fallback-screen='limited_local']").text()).toBe(
      "This local fallback is the active onboarding screen.",
    );
    expect(eventBodiesFromFetch(fetchImpl)).toEqual([]);
    wrapper.unmount();
  });

  it("emits safe_fallback_rendered only after Continue activates the limited local fallback (FR-EXP-009)", async () => {
    const document = assignedFirstSaveDocument();
    expect(document.experimentDelivery).toMatchObject({ kind: "assigned" });
    const fetchImpl = vi.fn<typeof fetch>(async (input, init) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === SCREEN_RESOLVE_PATH) {
        return jsonResponse(documentForResolve(document, init));
      }
      if (url.pathname === ONBOARDING_EVENTS_PATH) {
        return jsonResponse(readFixture("ingestion/recorded.json"));
      }
      return jsonResponse(readFixture("mutations/accepted.json"));
    });
    const controller = createAssignedFallbackController(fetchImpl);
    const wrapper = mountView(fetchImpl, { controller });
    await waitForPhase(wrapper, "compatibility_fallback");
    await flushPromises();

    expect(wrapper.get(".onboarding-view__safe-fallback").attributes("data-fallback-kind")).toBe(
      "safe_local_fallback",
    );
    expect(wrapper.get('[data-action-type="safe_local_fallback"]').element).toBeInstanceOf(
      HTMLButtonElement,
    );
    expect(controller.getSnapshot().safeFallbackContinued).toBe(false);
    expect(wrapper.find("[data-fallback-screen='limited_local']").exists()).toBe(false);
    expect(eventBodiesFromFetch(fetchImpl)).toEqual([]);

    await wrapper.get('[data-action="continue-safe-local-fallback"]').trigger("click");
    await flushPromises();

    expect(controller.getSnapshot().safeFallbackContinued).toBe(true);
    expect(wrapper.find("[data-fallback-screen='limited_local']").exists()).toBe(true);
    expect(wrapper.get(".onboarding-view__safe-fallback-control").attributes("aria-pressed")).toBe(
      "true",
    );

    await vi.waitFor(() => {
      expect(eventBodiesFromFetch(fetchImpl).map((event) => event.eventType)).toEqual([
        "safe_fallback_rendered",
      ]);
    });
    expect(eventBodiesFromFetch(fetchImpl)[0]).toMatchObject({
      meaning: "local_fallback_operable",
      reason: "unsupported_required_component",
      experiment: {
        variant: "guided",
        experimentKey: "onboarding_layout",
        assignmentId: "00000000-0000-4000-8000-000000000013",
      },
    });
    expect(eventBodiesFromFetch(fetchImpl)[0]).not.toHaveProperty("accountBindingId");
    expect(eventBodiesFromFetch(fetchImpl)[0]).not.toHaveProperty("productUserId");
    wrapper.unmount();
  });

  it("emits at most one safe_fallback_rendered for rapid repeated Continue clicks (FR-EXP-009)", async () => {
    const document = assignedFirstSaveDocument();
    let releaseEvent: ((value: Response) => void) | undefined;
    const fetchImpl = vi.fn<typeof fetch>(async (input, init) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === SCREEN_RESOLVE_PATH) {
        return jsonResponse(documentForResolve(document, init));
      }
      if (url.pathname === ONBOARDING_EVENTS_PATH) {
        return await new Promise<Response>((resolve) => {
          releaseEvent = resolve;
        });
      }
      return jsonResponse(readFixture("mutations/accepted.json"));
    });
    const controller = createAssignedFallbackController(fetchImpl);
    const wrapper = mountView(fetchImpl, { controller });
    await waitForPhase(wrapper, "compatibility_fallback");
    await flushPromises();

    const continueControl = wrapper.get('[data-action="continue-safe-local-fallback"]');
    const first = continueControl.trigger("click");
    const second = continueControl.trigger("click");
    await vi.waitFor(() => {
      expect(releaseEvent).toBeDefined();
    });
    expect(eventBodiesFromFetch(fetchImpl)).toHaveLength(1);
    releaseEvent?.(jsonResponse(readFixture("ingestion/recorded.json")));
    await Promise.all([first, second]);
    await flushPromises();

    const posted = eventBodiesFromFetch(fetchImpl);
    expect(posted.map((event) => event.eventType)).toEqual([
      "safe_fallback_rendered",
    ]);
    expect(new Set(posted.map((event) => event.eventId)).size).toBe(1);
    wrapper.unmount();
  });
});
