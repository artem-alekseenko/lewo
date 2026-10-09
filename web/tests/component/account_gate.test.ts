import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import type { AuthSession, SessionState } from "@/app/auth/auth_session";
import AccountGate from "@/features/account/AccountGate.vue";
import { PolicyClient } from "@/features/account/policy_client";
import { SCREEN_RESOLVE_PATH } from "@/features/onboarding/application/resolve_screen";
import {
  eligiblePolicyState,
  isAccountPolicySyncRequest,
  readPolicyFixture,
  requestPathname,
} from "../account/policy_test_support";

const APPLICATION_ORIGIN = "https://app.example.test";

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function fakeSession(signedIn = true): AuthSession {
  const listeners = new Set<(state: SessionState) => void>();
  return {
    subscribe(listener) {
      listeners.add(listener);
      listener({ signedIn, emailVerified: false, pendingLink: false });
      return () => {
        listeners.delete(listener);
      };
    },
    async act() {},
  };
}

function mountGate(fetchImpl: typeof fetch) {
  const tokens = new FakeAuthTokenProvider({
    kind: "valid",
    token: FAKE_AUTH_TOKEN,
  });
  return mount(AccountGate, {
    props: {
      session: fakeSession(true),
      tokens,
      client: new PolicyClient(tokens, fetchImpl, APPLICATION_ORIGIN),
      fetch: fetchImpl,
      origin: APPLICATION_ORIGIN,
    },
    slots: {
      default: `<div class="onboarding-probe" data-onboarding="mounted" />`,
    },
  });
}

describe("AccountGate policy mounting", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("does not mount onboarding before eligible synchronization (AC-US1, FR-011)", async () => {
    const onboardingFetch = vi.fn();
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return jsonResponse(readPolicyFixture("states/consent-required-unverified.json"));
      }
      onboardingFetch();
      throw new Error(`onboarding must not run: ${requestPathname(input)}`);
    });
    const wrapper = mountGate(fetchImpl);
    await flushPromises();
    await vi.waitFor(() => {
      expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe(
        "consent_required",
      );
    });
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    expect(wrapper.text()).toContain("Для доступа необходимо подтвердить email.");
    expect(onboardingFetch).not.toHaveBeenCalled();
    expect(fetchImpl.mock.calls.some(([input]) => requestPathname(input ?? "") === SCREEN_RESOLVE_PATH)).toBe(
      false,
    );
    wrapper.unmount();
  });

  it("mounts the onboarding slot only after eligible policy state", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return jsonResponse(eligiblePolicyState());
      }
      throw new Error(`unexpected path ${requestPathname(input)}`);
    });
    const wrapper = mountGate(fetchImpl);
    await flushPromises();
    await vi.waitFor(() => {
      expect(wrapper.find(".onboarding-probe").exists()).toBe(true);
    });
    expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe(
      "eligible",
    );
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    expect(isAccountPolicySyncRequest(fetchImpl.mock.calls[0]?.[0] ?? "")).toBe(
      true,
    );
    wrapper.unmount();
  });

  it("keeps eligibility when independent optional choices are denied (FR-004)", async () => {
    const eligible = eligiblePolicyState() as {
      analytics: boolean;
      marketing: boolean;
      state: string;
    };
    const fetchImpl = vi.fn<typeof fetch>(async (input, init) => {
      if (isAccountPolicySyncRequest(input)) {
        return jsonResponse(eligible);
      }
      if (requestPathname(input) === "/api/v1/account-policy/choices") {
        const body = JSON.parse(String(init?.body)) as {
          analytics: boolean;
          marketing: boolean;
          operationId: string;
        };
        expect(body.analytics).toBe(false);
        expect(body.marketing).toBe(false);
        expect(body.operationId).toMatch(
          /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i,
        );
        return jsonResponse({ ...eligible, analytics: false, marketing: false });
      }
      throw new Error(`unexpected path ${requestPathname(input)}`);
    });
    const wrapper = mountGate(fetchImpl);
    await flushPromises();
    await vi.waitFor(() => {
      expect(wrapper.find(".onboarding-probe").exists()).toBe(true);
    });
    await wrapper.get(".account-gate__form").trigger("submit");
    await flushPromises();
    expect(wrapper.find(".onboarding-probe").exists()).toBe(true);
    expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe(
      "eligible",
    );
    wrapper.unmount();
  });

  it("unmounts onboarding when policy becomes unavailable", async () => {
    let syncCount = 0;
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        syncCount += 1;
        if (syncCount === 1) {
          return jsonResponse(eligiblePolicyState());
        }
        return jsonResponse({ code: "policy_unavailable" }, 503);
      }
      throw new Error(`unexpected path ${requestPathname(input)}`);
    });
    const wrapper = mountGate(fetchImpl);
    await flushPromises();
    await vi.waitFor(() => {
      expect(wrapper.find(".onboarding-probe").exists()).toBe(true);
    });
    await wrapper
      .findAll(".account-gate__button")
      .find((button) => button.text() === "Проверить доступ")
      ?.trigger("click");
    await flushPromises();
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    wrapper.unmount();
  });
});
