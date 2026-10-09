import { readFileSync } from "node:fs";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mount } from "@vue/test-utils";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import App from "@/App.vue";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import { createOnboardingController } from "@/features/onboarding/application/onboarding_controller";
import { createOperationIdLifecycle } from "@/features/onboarding/application/operation_id";
import {
  SCREEN_RESOLVE_PATH,
  createScreenResolveClient,
} from "@/features/onboarding/application/resolve_screen";
import { createSubmitProfileMutation } from "@/features/onboarding/application/submit_profile_mutation";
import { createLanguageProfileForm } from "@/features/onboarding/domain/language_profile_form";
import { createRendererRegistry } from "@/features/onboarding/interface/renderer/registry";
import { ACCOUNT_POLICY_SYNC_PATH } from "@/features/account/policy_client";
import {
  eligiblePolicyState,
  isAccountPolicySyncRequest,
  readPolicyFixture,
  requestPathname,
} from "../account/policy_test_support";

const APPLICATION_ORIGIN = "https://app.example.test";

function appSource(): string {
  return readFileSync("src/App.vue", "utf8");
}

function mainSource(): string {
  return readFileSync("src/main.ts", "utf8");
}

function importAndInvokeLines(source: string): string {
  return source
    .split("\n")
    .filter((line) => {
      const trimmed = line.trim();
      return (
        trimmed.startsWith("import ") ||
        trimmed.includes("navigator.serviceWorker") ||
        trimmed.includes("serviceWorker.register")
      );
    })
    .join("\n");
}

describe("App.vue and main.ts guided boot (T216)", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("composes OnboardingView and does not import a router, store, or worker module into App.vue", () => {
    const app = appSource();
    const main = mainSource();

    expect(app).toMatch(/OnboardingView/);
    expect(app).toMatch(/AccountGate/);
    expect(app).toMatch(
      /features\/onboarding\/interface\/OnboardingView\.vue/,
    );
    expect(app).toMatch(/features\/account\/AccountGate\.vue/);
    expect(app).not.toMatch(/v-if="controller \|\| authTokenProvider"/);
    expect(app).not.toMatch(/v-if="props\.controller"/);
    expect(main).toMatch(/createApp\(App\)/);
    expect(main).toMatch(/\.mount\(/);
    expect(main).toMatch(/from "\.\/App\.vue"/);
    expect(main).toContain("createAppDependencies");
    expect(main).toContain("__LEWO_EXPLICIT_AUTH_COMPOSITION__");
    expect(main).toContain("__LEWO_TEST_AUTH_TOKEN_PROVIDER__");
    expect(main).toMatch(/composition\?\.kind === "test"/);
    expect(main).toContain("FakeAuthTokenProvider");
    expect(main).not.toMatch(/import\.meta\.env/);
    expect(main).not.toMatch(/\b(localStorage|sessionStorage|indexedDB)\b/);
    expect(main).not.toMatch(/[?&]kind=/);

    const appImportsAndInvokes = importAndInvokeLines(app);
    const mainImportsAndInvokes = importAndInvokeLines(main);
    expect(appImportsAndInvokes).not.toMatch(/vue-router|pinia|vuex|redux/i);
    expect(mainImportsAndInvokes).not.toMatch(/vue-router|pinia|vuex|redux/i);
    expect(appImportsAndInvokes).not.toMatch(/register_service_worker/);
    expect(appImportsAndInvokes).not.toMatch(/service-worker/);
    expect(appImportsAndInvokes).not.toMatch(/navigator\.serviceWorker/);
    expect(appImportsAndInvokes).not.toMatch(/serviceWorker\.register/);
  });

  it("registers the hashed-shell worker from main.ts via register_service_worker (T231)", () => {
    const main = mainSource();

    expect(main).toMatch(
      /from "\.\/app\/register_service_worker"/,
    );
    expect(main).toMatch(/registerServiceWorker\(/);
    expect(main).not.toMatch(/navigator\.serviceWorker/);
    expect(main).not.toMatch(/serviceWorker\.register/);
    expect(main).not.toMatch(/from\s+["'][^"']*service-worker/);
    expect(main).not.toMatch(
      /new URL\(\s*["'][^"']*sw\.ts["']\s*,\s*import\.meta\.url/,
    );
  });

  it("renders OnboardingView from the application shell only after eligible policy sync", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return new Response(JSON.stringify(eligiblePolicyState()), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        });
      }
      return new Promise<Response>(() => {
        /* unresolved so the composed view stays in resolving */
      });
    });

    const wrapper = mount(App, {
      props: {
        authTokenProvider: new FakeAuthTokenProvider({
          kind: "valid",
          token: FAKE_AUTH_TOKEN,
        }),
        fetch: fetchImpl,
        origin: APPLICATION_ORIGIN,
      },
    });

    expect(wrapper.get(".app__title").text()).toBe("Lewo");
    expect(wrapper.find(".onboarding-view").exists()).toBe(false);
    await vi.waitFor(() => {
      expect(wrapper.find(".onboarding-view").exists()).toBe(true);
    });
    expect(wrapper.get(".onboarding-view").attributes("data-phase")).toBe(
      "resolving",
    );
    expect(wrapper.get(".onboarding-view__status").text()).toBe(
      "Loading onboarding.",
    );
    const paths = fetchImpl.mock.calls.map(([input]) => requestPathname(input ?? ""));
    expect(paths[0]).toBe(ACCOUNT_POLICY_SYNC_PATH);
    expect(paths.includes(SCREEN_RESOLVE_PATH)).toBe(true);
    expect(paths.indexOf(SCREEN_RESOLVE_PATH)).toBeGreaterThan(
      paths.indexOf(ACCOUNT_POLICY_SYNC_PATH),
    );
    wrapper.unmount();
  });

  it("does not mount an injected onboarding controller before eligible policy sync (FR-011, AC-US1)", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return new Response(
          JSON.stringify(
            readPolicyFixture("states/consent-required-unverified.json"),
          ),
          {
            status: 200,
            headers: { "Content-Type": "application/json" },
          },
        );
      }
      throw new Error(`onboarding must not run: ${requestPathname(input ?? "")}`);
    });
    const tokens = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    });
    const api = new AuthenticatedApiClient({
      auth: tokens,
      fetch: fetchImpl,
      origin: APPLICATION_ORIGIN,
    });
    const operationIds = createOperationIdLifecycle();
    const controller = createOnboardingController({
      resolve: createScreenResolveClient(api),
      submit: createSubmitProfileMutation(api, operationIds),
      operationIds,
      form: createLanguageProfileForm(),
      registry: createRendererRegistry(),
    });
    const wrapper = mount(App, {
      props: {
        controller,
        authTokenProvider: tokens,
        fetch: fetchImpl,
        origin: APPLICATION_ORIGIN,
      },
    });

    await vi.waitFor(() => {
      expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe(
        "consent_required",
      );
    });
    expect(wrapper.find(".onboarding-view").exists()).toBe(false);
    expect(controller.getSnapshot().phase).toBe("resolving");
    expect(
      fetchImpl.mock.calls.some(
        ([input]) => requestPathname(input ?? "") === SCREEN_RESOLVE_PATH,
      ),
    ).toBe(false);
    wrapper.unmount();
  });
});
