/**
 * Provider collision/linking, cancellation, logout/account race, and offline
 * redaction (T020; FR-001, FR-011, FR-014; SC-004; FM-007).
 *
 * Session snapshots stay provider-neutral. Account-policy and auth material
 * stay out of Web Storage, IndexedDB, and the service-worker Cache API.
 */
import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount, type VueWrapper } from "@vue/test-utils";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import {
  AuthFlowError,
  type AuthAction,
  type AuthSession,
  type SessionState,
} from "@/app/auth/auth_session";
import AccountGate from "@/features/account/AccountGate.vue";
import { PolicyClient } from "@/features/account/policy_client";
import {
  isHashedStaticShellRequest,
  respondWithHashedStaticShell,
  type HashedStaticShellCacheStorage,
} from "@/service-worker/sw";
import {
  eligiblePolicyState,
  isAccountPolicySyncRequest,
  readPolicyFixture,
  requestPathname,
} from "./policy_test_support";

const APPLICATION_ORIGIN = "https://app.example.test";
const SECRET = "link-password-secret";
const TOKEN = "synthetic-collision-token";
const DIGEST = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PRIOR_VERSION = "test-terms-1";

const SIGNED_OUT: SessionState = {
  signedIn: false,
  emailVerified: false,
  pendingLink: false,
};

type RecordedAct = {
  action: AuthAction;
  email: string;
  password: string;
};

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json", "Cache-Control": "no-store" },
  });
}

function controllableSession(initial: SessionState = SIGNED_OUT) {
  const listeners = new Set<(state: SessionState) => void>();
  const acts: RecordedAct[] = [];
  let impl: (action: AuthAction, email: string, password: string) => Promise<void> =
    async () => {};

  const session: AuthSession = {
    subscribe(listener) {
      listeners.add(listener);
      listener(initial);
      return () => {
        listeners.delete(listener);
      };
    },
    async act(action, email = "", password = "") {
      acts.push({ action, email, password });
      await impl(action, email, password);
    },
  };

  return {
    session,
    acts,
    setImpl(next: typeof impl) {
      impl = next;
    },
    emit(state: SessionState) {
      for (const listener of listeners) {
        listener(state);
      }
    },
  };
}

function button(wrapper: VueWrapper, label: string) {
  return wrapper
    .findAll(".account-gate__button")
    .find((candidate) => candidate.text() === label);
}

function submitForm(wrapper: VueWrapper): void {
  const submit = wrapper.get('button[type="submit"]');
  expect(submit.attributes("disabled")).toBeUndefined();
  const form = (submit.element as HTMLButtonElement).form;
  expect(form).not.toBeNull();
  // requestSubmit() does nothing for a form outside the document (HTML spec, jsdom >= 31.1).
  expect(form!.isConnected).toBe(true);
  form!.requestSubmit(submit.element as HTMLButtonElement);
}

function mountGate(
  control: ReturnType<typeof controllableSession>,
  fetchImpl: typeof fetch,
) {
  const tokens = new FakeAuthTokenProvider({
    kind: "valid",
    token: FAKE_AUTH_TOKEN,
  });
  return mount(AccountGate, {
    attachTo: document.body,
    props: {
      session: control.session,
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

function assertNoSensitiveMarkup(wrapper: VueWrapper): void {
  const markup = wrapper.html();
  expect(markup).not.toContain(SECRET);
  expect(markup).not.toContain(TOKEN);
  expect(markup).not.toContain(DIGEST);
  expect(markup).not.toContain(FAKE_AUTH_TOKEN);
  expect(markup).not.toContain("auth/");
}

describe("account collision, cancellation, race, and offline redaction", () => {
  let setItem: ReturnType<typeof vi.spyOn>;
  let indexedDbOpen: ReturnType<typeof vi.fn>;
  let cachesOpen: ReturnType<typeof vi.fn>;
  const consoleMessages: string[] = [];
  const consoleMethods = ["debug", "info", "log", "warn", "error"] as const;
  const originalConsole = new Map<(typeof consoleMethods)[number], (...args: unknown[]) => void>();

  beforeEach(() => {
    consoleMessages.length = 0;
    setItem = vi.spyOn(Storage.prototype, "setItem");
    indexedDbOpen = vi.fn(() => {
      throw new Error("indexedDB.open");
    });
    cachesOpen = vi.fn(async () => {
      throw new Error("caches.open");
    });
    Object.defineProperty(globalThis, "indexedDB", {
      configurable: true,
      value: { open: indexedDbOpen, deleteDatabase: indexedDbOpen },
    });
    Object.defineProperty(globalThis, "caches", {
      configurable: true,
      value: { open: cachesOpen, match: cachesOpen },
    });
    for (const method of consoleMethods) {
      originalConsole.set(method, console[method]);
      console[method] = (...args: unknown[]) => {
        consoleMessages.push(args.map((part) => String(part)).join(" "));
      };
    }
  });

  afterEach(() => {
    for (const method of consoleMethods) {
      const original = originalConsole.get(method);
      if (original !== undefined) {
        console[method] = original;
      }
    }
    originalConsole.clear();
    vi.restoreAllMocks();
  });

  function assertOfflineRedaction(): void {
    expect(setItem).not.toHaveBeenCalled();
    expect(indexedDbOpen).not.toHaveBeenCalled();
    expect(cachesOpen).not.toHaveBeenCalled();
    const captured = consoleMessages.join("\n");
    expect(captured).not.toContain(SECRET);
    expect(captured).not.toContain(TOKEN);
    expect(captured).not.toContain(DIGEST);
    expect(captured).not.toContain(FAKE_AUTH_TOKEN);
  }

  it("requires existing-account proof and an explicit link without merging", async () => {
    const control = controllableSession();
    control.setImpl(async (action) => {
      if (action === "google") {
        control.emit(SIGNED_OUT);
        control.emit({ ...SIGNED_OUT, pendingLink: true });
        throw new AuthFlowError("collision");
      }
      if (action === "signIn") {
        control.emit({
          signedIn: true,
          emailVerified: true,
          pendingLink: true,
        });
      }
      if (action === "completeLink") {
        control.emit({
          signedIn: true,
          emailVerified: true,
          pendingLink: false,
        });
      }
    });
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return jsonResponse(readPolicyFixture("states/consent-required-unverified.json"));
      }
      throw new Error(`unexpected path ${requestPathname(input)}`);
    });
    const wrapper = mountGate(control, fetchImpl);
    await flushPromises();
    await wrapper.get("#account-email").setValue("owner@example.com");
    await wrapper.get("#current-password").setValue(SECRET);

    await button(wrapper, "Войти через Google")?.trigger("click");
    await flushPromises();

    expect(wrapper.get("#account-title").text()).toBe("Подтвердите существующий аккаунт");
    expect(wrapper.text()).toContain("Аккаунты не объединяются автоматически.");
    expect(wrapper.text()).toContain(
      "Создание нового аккаунта и повторный вход через Google сейчас недоступны.",
    );
    expect(button(wrapper, "Войти через Google")).toBeUndefined();
    expect(button(wrapper, "Регистрация")).toBeUndefined();
    expect(wrapper.get("#current-password").element).toHaveProperty("value", "");
    assertNoSensitiveMarkup(wrapper);
    expect(control.acts.map((entry) => entry.action)).toEqual(["google"]);

    await wrapper.get("#current-password").setValue(SECRET);
    submitForm(wrapper);
    await flushPromises();
    await vi.waitFor(() => {
      expect(wrapper.get(".account-gate").attributes("aria-busy")).toBe("false");
    });
    expect(control.acts.at(-1)).toMatchObject({
      action: "signIn",
      email: "owner@example.com",
    });
    expect(control.acts.at(-1)?.password).toBe(SECRET);
    expect(wrapper.get("#account-title").text()).toBe("Подтвердите привязку Google");
    expect(wrapper.text()).toContain("не объединяет аккаунты");
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    expect(button(wrapper, "Привязать Google")).toBeUndefined();

    const confirm = button(wrapper, "Подтвердить привязку Google к этому аккаунту");
    expect(confirm).toBeDefined();
    await confirm?.trigger("click");
    await flushPromises();
    expect(control.acts.at(-1)?.action).toBe("completeLink");
    expect(wrapper.text()).toContain("Способ входа добавлен к этому аккаунту.");
    expect(wrapper.get("#account-title").text()).toBe("Ваш аккаунт");
    assertNoSensitiveMarkup(wrapper);
    assertOfflineRedaction();
    wrapper.unmount();
  });

  it("cancels an in-progress proof without keeping the password", async () => {
    let releaseLogout: () => void = () => {};
    const control = controllableSession();
    control.setImpl(async (action) => {
      if (action === "google") {
        control.emit({ ...SIGNED_OUT, pendingLink: true });
        throw new AuthFlowError("collision");
      }
      if (action === "logout") {
        await new Promise<void>((resolve) => {
          releaseLogout = resolve;
        });
        control.emit(SIGNED_OUT);
      }
    });
    const fetchImpl = vi.fn<typeof fetch>(async () => {
      throw new Error("policy sync must not run before an owned session");
    });
    const wrapper = mountGate(control, fetchImpl);
    await flushPromises();
    await button(wrapper, "Войти через Google")?.trigger("click");
    await flushPromises();
    await wrapper.get("#current-password").setValue(SECRET);

    const cancel = button(wrapper, "Отменить привязку");
    expect(cancel).toBeDefined();
    await cancel?.trigger("click");
    await flushPromises();

    expect(wrapper.get("#current-password").element).toHaveProperty("value", "");
    expect(wrapper.get(".account-gate").attributes("data-signed-in")).toBe("false");
    assertNoSensitiveMarkup(wrapper);

    releaseLogout();
    await flushPromises();
    expect(wrapper.text()).toContain("Привязка отменена. Можно войти снова.");
    expect(wrapper.get("#account-title").text()).toBe("Войти в Lewo");
    expect(button(wrapper, "Войти через Google")).toBeDefined();
    assertNoSensitiveMarkup(wrapper);
    assertOfflineRedaction();
    wrapper.unmount();
  });

  it("shows safe cancellation and failure guidance without provider payloads", async () => {
    const cases = [
      {
        code: "cancelled" as const,
        text: "Вход отменён. Можно повторить попытку.",
      },
      {
        code: "retry" as const,
        text: "Действие временно недоступно. Повторите попытку позже.",
      },
      {
        code: "link_failed" as const,
        text: "Этот способ входа уже используется. Привязка не выполнена.",
      },
      {
        code: "invalid" as const,
        text: "Не удалось выполнить действие. Проверьте данные или повторите позже.",
      },
    ];
    const control = controllableSession();
    let next: AuthFlowError | Error = new AuthFlowError("cancelled");
    control.setImpl(async () => {
      throw next;
    });
    const fetchImpl = vi.fn<typeof fetch>(async () => {
      throw new Error("policy sync must not run for a failed sign-in");
    });
    const wrapper = mountGate(control, fetchImpl);
    await flushPromises();

    for (const entry of cases) {
      next = new AuthFlowError(entry.code);
      await wrapper.get("#current-password").setValue(SECRET);
      await button(wrapper, "Войти через Google")?.trigger("click");
      await flushPromises();
      expect(wrapper.get("#account-feedback").text()).toContain(entry.text);
      expect(wrapper.get("#account-feedback").attributes("role")).toBe("alert");
      expect(wrapper.get("#current-password").element).toHaveProperty("value", "");
      assertNoSensitiveMarkup(wrapper);
    }

    next = new Error(`auth/internal password=${SECRET} token=${TOKEN} digest=${DIGEST}`);
    await wrapper.get("#account-email").setValue("owner@example.com");
    await wrapper.get("#current-password").setValue(SECRET);
    submitForm(wrapper);
    await flushPromises();
    expect(wrapper.get("#account-feedback").text()).toContain(
      "Не удалось выполнить действие. Проверьте данные или повторите позже.",
    );
    expect(wrapper.get("#account-email").attributes("aria-invalid")).toBe("true");
    expect(wrapper.get("#current-password").attributes("aria-invalid")).toBe("true");
    expect(wrapper.get("#current-password").element).toHaveProperty("value", "");
    assertNoSensitiveMarkup(wrapper);
    expect(wrapper.get("#account-feedback").text()).not.toContain("owner@example.com");
    expect(wrapper.get("#account-feedback").text()).not.toContain(SECRET);
    expect(control.acts.at(-1)?.action).toBe("signIn");
    assertOfflineRedaction();
    wrapper.unmount();
  });

  it("hides the prior account immediately on logout and ignores the stale sync", async () => {
    let releaseRetry: (response: Response) => void = () => {};
    let releaseLogout: () => void = () => {};
    let syncCount = 0;
    const control = controllableSession();
    control.setImpl(async (action) => {
      if (action === "signIn") {
        control.emit({
          signedIn: true,
          emailVerified: true,
          pendingLink: false,
        });
      }
      if (action === "logout") {
        await new Promise<void>((resolve) => {
          releaseLogout = resolve;
        });
        control.emit(SIGNED_OUT);
      }
    });
    const fetchImpl = vi.fn<typeof fetch>(async (input, init) => {
      if (!isAccountPolicySyncRequest(input)) {
        throw new Error(`unexpected path ${requestPathname(input)}`);
      }
      expect(init?.cache).toBe("no-store");
      expect(new Headers(init?.headers).get("Authorization")).toBe(
        `Bearer ${FAKE_AUTH_TOKEN}`,
      );
      syncCount += 1;
      if (syncCount === 1) {
        return jsonResponse(eligiblePolicyState());
      }
      return new Promise<Response>((resolve) => {
        releaseRetry = resolve;
      });
    });
    const wrapper = mountGate(control, fetchImpl);
    await flushPromises();
    await wrapper.get("#account-email").setValue("owner@example.com");
    await wrapper.get("#current-password").setValue(SECRET);
    submitForm(wrapper);
    await flushPromises();
    await vi.waitFor(() => {
      expect(wrapper.find(".onboarding-probe").exists()).toBe(true);
    });

    await button(wrapper, "Проверить доступ")?.trigger("click");
    await flushPromises();
    await wrapper.get("#new-password").setValue(SECRET);
    expect(wrapper.get(".account-gate").attributes("aria-busy")).toBe("true");

    await button(wrapper, "Выйти")?.trigger("click");
    await flushPromises();

    const signedOut = wrapper.get(".account-gate");
    expect(signedOut.attributes("data-signed-in")).toBe("false");
    expect(signedOut.attributes("data-policy-state")).toBe("signed_out");
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    expect(wrapper.text()).not.toContain(PRIOR_VERSION);
    expect(wrapper.get("#current-password").element).toHaveProperty("value", "");
    assertNoSensitiveMarkup(wrapper);

    releaseLogout();
    releaseRetry(jsonResponse(eligiblePolicyState()));
    await flushPromises();
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    expect(wrapper.get(".account-gate").attributes("data-signed-in")).toBe("false");
    expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe("signed_out");
    assertNoSensitiveMarkup(wrapper);
    assertOfflineRedaction();
    wrapper.unmount();
  });

  it("hides the prior policy partition when the signed-in account changes", async () => {
    let releaseNext: (response: Response) => void = () => {};
    let syncCount = 0;
    const control = controllableSession();
    control.setImpl(async (action) => {
      if (action === "signIn") {
        control.emit({
          signedIn: true,
          emailVerified: true,
          pendingLink: false,
        });
      }
    });
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (!isAccountPolicySyncRequest(input)) {
        throw new Error(`unexpected path ${requestPathname(input)}`);
      }
      syncCount += 1;
      if (syncCount === 1) {
        return jsonResponse(
          readPolicyFixture("states/consent-required-missing-evidence.json"),
        );
      }
      return new Promise<Response>((resolve) => {
        releaseNext = resolve;
      });
    });
    const wrapper = mountGate(control, fetchImpl);
    await flushPromises();
    await wrapper.get("#account-email").setValue("owner@example.com");
    await wrapper.get("#current-password").setValue(SECRET);
    submitForm(wrapper);
    await flushPromises();
    await vi.waitFor(() => {
      expect(wrapper.text()).toContain(PRIOR_VERSION);
    });

    control.emit({
      signedIn: true,
      emailVerified: false,
      pendingLink: false,
    });
    await flushPromises();

    expect(wrapper.text()).not.toContain(PRIOR_VERSION);
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe("checking");
    assertNoSensitiveMarkup(wrapper);

    releaseNext(jsonResponse(readPolicyFixture("states/consent-required-unverified.json")));
    await flushPromises();
    expect(wrapper.text()).not.toContain(PRIOR_VERSION);
    expect(wrapper.text()).toContain("Для доступа необходимо подтвердить email.");
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    expect(wrapper.html()).not.toContain(DIGEST);
    assertOfflineRedaction();
    wrapper.unmount();
  });

  it("ignores a stale policy response from the previous signed-in account", async () => {
    let releaseFirst: (response: Response) => void = () => {};
    let releaseSecond: (response: Response) => void = () => {};
    let syncCount = 0;
    const control = controllableSession();
    control.setImpl(async (action) => {
      if (action === "signIn") {
        control.emit({
          signedIn: true,
          emailVerified: true,
          pendingLink: false,
        });
      }
    });
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (!isAccountPolicySyncRequest(input)) {
        throw new Error(`unexpected path ${requestPathname(input)}`);
      }
      syncCount += 1;
      if (syncCount === 1) {
        return new Promise<Response>((resolve) => {
          releaseFirst = resolve;
        });
      }
      return new Promise<Response>((resolve) => {
        releaseSecond = resolve;
      });
    });
    const wrapper = mountGate(control, fetchImpl);
    await flushPromises();
    await wrapper.get("#account-email").setValue("owner@example.com");
    await wrapper.get("#current-password").setValue(SECRET);
    submitForm(wrapper);
    await flushPromises();
    expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe("checking");

    control.emit({
      signedIn: true,
      emailVerified: true,
      pendingLink: false,
    });
    await flushPromises();
    releaseFirst(
      jsonResponse(readPolicyFixture("states/consent-required-missing-evidence.json")),
    );
    await flushPromises();
    expect(wrapper.text()).not.toContain(PRIOR_VERSION);
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe("checking");

    releaseSecond(jsonResponse(readPolicyFixture("states/consent-required-unverified.json")));
    await flushPromises();
    expect(wrapper.text()).not.toContain(PRIOR_VERSION);
    expect(wrapper.text()).toContain("Для доступа необходимо подтвердить email.");
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    assertNoSensitiveMarkup(wrapper);
    assertOfflineRedaction();
    wrapper.unmount();
  });

  it("clears a typed password when the session signs out without a logout click", async () => {
    const control = controllableSession();
    control.setImpl(async (action) => {
      if (action === "signIn") {
        control.emit({
          signedIn: true,
          emailVerified: true,
          pendingLink: false,
        });
      }
    });
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return jsonResponse(readPolicyFixture("states/consent-required-unverified.json"));
      }
      throw new Error(`unexpected path ${requestPathname(input)}`);
    });
    const wrapper = mountGate(control, fetchImpl);
    await flushPromises();
    await wrapper.get("#account-email").setValue("owner@example.com");
    await wrapper.get("#current-password").setValue(SECRET);
    submitForm(wrapper);
    await flushPromises();
    await vi.waitFor(() => {
      expect(wrapper.get(".account-gate").attributes("aria-busy")).toBe("false");
    });
    await wrapper.get("#new-password").setValue(SECRET);

    control.emit(SIGNED_OUT);
    await flushPromises();

    expect(wrapper.get(".account-gate").attributes("data-signed-in")).toBe("false");
    expect(wrapper.get("#current-password").element).toHaveProperty("value", "");
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    assertNoSensitiveMarkup(wrapper);
    assertOfflineRedaction();
    wrapper.unmount();
  });

  it("keeps account-policy responses out of the service-worker cache", async () => {
    const entries = new Map<string, string>();
    const cacheStorage: HashedStaticShellCacheStorage = {
      async open() {
        return {
          async match() {
            return undefined;
          },
          async put(request, response) {
            entries.set(request.url, await response.clone().text());
          },
        };
      },
      async keys() {
        return [];
      },
      async delete() {
        return false;
      },
    };
    const body = JSON.stringify({
      email: "owner@example.com",
      token: TOKEN,
      digest: DIGEST,
      password: SECRET,
    });
    const request = new Request(`${APPLICATION_ORIGIN}/api/v1/account-policy/sync`, {
      method: "POST",
      headers: {
        Authorization: `Bearer ${TOKEN}`,
        "Content-Type": "application/json",
        "Cache-Control": "no-store",
      },
      body,
    });
    const fetchImpl = vi.fn<typeof fetch>(async () =>
      new Response(body, {
        status: 200,
        headers: {
          "Content-Type": "application/json",
          "Cache-Control": "no-store",
        },
      }),
    );

    expect(isHashedStaticShellRequest(request, APPLICATION_ORIGIN)).toBe(false);
    const response = await respondWithHashedStaticShell(request, {
      origin: APPLICATION_ORIGIN,
      cacheStorage,
      fetch: fetchImpl,
    });

    expect(fetchImpl).toHaveBeenCalledTimes(1);
    expect(await response.text()).toContain(TOKEN);
    expect(entries.size).toBe(0);
    expect(cachesOpen).not.toHaveBeenCalled();
    assertOfflineRedaction();
  });

  it("does not persist auth or policy material from the account gate sources", () => {
    const accountGate = readFileSync("src/features/account/AccountGate.vue", "utf8");
    const session = readFileSync("src/app/auth/firebase_auth_session.ts", "utf8");
    const policyClient = readFileSync("src/features/account/policy_client.ts", "utf8");
    for (const source of [accountGate, session, policyClient]) {
      expect(source).not.toMatch(/\b(localStorage|sessionStorage)\s*\./);
      expect(source).not.toMatch(/\bindexedDB\s*\./);
      expect(source).not.toMatch(/\bcaches\s*\./);
      expect(source).not.toMatch(/from\s+["']idb["']/);
      expect(source).not.toMatch(/offline_store/);
    }
    expect(session).not.toMatch(/\bdeleteUser\b/);
    expect(session).not.toMatch(/\bfetchSignInMethodsForEmail\b/);
  });
});
