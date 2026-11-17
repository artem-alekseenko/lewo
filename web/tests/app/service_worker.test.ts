/**
 * Hashed static-shell service worker policy (T229).
 *
 * ADR-0005 / FR-OFF-001: only content-hashed `/assets/*` shell files are
 * cached. Authenticated APIs and tokens are never stored. Background Sync
 * is not used. T233 later adds Cache API / registration-wired coverage.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it, vi } from "vitest";
import {
  HASHED_STATIC_SHELL_CACHE_NAME,
  HASHED_STATIC_SHELL_CACHE_PREFIX,
  activateHashedStaticShellCaches,
  attachHashedStaticShellServiceWorker,
  hashedStaticShellCacheKey,
  isHashedStaticShellAssetUrl,
  isHashedStaticShellRequest,
  isObsoleteHashedStaticShellCacheName,
  respondWithHashedStaticShell,
  shouldStoreHashedStaticShellResponse,
  type HashedStaticShellCacheStorage,
  type HashedStaticShellWorkerScope,
} from "@/service-worker/sw";

const PAGE_ORIGIN = "https://app.example.test";
const HASHED_JS = `${PAGE_ORIGIN}/assets/index-BHnh2yQe.js`;
const HASHED_CSS = `${PAGE_ORIGIN}/assets/index-D4kLmN9c.css`;

function swSource(): string {
  return readFileSync("src/service-worker/sw.ts", "utf8");
}

function createMemoryCacheStorage(): HashedStaticShellCacheStorage & {
  readonly buckets: Map<string, Map<string, Response>>;
} {
  const buckets = new Map<string, Map<string, Response>>();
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
          return hit === undefined ? undefined : hit.clone();
        },
        async put(request, response) {
          entries.set(request.url, response.clone());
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

describe("hashed static shell service worker (T229)", () => {
  it("accepts only same-origin Vite content-hashed shell asset URLs", () => {
    expect(
      isHashedStaticShellAssetUrl(new URL(HASHED_JS), PAGE_ORIGIN),
    ).toBe(true);
    expect(
      isHashedStaticShellAssetUrl(new URL(HASHED_CSS), PAGE_ORIGIN),
    ).toBe(true);
    expect(
      isHashedStaticShellAssetUrl(
        new URL(`${PAGE_ORIGIN}/assets/inter-latin-Ab12Cd34.woff2`),
        PAGE_ORIGIN,
      ),
    ).toBe(true);
  });

  it("rejects HTML, APIs, unhashed files, query tokens, and cross-origin URLs", () => {
    const rejected = [
      `${PAGE_ORIGIN}/index.html`,
      `${PAGE_ORIGIN}/`,
      `${PAGE_ORIGIN}/api/v1/language-profiles`,
      `${PAGE_ORIGIN}/v1/onboarding/screens`,
      `${PAGE_ORIGIN}/assets/app.js`,
      `${PAGE_ORIGIN}/assets/index-SHORT.js`,
      `${HASHED_JS}?access_token=secret`,
      `${PAGE_ORIGIN}/assets/index-BHnh2yQe.js.map`,
      `https://cdn.example.test/assets/index-BHnh2yQe.js`,
    ];
    for (const href of rejected) {
      expect(
        isHashedStaticShellAssetUrl(new URL(href), PAGE_ORIGIN),
        href,
      ).toBe(false);
    }
  });

  it("rejects non-GET requests and Authorization headers", () => {
    expect(
      isHashedStaticShellRequest(new Request(HASHED_JS, { method: "GET" }), PAGE_ORIGIN),
    ).toBe(true);
    expect(
      isHashedStaticShellRequest(new Request(HASHED_JS, { method: "POST" }), PAGE_ORIGIN),
    ).toBe(false);
    expect(
      isHashedStaticShellRequest(
        new Request(`${PAGE_ORIGIN}/api/v1/profile`, {
          method: "POST",
          headers: { Authorization: "Bearer token" },
        }),
        PAGE_ORIGIN,
      ),
    ).toBe(false);
    expect(
      isHashedStaticShellRequest(
        new Request(HASHED_JS, {
          headers: { Authorization: "Bearer token" },
        }),
        PAGE_ORIGIN,
      ),
    ).toBe(false);
  });

  it("stores only successful hashed shell responses and never JSON/HTML/auth", () => {
    const hashedGet = new Request(HASHED_JS);
    expect(
      shouldStoreHashedStaticShellResponse(
        hashedGet,
        new Response("ok", {
          status: 200,
          headers: { "Content-Type": "text/javascript" },
        }),
        PAGE_ORIGIN,
      ),
    ).toBe(true);
    expect(
      shouldStoreHashedStaticShellResponse(
        hashedGet,
        new Response("{}", {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
        PAGE_ORIGIN,
      ),
    ).toBe(false);
    expect(
      shouldStoreHashedStaticShellResponse(
        hashedGet,
        new Response("<html></html>", {
          status: 200,
          headers: { "Content-Type": "text/html" },
        }),
        PAGE_ORIGIN,
      ),
    ).toBe(false);
    expect(
      shouldStoreHashedStaticShellResponse(
        hashedGet,
        new Response("ok", {
          status: 200,
          headers: { "Set-Cookie": "session=1" },
        }),
        PAGE_ORIGIN,
      ),
    ).toBe(false);
    expect(
      shouldStoreHashedStaticShellResponse(
        new Request(`${PAGE_ORIGIN}/api/v1/profile`),
        new Response("{}", {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
        PAGE_ORIGIN,
      ),
    ).toBe(false);
  });

  it("caches hashed shell GETs by URL only and leaves APIs uncached", async () => {
    const cacheStorage = createMemoryCacheStorage();
    const fetchImpl = vi.fn<typeof fetch>(
      async (input) => {
        const url = typeof input === "string" ? input : input instanceof Request ? input.url : String(input);
        if (url.includes("/api/")) {
          return new Response(JSON.stringify({ token: "must-not-cache" }), {
            status: 200,
            headers: { "Content-Type": "application/json" },
          });
        }
        return new Response("hashed-js", {
          status: 200,
          headers: { "Content-Type": "text/javascript" },
        });
      },
    );

    const hashedRequest = new Request(HASHED_JS, {
      headers: { Cookie: "session=1" },
    });
    const hashedResponse = await respondWithHashedStaticShell(hashedRequest, {
      origin: PAGE_ORIGIN,
      cacheStorage,
      fetch: fetchImpl,
    });
    expect(await hashedResponse.text()).toBe("hashed-js");

    const cached = cacheStorage.buckets.get(HASHED_STATIC_SHELL_CACHE_NAME);
    expect(cached?.has(HASHED_JS)).toBe(true);
    expect(hashedStaticShellCacheKey(hashedRequest).headers.has("Cookie")).toBe(
      false,
    );
    expect(
      hashedStaticShellCacheKey(hashedRequest).headers.has("Authorization"),
    ).toBe(false);

    const apiRequest = new Request(`${PAGE_ORIGIN}/api/v1/profile`, {
      headers: { Authorization: "Bearer token" },
    });
    await respondWithHashedStaticShell(apiRequest, {
      origin: PAGE_ORIGIN,
      cacheStorage,
      fetch: fetchImpl,
    });
    expect(cached?.has(`${PAGE_ORIGIN}/api/v1/profile`)).toBe(false);
    expect(cacheStorage.buckets.size).toBe(1);
  });

  it("does not intercept API or HTML fetches; intercepts hashed shell GETs", async () => {
    const cacheStorage = createMemoryCacheStorage();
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
    const fetchImpl = vi.fn<typeof fetch>(
      async () =>
        new Response("hashed-js", {
          status: 200,
          headers: { "Content-Type": "text/javascript" },
        }),
    );
    attachHashedStaticShellServiceWorker(scope, fetchImpl);

    function dispatchFetch(
      request: Request,
      respondWith: (response: Response | Promise<Response>) => void,
    ): void {
      const event = { request, respondWith } as unknown as Event;
      for (const listener of listeners.get("fetch") ?? []) {
        listener(event);
      }
    }

    const apiRespondWith = vi.fn();
    dispatchFetch(
      new Request(`${PAGE_ORIGIN}/api/v1/profile`, {
        headers: { Authorization: "Bearer token" },
      }),
      apiRespondWith,
    );
    expect(apiRespondWith).not.toHaveBeenCalled();

    const htmlRespondWith = vi.fn();
    dispatchFetch(new Request(`${PAGE_ORIGIN}/index.html`), htmlRespondWith);
    expect(htmlRespondWith).not.toHaveBeenCalled();

    const shellRespondWith = vi.fn();
    dispatchFetch(new Request(HASHED_JS), shellRespondWith);
    expect(shellRespondWith).toHaveBeenCalledTimes(1);
  });

  it("deletes only obsolete own-namespace caches and preserves unrelated buckets", async () => {
    const obsoleteOwn = `${HASHED_STATIC_SHELL_CACHE_PREFIX}v0`;
    expect(isObsoleteHashedStaticShellCacheName(obsoleteOwn)).toBe(true);
    expect(
      isObsoleteHashedStaticShellCacheName(HASHED_STATIC_SHELL_CACHE_NAME),
    ).toBe(false);
    expect(isObsoleteHashedStaticShellCacheName("foreign-api-cache")).toBe(
      false,
    );

    const cacheStorage = createMemoryCacheStorage();
    await cacheStorage.open("foreign-api-cache");
    await cacheStorage.open(obsoleteOwn);
    await cacheStorage.open(HASHED_STATIC_SHELL_CACHE_NAME);
    await activateHashedStaticShellCaches(cacheStorage);
    const remaining = await cacheStorage.keys();
    expect(remaining).toContain(HASHED_STATIC_SHELL_CACHE_NAME);
    expect(remaining).toContain("foreign-api-cache");
    expect(remaining).not.toContain(obsoleteOwn);
  });

  it("does not register Background Sync or persist tokens", () => {
    const source = swSource();
    expect(source).not.toMatch(
      /addEventListener\(\s*["'](?:sync|periodicsync|push)["']/,
    );
    expect(source).not.toMatch(/\bindexedDB\b/);
    expect(source).not.toMatch(/\b(localStorage|sessionStorage)\b/);
    expect(source).not.toMatch(/cache\.put\([^)]*Authorization/);
  });

  it("loads hashed JS and CSS after activation when the cache misses", async () => {
    const cacheStorage = createMemoryCacheStorage();
    await cacheStorage.open("user-language-profile");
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
    const networkUrls: string[] = [];
    const fetchImpl: typeof fetch = function receiverCheckedFetch(
      this: unknown,
      input: RequestInfo | URL,
    ) {
      if (this !== globalThis) {
        throw new TypeError("Illegal invocation");
      }
      const url = input instanceof Request ? input.url : String(input);
      networkUrls.push(url);
      const css = url.endsWith(".css");
      return Promise.resolve(
        new Response(css ? "hashed-css" : "hashed-js", {
          status: 200,
          headers: {
            "Content-Type": css ? "text/css" : "text/javascript",
          },
        }),
      );
    };
    attachHashedStaticShellServiceWorker(scope, fetchImpl);

    const pending: Promise<unknown>[] = [];
    const activate = {
      waitUntil(promise: Promise<unknown>) {
        pending.push(promise);
      },
    } as unknown as Event;
    for (const listener of listeners.get("activate") ?? []) {
      listener(activate);
    }
    await Promise.all(pending);

    function dispatchFetch(request: Request): Promise<Response> {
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
      if (captured === undefined) {
        throw new Error("hashed shell fetch was not answered");
      }
      return Promise.resolve(captured);
    }

    const jsRequest = new Request(HASHED_JS, {
      headers: { Cookie: "session=user-data" },
    });
    const js = await dispatchFetch(jsRequest);
    const css = await dispatchFetch(new Request(HASHED_CSS));
    expect(await js.text()).toBe("hashed-js");
    expect(await css.text()).toBe("hashed-css");
    expect(networkUrls).toEqual([HASHED_JS, HASHED_CSS]);

    const cachedJs = await dispatchFetch(new Request(HASHED_JS));
    expect(await cachedJs.text()).toBe("hashed-js");
    expect(networkUrls).toEqual([HASHED_JS, HASHED_CSS]);

    const shell = cacheStorage.buckets.get(HASHED_STATIC_SHELL_CACHE_NAME);
    expect(shell?.has(HASHED_JS)).toBe(true);
    expect(shell?.has(HASHED_CSS)).toBe(true);
    expect(hashedStaticShellCacheKey(jsRequest).headers.has("Cookie")).toBe(
      false,
    );
    expect(await cacheStorage.keys()).toContain("user-language-profile");
  });
});
