/**
 * Vue application entry (T190/T216/T231).
 *
 * Mounts `App.vue`, which composes `OnboardingView`. After the T230
 * registration module exists, this entry registers the first-party
 * hashed-static-shell worker through that module (ADR-0005). Direct
 * Service Worker API calls, worker-module imports, and credential
 * caching stay out of this file.
 *
 * T222 Playwright e2e is an explicit `createAppDependencies({ kind: "test" })`
 * caller (T188/T193). Production boot omits composition and keeps RV-SEC-010
 * production Firebase selection. The window seam is never read from Vite mode,
 * public env, query parameters, or storage.
 */
import { createApp } from "vue";
import App from "./App.vue";
import { createAppDependencies, type AuthComposition } from "./app/di";
import { registerServiceWorker } from "./app/register_service_worker";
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
void registerServiceWorker();
