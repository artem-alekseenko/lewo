/**
 * Composed onboarding root flow (T221).
 *
 * Covers T214 controller states rendered by the T215 OnboardingView inside the
 * composed application root (`App.vue`): loading (`resolving`), error
 * (`terminal_failure`), reconnect (`reconnect_required`), and the fixed safe
 * local fallback (`compatibility_fallback`, FR-SCR-009). Guided first-save
 * documents remain usable without assignment, timing anchors, or events
 * (AC-US1-003).
 *
 * Depends on T215 (composed view) and T214 (controller). Does not implement
 * Playwright e2e (T222) or oversized-document contract coverage (T223).
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import App from "@/App.vue";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import { parseProfileMutationRequest } from "@/shared/contracts/validate";
import { createOnboardingController } from "@/features/onboarding/application/onboarding_controller";
import { createOperationIdLifecycle } from "@/features/onboarding/application/operation_id";
import {
  SCREEN_RESOLVE_PATH,
  createScreenResolveClient,
} from "@/features/onboarding/application/resolve_screen";
import { createSubmitProfileMutation } from "@/features/onboarding/application/submit_profile_mutation";
import { LANGUAGE_PROFILE_MUTATIONS_PATH } from "@/features/onboarding/infrastructure/profile_api";
import { createLanguageProfileForm } from "@/features/onboarding/domain/language_profile_form";
import { createRendererRegistry } from "@/features/onboarding/interface/renderer/registry";
import {
  eligiblePolicyState,
  isAccountPolicySyncRequest,
} from "../account/policy_test_support";

const APPLICATION_ORIGIN = "https://app.example.test";
const ONBOARDING_EVENTS_PATH = "/api/v1/onboarding/events";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function eligiblePolicyResponse(): Response {
  return jsonResponse(eligiblePolicyState());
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
  const document = readFixture(
    "screen-document/guided-without-assignment-no-timing-anchor.json",
  ) as Record<string, unknown>;
  const clone = cloneRecord(document);
  delete clone.currentProfile;
  return clone;
}

function limitedFallbackRegistry(): ReturnType<typeof createRendererRegistry> {
  const registry = createRendererRegistry();
  registry.register("progress_indicator", { name: "progress_indicator" });
  return registry;
}

function createLimitedFallbackController(fetchImpl: typeof fetch) {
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
  return createOnboardingController({
    resolve: createScreenResolveClient(api),
    submit: createSubmitProfileMutation(api, operationIds),
    operationIds,
    form,
    registry: limitedFallbackRegistry(),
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

function mountRoot(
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

async function waitForPhase(
  wrapper: ReturnType<typeof mount>,
  phase: string,
): Promise<void> {
  await vi.waitFor(() => {
    expect(wrapper.get(".onboarding-view").attributes("data-phase")).toBe(phase);
  });
}

describe("composed onboarding root flow (T221)", () => {
  afterEach(() => {
    document.body.replaceChildren();
    vi.restoreAllMocks();
  });

  it("shows loading on the composed root before the guided first-save document arrives (AC-US1-003)", async () => {
    let release: ((value: Response) => void) | undefined;
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return eligiblePolicyResponse();
      }
      // T043 vocabulary probe: answer as flag off so `release` stays the resolve request.
      if (String(input).includes("/api/v1/vocabulary/")) {
        return jsonResponse({}, 404);
      }
      return new Promise<Response>((resolve) => {
        release = resolve;
      });
    });
    const wrapper = mountRoot(fetchImpl);

    expect(wrapper.get(".app__title").text()).toBe("Lewo");
    await waitForPhase(wrapper, "resolving");
    expect(wrapper.get(".onboarding-view").attributes("data-phase")).toBe(
      "resolving",
    );
    expect(wrapper.get(".onboarding-view").attributes("aria-busy")).toBe("true");
    expect(wrapper.get(".onboarding-view__status").text()).toBe(
      "Loading onboarding.",
    );
    expect(
      wrapper.get(".onboarding-view__status").attributes("data-message-id"),
    ).toBe("onboarding.status.resolving");
    expect(wrapper.find(".onboarding-view__document").exists()).toBe(false);
    expect(wrapper.find(".onboarding-view__safe-fallback").exists()).toBe(false);
    expect(wrapper.find(".onboarding-view__recovery").exists()).toBe(false);

    await vi.waitFor(() => {
      expect(release).toBeDefined();
    });
    release?.(jsonResponse(firstSaveDocument()));
    await waitForPhase(wrapper, "editing");
    expect(wrapper.get(".onboarding-view").attributes("aria-busy")).toBe("false");
    expect(wrapper.find(".onboarding-view__document").exists()).toBe(true);
    wrapper.unmount();
  });

  it("creates LanguageSet version 1 through the composed root on a guided first save (AC-US1-003)", async () => {
    const document = firstSaveDocument();
    expect(document).not.toHaveProperty("currentProfile");
    expect(document).not.toHaveProperty("timingAnchor");
    expect(document.experimentDelivery).toMatchObject({
      kind: "guided_without_assignment",
    });
    const accepted = readFixture("mutations/accepted.json");
    const fetchImpl = vi.fn<typeof fetch>(async (input, init) => {
      if (isAccountPolicySyncRequest(input)) {
        return eligiblePolicyResponse();
      }
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === SCREEN_RESOLVE_PATH) {
        return jsonResponse(documentForResolve(document, init));
      }
      return jsonResponse(accepted);
    });
    const wrapper = mountRoot(fetchImpl);
    await waitForPhase(wrapper, "editing");
    await flushPromises();

    await wrapper.get('[data-action-type="advance"]').trigger("click");
    await flushPromises();
    await wrapper.get('[data-option-id="en"] input').setValue(true);
    await wrapper.get('[data-action-type="confirm_role"]').trigger("click");
    await flushPromises();
    await wrapper.get('[data-option-id="es"] input').setValue(true);
    await wrapper.get('[data-action-type="confirm_role"]').trigger("click");
    await flushPromises();
    await wrapper.get('[data-option-id="de"] input').setValue(true);
    await wrapper.get('[data-action-type="confirm_role"]').trigger("click");
    await flushPromises();
    await wrapper.get('[data-action-type="advance"]').trigger("click");
    await flushPromises();
    await wrapper
      .get('[data-action-type="submit_language_profile"]')
      .trigger("click");
    await flushPromises();
    await waitForPhase(wrapper, "completed");

    expect(wrapper.get(".onboarding-view__status").text()).toBe(
      "Language profile saved.",
    );
    expect(eventBodiesFromFetch(fetchImpl)).toEqual([]);
    const mutationCall = fetchImpl.mock.calls.find(([input]) => {
      const url = input instanceof URL ? input : new URL(String(input));
      return url.pathname === LANGUAGE_PROFILE_MUTATIONS_PATH;
    });
    expect(mutationCall).toBeDefined();
    const mutateInput = mutationCall?.[0];
    expect(mutateInput).toBeInstanceOf(URL);
    expect((mutateInput as URL).pathname).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
    const mutationBody = JSON.parse(
      String(mutationCall?.[1]?.body),
    ) as Record<string, unknown>;
    expect(parseProfileMutationRequest(mutationBody).ok).toBe(true);
    expect(mutationBody).not.toHaveProperty("observedVersion");
    expect(mutationBody).not.toHaveProperty("productUserId");
    expect(mutationBody).not.toHaveProperty("accountBindingId");
    expect(accepted).toMatchObject({
      createdFirstLanguageSet: true,
      profile: { version: 1 },
    });
    wrapper.unmount();
  });

  it("renders terminal failure on the composed root without a retry control", async () => {
    const errorBody = readFixture(
      "errors/account-access-unavailable-resolve-screen-document.json",
    );
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return eligiblePolicyResponse();
      }
      return jsonResponse(errorBody, 409);
    });
    const wrapper = mountRoot(fetchImpl);
    await waitForPhase(wrapper, "terminal_failure");
    await flushPromises();

    expect(wrapper.get(".onboarding-view__status").text()).toBe(
      "Onboarding could not continue.",
    );
    expect(
      wrapper.get(".onboarding-view__status").attributes("data-fallback-reason"),
    ).toBe("api_error");
    expect(wrapper.find(".onboarding-view__document").exists()).toBe(false);
    expect(wrapper.find(".onboarding-view__safe-fallback").exists()).toBe(false);
    expect(wrapper.find('[data-action="retry-reconnect"]').exists()).toBe(false);
    expect(
      wrapper.find('[data-action="resume-after-authentication"]').exists(),
    ).toBe(false);
    expect(eventBodiesFromFetch(fetchImpl)).toEqual([]);
    wrapper.unmount();
  });

  it("renders reconnect on the composed root and recovers after Try again", async () => {
    const document = firstSaveDocument();
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return eligiblePolicyResponse();
      }
      throw new TypeError("Failed to fetch");
    });
    const wrapper = mountRoot(fetchImpl);
    await waitForPhase(wrapper, "reconnect_required");
    await flushPromises();

    expect(wrapper.get(".onboarding-view__status").text()).toBe(
      "Connection lost. Try again.",
    );
    expect(
      wrapper.get(".onboarding-view__status").attributes("data-fallback-reason"),
    ).toBe("reconnect_required");
    expect(wrapper.find(".onboarding-view__document").exists()).toBe(false);
    expect(wrapper.find(".onboarding-view__safe-fallback").exists()).toBe(false);
    expect(wrapper.get('[data-action="retry-reconnect"]').text()).toBe(
      "Try again",
    );

    fetchImpl.mockImplementation(async (input, init) => {
      if (isAccountPolicySyncRequest(input)) {
        return eligiblePolicyResponse();
      }
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === SCREEN_RESOLVE_PATH) {
        return jsonResponse(documentForResolve(document, init));
      }
      throw new Error("unexpected request after reconnect");
    });
    await wrapper.get('[data-action="retry-reconnect"]').trigger("click");
    await flushPromises();
    await waitForPhase(wrapper, "editing");
    expect(wrapper.find(".onboarding-view__document").exists()).toBe(true);
    expect(wrapper.find(".onboarding-view__recovery").exists()).toBe(false);
    wrapper.unmount();
  });

  it("renders the fixed safe local fallback on 406 compatibility failure (FR-SCR-009)", async () => {
    const errorBody = readFixture("errors/screen-compatibility-unavailable.json");
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return eligiblePolicyResponse();
      }
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === ONBOARDING_EVENTS_PATH) {
        return jsonResponse(readFixture("ingestion/recorded.json"));
      }
      return jsonResponse(errorBody, 406);
    });
    const wrapper = mountRoot(fetchImpl);
    await waitForPhase(wrapper, "compatibility_fallback");
    await flushPromises();

    expect(wrapper.get(".onboarding-view__status").text()).toBe(
      "This screen cannot be shown safely.",
    );
    expect(
      wrapper.get(".onboarding-view__status").attributes("data-fallback-reason"),
    ).toBe("screen_compatibility_unavailable");
    expect(
      wrapper.get(".onboarding-view__safe-fallback").attributes("data-fallback-kind"),
    ).toBe("safe_local_fallback");
    expect(wrapper.find(".onboarding-view__document").exists()).toBe(false);
    expect(wrapper.find("[data-fallback-screen='limited_local']").exists()).toBe(
      false,
    );
    expect(eventBodiesFromFetch(fetchImpl)).toEqual([]);

    await wrapper
      .get('[data-action="continue-safe-local-fallback"]')
      .trigger("click");
    await flushPromises();

    expect(
      wrapper.get(".onboarding-view__safe-fallback").attributes(
        "data-fallback-continued",
      ),
    ).toBe("true");
    expect(wrapper.get("[data-fallback-screen='limited_local']").text()).toBe(
      "This local fallback is the active onboarding screen.",
    );
    expect(eventBodiesFromFetch(fetchImpl)).toEqual([]);
    wrapper.unmount();
  });

  it("uses the fixed safe local fallback when a required section has no independent renderer (FR-SCR-009)", async () => {
    const document = firstSaveDocument();
    const fetchImpl = vi.fn<typeof fetch>(async (input, init) => {
      if (isAccountPolicySyncRequest(input)) {
        return eligiblePolicyResponse();
      }
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === SCREEN_RESOLVE_PATH) {
        return jsonResponse(documentForResolve(document, init));
      }
      throw new Error("profile mutation must not run on fixed safe fallback");
    });
    const controller = createLimitedFallbackController(fetchImpl);
    const wrapper = mountRoot(fetchImpl, { controller });
    await waitForPhase(wrapper, "compatibility_fallback");
    await flushPromises();

    expect(controller.getSnapshot().phase).toBe("compatibility_fallback");
    expect(controller.getSnapshot().renderPlan).toMatchObject({
      kind: "safe_local_fallback",
      emitDiagnostic: true,
    });
    expect(
      wrapper.get(".onboarding-view__safe-fallback").attributes("data-fallback-kind"),
    ).toBe("safe_local_fallback");
    expect(wrapper.find(".onboarding-view__document").exists()).toBe(false);
    expect(wrapper.find("[data-fallback-screen='limited_local']").exists()).toBe(
      false,
    );

    await wrapper
      .get('[data-action="continue-safe-local-fallback"]')
      .trigger("click");
    await flushPromises();

    expect(controller.getSnapshot().safeFallbackContinued).toBe(true);
    expect(wrapper.find("[data-fallback-screen='limited_local']").exists()).toBe(
      true,
    );
    expect(fetchImpl.mock.calls.some((call) => {
      const input = call[0];
      return input instanceof URL && input.pathname === LANGUAGE_PROFILE_MUTATIONS_PATH;
    })).toBe(false);
    wrapper.unmount();
  });
});
