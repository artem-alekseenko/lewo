/**
 * Vue application entry (T190/T216/T231).
 *
 * Mounts `App.vue`, which composes `OnboardingView`. After the T230
 * registration module exists, this entry registers the first-party
 * hashed-static-shell worker through that module (ADR-0005). Direct
 * Service Worker API calls, worker-module imports, and credential
 * caching stay out of this file.
 *
 * T222/T234 Playwright e2e is an explicit `createAppDependencies({ kind: "test" })`
 * caller (T188/T193). Production boot omits composition and keeps RV-SEC-010
 * production Firebase selection. The window seam is never read from Vite mode,
 * public env, query parameters, or storage.
 *
 * T234 reconnect/token-pause e2e needs the live T188 FakeAuthTokenProvider so
 * the same mounted partition can expire or switch tokens without a reload
 * (reload would drop the open `(AccountBindingId, OnboardingSessionId)` handle).
 * The provider is published only for explicit `kind: "test"` composition.
 */
import { createApp } from "vue";
import App from "./App.vue";
import { createAppDependencies, type AuthComposition } from "./app/di";
import { registerServiceWorker } from "./app/register_service_worker";
import type { AuthTokenProvider } from "./app/auth/auth_token_provider";
import { FakeAuthTokenProvider } from "./app/auth/fake_auth_token_provider";

declare global {
  interface Window {
    __LEWO_EXPLICIT_AUTH_COMPOSITION__?: AuthComposition;
    __LEWO_TEST_AUTH_TOKEN_PROVIDER__?: FakeAuthTokenProvider;
  }
}

const mountRoot = document.getElementById("app");
if (mountRoot === null) {
  throw new Error("Missing Vue mount root #app");
}

const composition = window.__LEWO_EXPLICIT_AUTH_COMPOSITION__;
const authTokenProvider: AuthTokenProvider | undefined =
  composition === undefined
    ? undefined
    : createAppDependencies(composition).authTokenProvider;

if (
  composition?.kind === "test" &&
  authTokenProvider instanceof FakeAuthTokenProvider
) {
  window.__LEWO_TEST_AUTH_TOKEN_PROVIDER__ = authTokenProvider;
} else {
  delete window.__LEWO_TEST_AUTH_TOKEN_PROVIDER__;
}

const app =
  authTokenProvider === undefined
    ? createApp(App)
    : createApp(App, { authTokenProvider });
app.mount(mountRoot);
void registerServiceWorker();
