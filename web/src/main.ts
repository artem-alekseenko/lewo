/**
 * Vue application entry (T190/T216).
 *
 * Mounts `App.vue`, which composes `OnboardingView`. This module MUST NOT
 * import or invoke a service worker; that registration is deferred until the
 * dedicated module exists (plan Delivery, ADR-0006).
 */
import { createApp } from "vue";
import App from "./App.vue";

const mountRoot = document.getElementById("app");
if (mountRoot === null) {
  throw new Error("Missing Vue mount root #app");
}

createApp(App).mount(mountRoot);
