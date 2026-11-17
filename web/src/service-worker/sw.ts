/**
 * First-party service worker (T229).
 *
 * ADR-0005 / FR-OFF-001: cache only versioned, content-hashed static
 * application shell assets. Never cache authenticated API responses or
 * tokens. Do not perform profile mutations. Do not use Background Sync;
 * reconnection is application-managed (ADR-0005).
 *
 * Registration is deferred to `register_service_worker.ts` (T230). This
 * module does not import Vue, IndexedDB, or the API client.
 */

/**
 * Versioned Cache API namespace owned by this worker. Activation may
 * delete only obsolete buckets whose names start with this prefix.
 */
export const HASHED_STATIC_SHELL_CACHE_PREFIX = "lewo-hashed-static-shell-";

/** Current Cache API bucket for hashed Vite shell assets only. */
export const HASHED_STATIC_SHELL_CACHE_NAME = `${HASHED_STATIC_SHELL_CACHE_PREFIX}v1`;

/**
 * Vite production filenames: `/assets/{name}-{hash}.{ext}` with an 8+
 * character content hash (plan Delivery hashed Vue assets).
 */
const HASHED_STATIC_SHELL_PATH =
  /^\/assets\/[A-Za-z0-9._-]+-[A-Za-z0-9_-]{8,}\.[a-z0-9]+$/;

const HASHED_STATIC_SHELL_EXTENSIONS = new Set([
  ".js",
  ".css",
  ".woff",
  ".woff2",
  ".svg",
  ".png",
  ".jpg",
  ".jpeg",
  ".webp",
  ".avif",
]);

const FORBIDDEN_RESPONSE_CONTENT_TYPE = /html|json|jwt|xml|text\/plain/i;

export type HashedStaticShellCache = {
  match(request: Request): Promise<Response | undefined>;
  put(request: Request, response: Response): Promise<void>;
};

export type HashedStaticShellCacheStorage = {
  open(cacheName: string): Promise<HashedStaticShellCache>;
  keys(): Promise<string[]>;
  delete(cacheName: string): Promise<boolean>;
};

export type HashedStaticShellWorkerScope = {
  readonly location: { readonly origin: string };
  readonly caches: HashedStaticShellCacheStorage;
  readonly clients: { claim(): Promise<void> };
  skipWaiting(): Promise<void>;
  addEventListener(
    type: "install" | "activate" | "fetch" | string,
    listener: (event: Event) => void,
  ): void;
};

export type HashedStaticShellFetchDeps = {
  readonly origin: string;
  readonly cacheStorage: HashedStaticShellCacheStorage;
  readonly fetch: typeof fetch;
};

function extensionOf(pathname: string): string {
  const dot = pathname.lastIndexOf(".");
  if (dot < 0) {
    return "";
  }
  return pathname.slice(dot);
}

function parseRequestUrl(request: Request): URL | undefined {
  try {
    return new URL(request.url);
  } catch {
    return undefined;
  }
}

/**
 * True only for same-origin Vite content-hashed static shell asset URLs.
 * Query strings are rejected so tokens cannot ride on a hashed path.
 */
export function isHashedStaticShellAssetUrl(
  url: URL,
  pageOrigin: string,
): boolean {
  if (url.origin !== pageOrigin) {
    return false;
  }
  if (url.search !== "") {
    return false;
  }
  if (!HASHED_STATIC_SHELL_PATH.test(url.pathname)) {
    return false;
  }
  return HASHED_STATIC_SHELL_EXTENSIONS.has(extensionOf(url.pathname));
}

/**
 * Fail-closed request gate: GET, no Authorization header, hashed shell URL.
 */
export function isHashedStaticShellRequest(
  request: Request,
  pageOrigin: string,
): boolean {
  if (request.method !== "GET") {
    return false;
  }
  if (request.headers.has("Authorization")) {
    return false;
  }
  const url = parseRequestUrl(request);
  if (url === undefined) {
    return false;
  }
  return isHashedStaticShellAssetUrl(url, pageOrigin);
}

/**
 * Cache key is the hashed URL only so Cookie / Authorization never enter
 * the Cache API.
 */
export function hashedStaticShellCacheKey(request: Request): Request {
  return new Request(request.url, { method: "GET" });
}

/**
 * `fetch` is a Web IDL operation on the worker global. Calling it as a
 * method of the dependency object sets that object as the receiver and
 * throws TypeError: Illegal invocation, so a cache miss never loads.
 * Invoke the same function with the worker global as its receiver.
 */
function invokeNetworkFetch(
  fetchImpl: typeof fetch,
  request: Request,
): Promise<Response> {
  return fetchImpl.call(globalThis, request);
}

export function shouldStoreHashedStaticShellResponse(
  request: Request,
  response: Response,
  pageOrigin: string,
): boolean {
  if (!isHashedStaticShellRequest(request, pageOrigin)) {
    return false;
  }
  if (response.status !== 200 || !response.ok) {
    return false;
  }
  if (response.type !== "basic" && response.type !== "default") {
    return false;
  }
  if (
    response.headers.has("Authorization") ||
    response.headers.has("WWW-Authenticate") ||
    response.headers.has("Set-Cookie")
  ) {
    return false;
  }
  const contentType = response.headers.get("Content-Type");
  if (
    contentType !== null &&
    FORBIDDEN_RESPONSE_CONTENT_TYPE.test(contentType)
  ) {
    return false;
  }
  return true;
}

export async function respondWithHashedStaticShell(
  request: Request,
  deps: HashedStaticShellFetchDeps,
): Promise<Response> {
  if (!isHashedStaticShellRequest(request, deps.origin)) {
    return invokeNetworkFetch(deps.fetch, request);
  }
  const cache = await deps.cacheStorage.open(HASHED_STATIC_SHELL_CACHE_NAME);
  const cacheKey = hashedStaticShellCacheKey(request);
  const cached = await cache.match(cacheKey);
  if (cached !== undefined) {
    return cached;
  }
  const response = await invokeNetworkFetch(deps.fetch, request);
  if (shouldStoreHashedStaticShellResponse(request, response, deps.origin)) {
    await cache.put(cacheKey, response.clone());
  }
  return response;
}

/**
 * True for a prior version of this worker’s own Cache API bucket.
 * Unrelated same-origin caches (other features, third-party) are never
 * treated as owned.
 */
export function isObsoleteHashedStaticShellCacheName(name: string): boolean {
  return (
    name.startsWith(HASHED_STATIC_SHELL_CACHE_PREFIX) &&
    name !== HASHED_STATIC_SHELL_CACHE_NAME
  );
}

export async function activateHashedStaticShellCaches(
  cacheStorage: HashedStaticShellCacheStorage,
): Promise<void> {
  const names = await cacheStorage.keys();
  await Promise.all(
    names
      .filter(isObsoleteHashedStaticShellCacheName)
      .map((name) => cacheStorage.delete(name)),
  );
}

type ShellExtendableEvent = Event & {
  waitUntil(promise: Promise<unknown>): void;
};

type ShellFetchEvent = Event & {
  readonly request: Request;
  respondWith(response: Response | Promise<Response>): void;
};

function isShellFetchEvent(event: Event): event is ShellFetchEvent {
  return (
    "request" in event &&
    typeof (event as ShellFetchEvent).respondWith === "function"
  );
}

function isShellExtendableEvent(event: Event): event is ShellExtendableEvent {
  return typeof (event as ShellExtendableEvent).waitUntil === "function";
}

/**
 * Install, activate, and fetch listeners only. Reconnect stays in
 * application code; this worker does not queue mutations.
 */
export function attachHashedStaticShellServiceWorker(
  scope: HashedStaticShellWorkerScope,
  fetchImpl: typeof fetch = fetch,
): void {
  scope.addEventListener("install", (event) => {
    if (!isShellExtendableEvent(event)) {
      return;
    }
    event.waitUntil(scope.skipWaiting());
  });

  scope.addEventListener("activate", (event) => {
    if (!isShellExtendableEvent(event)) {
      return;
    }
    event.waitUntil(
      (async () => {
        await activateHashedStaticShellCaches(scope.caches);
        await scope.clients.claim();
      })(),
    );
  });

  scope.addEventListener("fetch", (event) => {
    if (!isShellFetchEvent(event)) {
      return;
    }
    if (!isHashedStaticShellRequest(event.request, scope.location.origin)) {
      return;
    }
    event.respondWith(
      respondWithHashedStaticShell(event.request, {
        origin: scope.location.origin,
        cacheStorage: scope.caches,
        fetch: fetchImpl,
      }),
    );
  });
}

function isHashedStaticShellWorkerScope(
  value: unknown,
): value is HashedStaticShellWorkerScope {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const candidate = value as Partial<HashedStaticShellWorkerScope> & {
    skipWaiting?: unknown;
    clients?: { claim?: unknown };
  };
  return (
    typeof candidate.addEventListener === "function" &&
    typeof candidate.skipWaiting === "function" &&
    typeof candidate.caches === "object" &&
    candidate.caches !== null &&
    typeof candidate.clients === "object" &&
    candidate.clients !== null &&
    typeof candidate.clients.claim === "function" &&
    typeof candidate.location?.origin === "string"
  );
}

if (isHashedStaticShellWorkerScope(self)) {
  attachHashedStaticShellServiceWorker(self);
}
