import { readFileSync } from "node:fs";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mount } from "@vue/test-utils";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import App from "@/App.vue";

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
    expect(app).toMatch(
      /features\/onboarding\/interface\/OnboardingView\.vue/,
    );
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

  it("renders OnboardingView from the application shell", async () => {
    const fetchImpl = vi.fn<typeof fetch>(
      () =>
        new Promise<Response>(() => {
          /* unresolved so the composed view stays in resolving */
        }),
    );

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
    expect(wrapper.get(".onboarding-view").attributes("data-phase")).toBe(
      "resolving",
    );
    expect(wrapper.get(".onboarding-view__status").text()).toBe(
      "Loading onboarding.",
    );
    await vi.waitFor(() => {
      expect(fetchImpl).toHaveBeenCalled();
    });
    wrapper.unmount();
  });
});
