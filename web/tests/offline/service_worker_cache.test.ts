/**
 * Service-worker Cache API coverage after T231 entry wiring (T233).
 *
 * ADR-0005 / FR-OFF-001: a first-party worker caches only versioned,
 * content-hashed static shell assets. Authenticated API responses and
 * tokens never enter the Cache API. ScreenDocument/catalogue persistence
 * stays in the account-partitioned IndexedDB store, not this worker.
 *
 * T229 covers policy predicates in isolation. This suite inspects Cache
 * API buckets after the production fetch listener is attached the same
 * way `main.ts` registration (T231) enables the worker.
 */
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it, vi } from "vitest";
import {
  HASHED_STATIC_SHELL_SERVICE_WORKER_REGISTRATION_OPTIONS,
  HASHED_STATIC_SHELL_SERVICE_WORKER_SCRIPT_PATH,
  registerServiceWorker,
  type ServiceWorkerRegistrationHost,
} from "@/app/register_service_worker";
import {
  HASHED_STATIC_SHELL_CACHE_NAME,
  attachHashedStaticShellServiceWorker,
  hashedStaticShellCacheKey,
  type HashedStaticShellCacheStorage,
  type HashedStaticShellWorkerScope,
} from "@/service-worker/sw";

const PAGE_ORIGIN = "https://app.example.test";
const HASHED_JS = `${PAGE_ORIGIN}/assets/index-BHnh2yQe.js`;
const HASHED_CSS = `${PAGE_ORIGIN}/assets/index-D4kLmN9c.css`;
const HASHED_FONT = `${PAGE_ORIGIN}/assets/inter-latin-Ab12Cd34.woff2`;
const HASHED_JSON_DISGUISE = `${PAGE_ORIGIN}/assets/payload-JsonNo12.js`;
const HASHED_JWT_DISGUISE = `${PAGE_ORIGIN}/assets/payload-JwtNope9.js`;
const AUTHENTICATED_PROFILE_API = `${PAGE_ORIGIN}/api/v1/language-profiles`;
const AUTHENTICATED_SCREEN_API = `${PAGE_ORIGIN}/v1/onboarding/screens`;
const SYNTHETIC_BEARER = "Bearer synthetic-test-token";
const SYNTHETIC_TOKEN_BODY = "synthetic-jwt-must-not-cache";
const TOKEN_LEAK = /Authorization|Bearer |eyJ|"access_token"|refresh_token|Set-Cookie|synthetic-jwt-must-not-cache|synthetic-test-token/i;

const webRoot = join(dirname(fileURLToPath(import.meta.url)), "../..");

type CachePutRecord = {
  readonly request: Request;
  readonly response: Response;
};

function mainSource(): string {
  return readFileSync(join(webRoot, "src/main.ts"), "utf8");
}

function createInspectableCacheStorage(): HashedStaticShellCacheStorage & {
  readonly buckets: Map<string, Map<string, CachePutRecord>>;
} {
  const buckets = new Map<string, Map<string, CachePutRecord>>();
  return {
    buckets,
    async open(cacheName) {
      let bucket = buckets.get(cacheName);
      if (bucket === undefined) {
        bucket = new Map();
        buckets.set(cacheName, bucket);
      }
      const entries = bucket;
      return {
        async match(request) {
          const hit = entries.get(request.url);
          return hit === undefined ? undefined : hit.response.clone();
        },
        async put(request, response) {
          entries.set(request.url, {
            request,
            response: response.clone(),
          });
        },
      };
    },
    async keys() {
      return [...buckets.keys()];
    },
    async delete(cacheName) {
      return buckets.delete(cacheName);
    },
  };
}

function createWorkerHarness(fetchImpl: typeof fetch): {
  readonly cacheStorage: ReturnType<typeof createInspectableCacheStorage>;
  dispatchInstall(): Promise<void>;
  dispatchActivate(): Promise<void>;
  dispatchFetch(request: Request): Promise<Response> | undefined;
} {
  const cacheStorage = createInspectableCacheStorage();
  const listeners = new Map<string, Array<(event: Event) => void>>();
  const scope: HashedStaticShellWorkerScope = {
    location: { origin: PAGE_ORIGIN },
    caches: cacheStorage,
    clients: { claim: async () => undefined },
    skipWaiting: async () => undefined,
    addEventListener(type, listener) {
      const existing = listeners.get(type) ?? [];
      existing.push(listener);
      listeners.set(type, existing);
    },
  };
  attachHashedStaticShellServiceWorker(scope, fetchImpl);

  async function dispatchExtendable(
    type: "install" | "activate",
  ): Promise<void> {
    const pending: Promise<unknown>[] = [];
    const event = {
      waitUntil(promise: Promise<unknown>) {
        pending.push(promise);
      },
    } as unknown as Event;
    for (const listener of listeners.get(type) ?? []) {
      listener(event);
    }
    await Promise.all(pending);
  }

  function dispatchFetch(request: Request): Promise<Response> | undefined {
    let captured: Response | Promise<Response> | undefined;
    const event = {
      request,
      respondWith(response: Response | Promise<Response>) {
        captured = response;
      },
    } as unknown as Event;
    for (const listener of listeners.get("fetch") ?? []) {
      listener(event);
    }
    return captured === undefined ? undefined : Promise.resolve(captured);
  }

  return {
    cacheStorage,
    dispatchInstall: () => dispatchExtendable("install"),
    dispatchActivate: () => dispatchExtendable("activate"),
    dispatchFetch,
  };
}

function networkFetch(): typeof fetch {
  return vi.fn<typeof fetch>(async (input) => {
    const url =
      typeof input === "string"
        ? input
        : input instanceof Request
          ? input.url
          : String(input);
    if (url === HASHED_JWT_DISGUISE) {
      return new Response(SYNTHETIC_TOKEN_BODY, {
        status: 200,
        headers: { "Content-Type": "application/jwt" },
      });
    }
    if (url === HASHED_JSON_DISGUISE || url.includes("/api/") || url.includes("/v1/")) {
      return new Response(
        JSON.stringify({
          access_token: SYNTHETIC_TOKEN_BODY,
          token: SYNTHETIC_TOKEN_BODY,
        }),
        {
          status: 200,
          headers: { "Content-Type": "application/json" },
        },
      );
    }
    if (url.endsWith(".css")) {
      return new Response(".app{display:block}", {
        status: 200,
        headers: { "Content-Type": "text/css" },
      });
    }
    if (url.endsWith(".woff2")) {
      return new Response("woff2-bytes", {
        status: 200,
        headers: { "Content-Type": "font/woff2" },
      });
    }
    if (url.endsWith(".html") || url === `${PAGE_ORIGIN}/`) {
      return new Response("<html></html>", {
        status: 200,
        headers: { "Content-Type": "text/html" },
      });
    }
    return new Response("hashed-js", {
      status: 200,
      headers: { "Content-Type": "text/javascript" },
    });
  });
}

async function cachedEntries(
  cacheStorage: ReturnType<typeof createInspectableCacheStorage>,
): Promise<
  Array<{
    cacheName: string;
    url: string;
    body: string;
    request: Request;
    response: Response;
  }>
> {
  const collected: Array<{
    cacheName: string;
    url: string;
    body: string;
    request: Request;
    response: Response;
  }> = [];
  for (const [cacheName, bucket] of cacheStorage.buckets) {
    for (const [url, record] of bucket) {
      collected.push({
        cacheName,
        url,
        body: await record.response.clone().text(),
        request: record.request,
        response: record.response,
      });
    }
  }
  return collected;
}

describe("service worker Cache API after entry wiring (T233)", () => {
  it("registers the hashed-shell worker from main.ts without importing it or passing credentials", async () => {
    const main = mainSource();
    expect(main).toMatch(/from "\.\/app\/register_service_worker"/);
    expect(main).toMatch(/registerServiceWorker\(/);
    expect(main).not.toMatch(/navigator\.serviceWorker/);
    expect(main).not.toMatch(/serviceWorker\.register/);
    expect(main).not.toMatch(/from\s+["'][^"']*service-worker/);
    expect(main).not.toMatch(/Authorization|Bearer |Set-Cookie/i);

    const register = vi.fn<ServiceWorkerRegistrationHost["register"]>(
      async () =>
        ({ scope: `${PAGE_ORIGIN}/` }) as ServiceWorkerRegistration,
    );
    await expect(registerServiceWorker({ register })).resolves.toMatchObject({
      scope: `${PAGE_ORIGIN}/`,
    });
    expect(register).toHaveBeenCalledTimes(1);
    expect(register).toHaveBeenCalledWith(
      HASHED_STATIC_SHELL_SERVICE_WORKER_SCRIPT_PATH,
      HASHED_STATIC_SHELL_SERVICE_WORKER_REGISTRATION_OPTIONS,
    );
    expect(JSON.stringify(register.mock.calls[0]?.[1])).not.toMatch(
      /Authorization|Bearer|token|jwt/i,
    );
  });

  it("caches only hashed shell GETs and never authenticated APIs or tokens", async () => {
    const fetchImpl = networkFetch();
    const harness = createWorkerHarness(fetchImpl);

    await harness.dispatchInstall();
    await harness.dispatchActivate();
    expect(await cachedEntries(harness.cacheStorage)).toEqual([]);

    const hashedJs = await harness.dispatchFetch(new Request(HASHED_JS));
    expect(hashedJs).toBeDefined();
    expect(await hashedJs?.text()).toBe("hashed-js");

    const hashedCss = await harness.dispatchFetch(new Request(HASHED_CSS));
    expect(hashedCss).toBeDefined();
    expect(await hashedCss?.text()).toBe(".app{display:block}");

    const hashedFont = await harness.dispatchFetch(new Request(HASHED_FONT));
    expect(hashedFont).toBeDefined();

    const authorizedShell = harness.dispatchFetch(
      new Request(HASHED_JS, {
        headers: { Authorization: SYNTHETIC_BEARER },
      }),
    );
    expect(authorizedShell).toBeUndefined();

    const queryToken = harness.dispatchFetch(
      new Request(`${HASHED_JS}?access_token=synthetic-test-token`),
    );
    expect(queryToken).toBeUndefined();

    const apiGet = harness.dispatchFetch(
      new Request(AUTHENTICATED_PROFILE_API, {
        headers: { Authorization: SYNTHETIC_BEARER },
      }),
    );
    expect(apiGet).toBeUndefined();

    const apiPost = harness.dispatchFetch(
      new Request(AUTHENTICATED_PROFILE_API, {
        method: "POST",
        headers: {
          Authorization: SYNTHETIC_BEARER,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({ token: SYNTHETIC_TOKEN_BODY }),
      }),
    );
    expect(apiPost).toBeUndefined();

    const screenDocument = harness.dispatchFetch(
      new Request(AUTHENTICATED_SCREEN_API, {
        headers: { Authorization: SYNTHETIC_BEARER },
      }),
    );
    expect(screenDocument).toBeUndefined();

    const html = harness.dispatchFetch(new Request(`${PAGE_ORIGIN}/index.html`));
    expect(html).toBeUndefined();

    const jsonDisguise = await harness.dispatchFetch(
      new Request(HASHED_JSON_DISGUISE),
    );
    expect(jsonDisguise).toBeDefined();
    expect(await jsonDisguise?.text()).toContain(SYNTHETIC_TOKEN_BODY);

    const jwtDisguise = await harness.dispatchFetch(
      new Request(HASHED_JWT_DISGUISE),
    );
    expect(jwtDisguise).toBeDefined();
    expect(await jwtDisguise?.text()).toBe(SYNTHETIC_TOKEN_BODY);

    const entries = await cachedEntries(harness.cacheStorage);
    const cachedUrls = entries.map((entry) => entry.url).sort();
    expect(cachedUrls).toEqual([HASHED_CSS, HASHED_FONT, HASHED_JS].sort());
    expect(harness.cacheStorage.buckets.size).toBe(1);
    expect(harness.cacheStorage.buckets.has(HASHED_STATIC_SHELL_CACHE_NAME)).toBe(
      true,
    );

    for (const entry of entries) {
      expect(entry.cacheName).toBe(HASHED_STATIC_SHELL_CACHE_NAME);
      expect(entry.request.method).toBe("GET");
      expect(entry.request.headers.has("Authorization")).toBe(false);
      expect(entry.request.headers.has("Cookie")).toBe(false);
      expect(entry.response.headers.has("Authorization")).toBe(false);
      expect(entry.response.headers.has("Set-Cookie")).toBe(false);
      expect(entry.response.headers.has("WWW-Authenticate")).toBe(false);
      expect(entry.body).not.toMatch(TOKEN_LEAK);
      expect(
        hashedStaticShellCacheKey(entry.request).headers.has("Authorization"),
      ).toBe(false);
    }

    expect(cachedUrls).not.toContain(AUTHENTICATED_PROFILE_API);
    expect(cachedUrls).not.toContain(AUTHENTICATED_SCREEN_API);
    expect(cachedUrls).not.toContain(HASHED_JSON_DISGUISE);
    expect(cachedUrls).not.toContain(HASHED_JWT_DISGUISE);
    expect(cachedUrls.some((url) => url.includes("access_token"))).toBe(false);

    const serializedCache = JSON.stringify(
      entries.map((entry) => ({
        url: entry.url,
        body: entry.body,
        contentType: entry.response.headers.get("Content-Type"),
      })),
    );
    expect(serializedCache).not.toMatch(TOKEN_LEAK);
  });
});
