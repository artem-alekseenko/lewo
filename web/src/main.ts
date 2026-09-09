/**
 * Vue application entry (T190/T216).
 *
 * Mounts `App.vue`, which composes `OnboardingView`. This module MUST NOT
 * import or invoke a service worker; that registration is deferred until the
 * dedicated module exists (plan Delivery, ADR-0006).
 *
 * T222 Playwright e2e is an explicit `createAppDependencies({ kind: "test" })`
 * caller (T188/T193). Production boot omits composition and keeps RV-SEC-010
 * production Firebase selection. The window seam is never read from Vite mode,
 * public env, query parameters, or storage.
 */
import { createApp } from "vue";
import App from "./App.vue";
import { createAppDependencies, type AuthComposition } from "./app/di";
import type { AuthTokenProvider } from "./app/auth/auth_token_provider";

declare global {
  interface Window {
    __LEWO_EXPLICIT_AUTH_COMPOSITION__?: AuthComposition;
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

const app =
  authTokenProvider === undefined
    ? createApp(App)
    : createApp(App, { authTokenProvider });
app.mount(mountRoot);
