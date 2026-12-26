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

function delayedSession() {
  let listener: ((state: SessionState) => void) | undefined;
  const session: AuthSession = {
    subscribe(onSnapshot) {
      listener = onSnapshot;
      return () => {
        listener = undefined;
      };
    },
    async act() {},
  };
  return {
    session,
    resolve(signedIn: boolean) {
      listener?.({ signedIn, emailVerified: signedIn, pendingLink: false });
    },
  };
}

function submitEnabledControl(control: HTMLButtonElement): void {
  expect(control.disabled).toBe(false);
  const form = control.form;
  expect(form).not.toBeNull();
  // requestSubmit() does nothing for a form outside the document (HTML spec, jsdom >= 31.1).
  expect(form!.isConnected).toBe(true);
  form!.requestSubmit(control);
}

function mountGate(
  fetchImpl: typeof fetch,
  session = fakeSession(true),
  attachTo?: HTMLElement,
) {
  const tokens = new FakeAuthTokenProvider({
    kind: "valid",
    token: FAKE_AUTH_TOKEN,
  });
  return mount(AccountGate, {
    attachTo,
    props: {
      session,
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
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("shows loading until an anonymous snapshot enables and focuses sign-in", async () => {
    const auth = delayedSession();
    const fetchImpl = vi.fn<typeof fetch>();
    const wrapper = mountGate(fetchImpl, auth.session, document.body);
    try {
      await flushPromises();
      const heading = wrapper.get("#account-title");
      expect(wrapper.get(".account-gate").attributes("aria-labelledby")).toBe(heading.attributes("id"));
      expect(wrapper.get('[role="status"]').text()).toBe("Проверяем доступ.");
      expect(wrapper.find("form").exists()).toBe(false);
      expect(wrapper.find("button").exists()).toBe(false);
      expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
      expect(document.activeElement).not.toBe(heading.element);

      auth.resolve(false);
      await flushPromises();
      expect(wrapper.find('[role="status"]').exists()).toBe(false);
      expect(heading.text()).toBe("Войти в Lewo");
      expect(document.activeElement).toBe(heading.element);
      expect(wrapper.get('button[type="submit"]').attributes("disabled")).toBeUndefined();
      expect(fetchImpl).not.toHaveBeenCalled();
    } finally {
      wrapper.unmount();
    }
  });

  it("synchronizes policy after a delayed signed-in snapshot before mounting onboarding", async () => {
    const auth = delayedSession();
    let releaseSync: (response: Response) => void = () => {};
    const syncGate = new Promise<Response>((resolve) => {
      releaseSync = resolve;
    });
    const fetchImpl = vi.fn<typeof fetch>(() => syncGate);
    const wrapper = mountGate(fetchImpl, auth.session, document.body);
    try {
      await flushPromises();
      expect(fetchImpl).not.toHaveBeenCalled();
      expect(wrapper.get(".account-gate").attributes("data-signed-in")).toBeUndefined();
      expect(wrapper.find("form").exists()).toBe(false);
      expect(wrapper.find(".onboarding-probe").exists()).toBe(false);

      auth.resolve(true);
      await flushPromises();
      expect(fetchImpl).toHaveBeenCalledTimes(1);
      expect(isAccountPolicySyncRequest(fetchImpl.mock.calls[0]?.[0] ?? "")).toBe(true);
      expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe("checking");
      expect(wrapper.find("#account-email").exists()).toBe(false);
      expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
      expect(document.activeElement).toBe(wrapper.get("#account-title").element);

      releaseSync(jsonResponse(eligiblePolicyState()));
      await flushPromises();
      expect(wrapper.find(".onboarding-probe").exists()).toBe(true);
    } finally {
      wrapper.unmount();
    }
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

  it("keeps the mounted screen while a renewed token of the same account is checked", async () => {
    let listener: (state: SessionState) => void = () => {};
    const session: AuthSession = {
      subscribe(onSnapshot) {
        listener = onSnapshot;
        return () => {};
      },
      async act() {},
    };
    const snapshot = (accountEpoch: number): SessionState => ({
      signedIn: true,
      emailVerified: true,
      pendingLink: false,
      accountEpoch,
    });
    let access = eligiblePolicyState();
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(access));
    const wrapper = mountGate(fetchImpl, session);
    listener(snapshot(1));
    await flushPromises();
    const probe = wrapper.get(".onboarding-probe").element;

    listener(snapshot(1));
    await wrapper.vm.$nextTick();
    expect(wrapper.get(".onboarding-probe").element).toBe(probe);
    await flushPromises();
    expect(fetchImpl).toHaveBeenCalledTimes(2);
    expect(wrapper.get(".onboarding-probe").element).toBe(probe);

    // Another account never reuses the screen of the previous one.
    listener(snapshot(2));
    await wrapper.vm.$nextTick();
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    await flushPromises();
    expect(wrapper.get(".onboarding-probe").element).not.toBe(probe);

    // A renewal still removes the screen when access was lost meanwhile.
    access = readPolicyFixture("states/consent-required-unverified.json") as typeof access;
    listener(snapshot(2));
    await flushPromises();
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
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

  it("keeps checking status until the sign-in policy sync settles", async () => {
    let releaseSync: (response: Response) => void = () => {};
    const syncGate = new Promise<Response>((resolve) => {
      releaseSync = resolve;
    });
    const listeners = new Set<(state: SessionState) => void>();
    const session: AuthSession = {
      subscribe(listener) {
        listeners.add(listener);
        listener({ signedIn: false, emailVerified: false, pendingLink: false });
        return () => {
          listeners.delete(listener);
        };
      },
      async act() {
        for (const listener of listeners) {
          listener({ signedIn: true, emailVerified: false, pendingLink: false });
        }
      },
    };
    const tokens = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    });
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return syncGate;
      }
      throw new Error(`unexpected path ${requestPathname(input)}`);
    });
    const wrapper = mount(AccountGate, {
      attachTo: document.body,
      props: {
        session,
        tokens,
        client: new PolicyClient(tokens, fetchImpl, APPLICATION_ORIGIN),
        fetch: fetchImpl,
        origin: APPLICATION_ORIGIN,
      },
    });
    await flushPromises();
    expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe(
      "signed_out",
    );
    const submit = wrapper.get('button[type="submit"]');
    expect(submit.attributes("disabled")).toBeUndefined();
    expect(submit.text()).toBe("Войти");
    await wrapper.get("#account-email").setValue("user@example.test");
    await wrapper.get("#current-password").setValue("long-enough-password");
    submitEnabledControl(submit.element as HTMLButtonElement);
    await flushPromises();
    const gate = wrapper.get(".account-gate");
    expect(gate.attributes("data-policy-state")).toBe("checking");
    expect(gate.attributes("data-signed-in")).toBe("true");
    expect(gate.attributes("aria-busy")).toBe("true");
    expect(wrapper.text()).toContain("Проверяем доступ.");
    expect(wrapper.text()).not.toContain("Доступ пока недоступен");
    const logoutDuringSync = wrapper
      .findAll(".account-gate__button")
      .find((button) => button.text() === "Выйти");
    expect(logoutDuringSync).toBeDefined();
    expect(logoutDuringSync?.attributes("disabled")).toBeUndefined();
    releaseSync(jsonResponse(readPolicyFixture("states/consent-required-unverified.json")));
    await flushPromises();
    expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe(
      "consent_required",
    );
    expect(wrapper.get(".account-gate").attributes("aria-busy")).toBe("false");
    wrapper.unmount();
  });

  it("re-enables sign-in when the session signs out while policy sync is still pending", async () => {
    let releaseSync: (response: Response) => void = () => {};
    const syncGate = new Promise<Response>((resolve) => {
      releaseSync = resolve;
    });
    const listeners = new Set<(state: SessionState) => void>();
    const session: AuthSession = {
      subscribe(listener) {
        listeners.add(listener);
        listener({ signedIn: false, emailVerified: false, pendingLink: false });
        return () => {
          listeners.delete(listener);
        };
      },
      async act() {
        for (const listener of listeners) {
          listener({ signedIn: true, emailVerified: false, pendingLink: false });
        }
      },
    };
    const tokens = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    });
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return syncGate;
      }
      throw new Error(`unexpected path ${requestPathname(input)}`);
    });
    const wrapper = mount(AccountGate, {
      attachTo: document.body,
      props: {
        session,
        tokens,
        client: new PolicyClient(tokens, fetchImpl, APPLICATION_ORIGIN),
        fetch: fetchImpl,
        origin: APPLICATION_ORIGIN,
      },
    });
    await flushPromises();
    const submit = wrapper.get('button[type="submit"]');
    expect(submit.attributes("disabled")).toBeUndefined();
    await wrapper.get("#account-email").setValue("user@example.test");
    await wrapper.get("#current-password").setValue("long-enough-password");
    submitEnabledControl(submit.element as HTMLButtonElement);
    await flushPromises();
    expect(wrapper.get(".account-gate").attributes("aria-busy")).toBe("true");
    for (const listener of listeners) {
      listener({ signedIn: false, emailVerified: false, pendingLink: false });
    }
    await flushPromises();
    const signedOut = wrapper.get(".account-gate");
    expect(signedOut.attributes("data-signed-in")).toBe("false");
    expect(signedOut.attributes("data-policy-state")).toBe("signed_out");
    expect(signedOut.attributes("aria-busy")).toBe("false");
    const recovered = wrapper.get('button[type="submit"]');
    expect(recovered.text()).toBe("Войти");
    expect(recovered.attributes("disabled")).toBeUndefined();
    releaseSync(jsonResponse(eligiblePolicyState()));
    await flushPromises();
    const afterStaleSync = wrapper.get(".account-gate");
    expect(afterStaleSync.attributes("data-signed-in")).toBe("false");
    expect(afterStaleSync.attributes("data-policy-state")).toBe("signed_out");
    expect(afterStaleSync.attributes("aria-busy")).toBe("false");
    expect(wrapper.get('button[type="submit"]').attributes("disabled")).toBeUndefined();
    expect(wrapper.text()).not.toContain("Проверяем доступ.");
    wrapper.unmount();
  });

  it("signs out during a pending policy sync and ignores the stale result", async () => {
    let releaseSync: (response: Response) => void = () => {};
    const syncGate = new Promise<Response>((resolve) => {
      releaseSync = resolve;
    });
    let syncCount = 0;
    const listeners = new Set<(state: SessionState) => void>();
    const session: AuthSession = {
      subscribe(listener) {
        listeners.add(listener);
        listener({ signedIn: false, emailVerified: false, pendingLink: false });
        return () => {
          listeners.delete(listener);
        };
      },
      async act(action) {
        const nextSignedIn = action !== "logout";
        for (const listener of listeners) {
          listener({
            signedIn: nextSignedIn,
            emailVerified: nextSignedIn,
            pendingLink: false,
          });
        }
      },
    };
    const tokens = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    });
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (!isAccountPolicySyncRequest(input)) {
        throw new Error(`unexpected path ${requestPathname(input)}`);
      }
      syncCount += 1;
      if (syncCount === 1) {
        return jsonResponse(eligiblePolicyState());
      }
      return syncGate;
    });
    const wrapper = mount(AccountGate, {
      attachTo: document.body,
      props: {
        session,
        tokens,
        client: new PolicyClient(tokens, fetchImpl, APPLICATION_ORIGIN),
        fetch: fetchImpl,
        origin: APPLICATION_ORIGIN,
      },
      slots: {
        default: `<div class="onboarding-probe" data-onboarding="mounted" />`,
      },
    });
    await flushPromises();
    await wrapper.get("#account-email").setValue("user@example.test");
    await wrapper.get("#current-password").setValue("long-enough-password");
    submitEnabledControl(
      wrapper.get('button[type="submit"]').element as HTMLButtonElement,
    );
    await flushPromises();
    await vi.waitFor(() => {
      expect(wrapper.find(".onboarding-probe").exists()).toBe(true);
    });
    expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe(
      "eligible",
    );
    const retry = wrapper
      .findAll(".account-gate__button")
      .find((button) => button.text() === "Проверить доступ");
    expect(retry).toBeDefined();
    expect(retry?.attributes("disabled")).toBeUndefined();
    await retry?.trigger("click");
    await flushPromises();
    expect(wrapper.find(".onboarding-probe").exists()).toBe(true);
    expect(wrapper.get(".account-gate").attributes("aria-busy")).toBe("true");
    const logout = wrapper
      .findAll(".account-gate__button")
      .find((button) => button.text() === "Выйти");
    expect(logout).toBeDefined();
    expect((logout?.element as HTMLButtonElement).disabled).toBe(false);
    await logout?.trigger("click");
    await flushPromises();
    const signedOut = wrapper.get(".account-gate");
    expect(signedOut.attributes("data-signed-in")).toBe("false");
    expect(signedOut.attributes("data-policy-state")).toBe("signed_out");
    expect(signedOut.attributes("aria-busy")).toBe("false");
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    expect(wrapper.text()).not.toContain("Проверяем доступ.");
    const recovered = wrapper.get('button[type="submit"]');
    expect(recovered.text()).toBe("Войти");
    expect(recovered.attributes("disabled")).toBeUndefined();
    releaseSync(jsonResponse(eligiblePolicyState()));
    await flushPromises();
    const afterStaleSync = wrapper.get(".account-gate");
    expect(afterStaleSync.attributes("data-signed-in")).toBe("false");
    expect(afterStaleSync.attributes("data-policy-state")).toBe("signed_out");
    expect(afterStaleSync.attributes("aria-busy")).toBe("false");
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    expect(wrapper.get('button[type="submit"]').attributes("disabled")).toBeUndefined();
    wrapper.unmount();
  });

  it("fails a stalled policy sync closed so access can be retried", async () => {
    vi.useFakeTimers();
    const fetchImpl = vi.fn<typeof fetch>(() => new Promise<Response>(() => {}));
    const wrapper = mountGate(fetchImpl);
    await flushPromises();
    expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe(
      "checking",
    );
    expect(wrapper.get(".account-gate").attributes("aria-busy")).toBe("true");
    const logout = wrapper
      .findAll(".account-gate__button")
      .find((button) => button.text() === "Выйти");
    expect(logout?.attributes("disabled")).toBeUndefined();
    await vi.advanceTimersByTimeAsync(15_000);
    await flushPromises();
    const gate = wrapper.get(".account-gate");
    expect(gate.attributes("data-signed-in")).toBe("true");
    expect(gate.attributes("aria-busy")).toBe("false");
    expect(gate.attributes("data-policy-state")).toBe("unknown");
    expect(wrapper.text()).toContain("Не удалось проверить доступ. Повторите попытку.");
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    const retry = wrapper
      .findAll(".account-gate__button")
      .find((button) => button.text() === "Проверить доступ");
    expect(retry).toBeDefined();
    expect(retry?.attributes("disabled")).toBeUndefined();
    wrapper.unmount();
  });
});

describe("AccountGate sign-out event (032 T005, FR-004)", () => {
  function eligibleFetch() {
    return vi.fn<typeof fetch>(async () => jsonResponse(eligiblePolicyState()));
  }

  it("emits signOut once when a signed-in person signs out", async () => {
    const wrapper = mountGate(eligibleFetch());
    try {
      await flushPromises();
      const logout = wrapper
        .findAll(".account-gate__button")
        .find((button) => button.text() === "Выйти");
      expect(logout).toBeDefined();
      expect(wrapper.emitted("signOut")).toBeUndefined();
      await logout!.trigger("click");
      await flushPromises();
      expect(wrapper.emitted("signOut")).toEqual([[]]);
      expect(wrapper.get("#account-title").text()).toBe("Войти в Lewo");
    } finally {
      wrapper.unmount();
    }
  });

  it("emits nothing when the session is lost without a sign-out", async () => {
    const auth = delayedSession();
    const wrapper = mountGate(eligibleFetch(), auth.session);
    try {
      auth.resolve(true);
      await flushPromises();
      expect(wrapper.get(".account-gate").attributes("data-signed-in")).toBe("true");
      auth.resolve(false);
      await flushPromises();
      expect(wrapper.get("#account-title").text()).toBe("Войти в Lewo");
      expect(wrapper.emitted("signOut")).toBeUndefined();
    } finally {
      wrapper.unmount();
    }
  });
});
