import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import OnboardingView from "@/features/onboarding/interface/OnboardingView.vue";
import { SCREEN_RESOLVE_PATH } from "@/features/onboarding/application/resolve_screen";
import { LANGUAGE_PROFILE_MUTATIONS_PATH } from "@/features/onboarding/infrastructure/profile_api";
import { parseProfileMutationRequest } from "@/shared/contracts/validate";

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

function mountView(fetchImpl: typeof fetch) {
  return mount(OnboardingView, {
    props: {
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

describe("OnboardingView guided baseline composition", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("does not import experiment events, exposure, a router, or a global store", () => {
    const sources = `${viewSource()}\n${composeSource()}`;
    expect(sources).not.toMatch(/events\.ts/);
    expect(sources).not.toMatch(/exposure_gate/);
    expect(sources).not.toMatch(/vue-router/);
    expect(sources).not.toMatch(/pinia/);
    expect(sources).not.toMatch(/createCompactRendererRegistry/);
    expect(composeSource()).toMatch(/createAppDependencies/);
    expect(composeSource()).toMatch(/createGuidedRendererRegistry/);
    expect(composeSource()).toMatch(/createOnboardingController/);
    expect(composeSource()).toMatch(/createScreenResolveClient/);
    expect(composeSource()).toMatch(/createSubmitProfileMutation/);
    expect(composeSource()).toMatch(/createLanguageProfileForm/);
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
});
