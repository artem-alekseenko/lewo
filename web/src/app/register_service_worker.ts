/**
 * First-party hashed-static-shell service-worker registration (T230).
 *
 * ADR-0005: register only the T229 worker that caches versioned,
 * content-hashed application shell assets. This module does not cache
 * authenticated API responses or tokens, does not perform profile
 * mutations, and does not use Background Sync (reconnect stays in
 * application code).
 *
 * The compiled worker is served at `/sw.js` so the browser default max
 * scope is the application root. A Vite hashed module-asset URL is
 * emitted under `/assets/` and cannot control the page at `/`.
 * Callers (T231) invoke this after the module exists; this file does
 * not import Vue, IndexedDB, the API client, or the worker module.
 */

/** Root-relative compiled worker filename (not a hashed `/assets/*` URL). */
export const HASHED_STATIC_SHELL_SERVICE_WORKER_FILE_NAME = "sw.js";

/** Public script path whose default max scope is `/`. */
export const HASHED_STATIC_SHELL_SERVICE_WORKER_SCRIPT_PATH =
  `/${HASHED_STATIC_SHELL_SERVICE_WORKER_FILE_NAME}` as const;

/** Registration scope that includes the application page and hashed shell. */
export const HASHED_STATIC_SHELL_SERVICE_WORKER_SCOPE = "/" as const;

export type HashedStaticShellServiceWorkerRegistrationOptions = {
  readonly type: "module";
  readonly scope: typeof HASHED_STATIC_SHELL_SERVICE_WORKER_SCOPE;
};

export const HASHED_STATIC_SHELL_SERVICE_WORKER_REGISTRATION_OPTIONS: HashedStaticShellServiceWorkerRegistrationOptions =
  Object.freeze({
    type: "module",
    scope: HASHED_STATIC_SHELL_SERVICE_WORKER_SCOPE,
  });

export type ServiceWorkerRegistrationHost = Pick<
  ServiceWorkerContainer,
  "register"
>;

function pageOrigin(): string | undefined {
  if (typeof location === "undefined") {
    return undefined;
  }
  const origin = location.origin;
  if (origin === "" || origin === "null") {
    return undefined;
  }
  return origin;
}

/**
 * Absolute URL of the compiled first-party worker at the application root.
 * Resolves against the page origin so Vite never treats the worker as a
 * hashed `/assets/*` module URL.
 */
export function hashedStaticShellServiceWorkerScriptUrl(
  origin: string = pageOrigin() ?? "http://127.0.0.1",
): URL {
  return new URL(HASHED_STATIC_SHELL_SERVICE_WORKER_SCRIPT_PATH, origin);
}

function navigatorServiceWorker():
  | ServiceWorkerRegistrationHost
  | undefined {
  if (typeof navigator === "undefined" || !("serviceWorker" in navigator)) {
    return undefined;
  }
  const candidate = navigator.serviceWorker;
  if (candidate === undefined || typeof candidate.register !== "function") {
    return undefined;
  }
  return candidate;
}

/**
 * Register the T229 hashed-static-shell worker as an ES module with root
 * scope. Missing Service Worker support is a no-op so unsupported
 * browsers still run the application. Credentials are never passed to
 * the worker.
 */
export async function registerServiceWorker(
  serviceWorker?: ServiceWorkerRegistrationHost,
): Promise<ServiceWorkerRegistration | undefined> {
  const container = serviceWorker ?? navigatorServiceWorker();
  if (container === undefined) {
    return undefined;
  }
  return container.register(
    HASHED_STATIC_SHELL_SERVICE_WORKER_SCRIPT_PATH,
    HASHED_STATIC_SHELL_SERVICE_WORKER_REGISTRATION_OPTIONS,
  );
}
