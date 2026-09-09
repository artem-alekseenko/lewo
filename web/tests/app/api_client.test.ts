import { afterEach, describe, expect, it, vi } from "vitest";
import { AuthTokenProviderError } from "@/app/auth/auth_token_provider";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import {
  AuthenticatedApiClient,
  AuthenticatedApiClientError,
  MAX_BEARER_TOKEN_BYTES,
} from "@/shared/contracts/api_client";

const APPLICATION_ORIGIN = "https://app.example.test";

function authorizationValues(init?: RequestInit): string[] {
  const headers = new Headers(init?.headers);
  const values: string[] = [];
  headers.forEach((value, key) => {
    if (key.toLowerCase() === "authorization") {
      values.push(value);
    }
  });
  return values;
}

function jsonResponse(body: unknown = { ok: true }): Response {
  return new Response(JSON.stringify(body), {
    status: 200,
    headers: { "Content-Type": "application/json" },
  });
}

function fetchInitAt(
  fetchImpl: ReturnType<typeof vi.fn<typeof fetch>>,
  index: number,
): RequestInit {
  const init = fetchImpl.mock.calls[index]?.[1];
  expect(init).toBeDefined();
  return init ?? {};
}

describe("AuthenticatedApiClient", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("attaches exactly one bearer from getValidIdToken and does not call refresh", async () => {
    const provider = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
      refreshedToken: "must-not-be-used",
    });
    const getValidIdToken = vi.spyOn(provider, "getValidIdToken");
    const refresh = vi.spyOn(provider, "refresh");
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse());
    const client = new AuthenticatedApiClient({ auth: provider, fetch: fetchImpl });

    const response = await client.request("/api/v1/language-profile", {
      method: "GET",
    });

    expect(response.ok).toBe(true);
    expect(getValidIdToken).toHaveBeenCalledTimes(1);
    expect(refresh).not.toHaveBeenCalled();
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    const init = fetchInitAt(fetchImpl, 0);
    expect(authorizationValues(init)).toEqual([`Bearer ${FAKE_AUTH_TOKEN}`]);
    expect(init.cache).toBe("no-store");
    expect(init.redirect).toBe("error");
  });

  it("attaches the bearer to a same-origin absolute URL", async () => {
    const provider = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    });
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse());
    const client = new AuthenticatedApiClient({
      auth: provider,
      fetch: fetchImpl,
      origin: APPLICATION_ORIGIN,
    });

    await client.request(`${APPLICATION_ORIGIN}/api/v1/language-profile`);

    expect(fetchImpl).toHaveBeenCalledTimes(1);
    const requestUrl = fetchImpl.mock.calls[0]?.[0];
    expect(requestUrl).toBeInstanceOf(URL);
    expect((requestUrl as URL).origin).toBe(APPLICATION_ORIGIN);
    expect(authorizationValues(fetchInitAt(fetchImpl, 0))).toEqual([
      `Bearer ${FAKE_AUTH_TOKEN}`,
    ]);
  });

  it("rejects a cross-origin URL before acquiring a token or calling fetch", async () => {
    const provider = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    });
    const getValidIdToken = vi.spyOn(provider, "getValidIdToken");
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse());
    const client = new AuthenticatedApiClient({
      auth: provider,
      fetch: fetchImpl,
      origin: APPLICATION_ORIGIN,
    });

    const crossOriginInputs: Array<string | URL> = [
      "https://attacker.example/steal",
      "//attacker.example/steal",
      new URL("https://attacker.example/steal"),
      "https://app.example.test.attacker.example/steal",
    ];

    for (const input of crossOriginInputs) {
      getValidIdToken.mockClear();
      fetchImpl.mockClear();

      const error = await client.request(input).catch((caught: unknown) => caught);

      expect(error).toBeInstanceOf(AuthenticatedApiClientError);
      expect(error).toMatchObject({
        name: "AuthenticatedApiClientError",
        code: "cross_origin_request",
        message: "error.cross_origin_request",
      });
      expect(JSON.stringify(error)).not.toMatch(/attacker/i);
      expect(JSON.stringify(error)).not.toMatch(/steal/i);
      expect(getValidIdToken).not.toHaveBeenCalled();
      expect(fetchImpl).not.toHaveBeenCalled();
    }
  });

  it("replaces caller Authorization so the request still has exactly one bearer", async () => {
    const provider = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    });
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse());
    const client = new AuthenticatedApiClient({ auth: provider, fetch: fetchImpl });

    await client.request("/api/v1/language-profile", {
      headers: {
        Authorization: "Bearer caller-supplied-token",
        Accept: "application/json",
      },
    });

    const init = fetchInitAt(fetchImpl, 0);
    expect(authorizationValues(init)).toEqual([`Bearer ${FAKE_AUTH_TOKEN}`]);
    expect(new Headers(init.headers).get("Accept")).toBe("application/json");
  });

  it("does not cache the token across requests", async () => {
    const provider = new FakeAuthTokenProvider({
      kind: "valid",
      token: "first-token",
    });
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse());
    const client = new AuthenticatedApiClient({ auth: provider, fetch: fetchImpl });

    await client.request("/api/v1/language-profile");
    provider.setSession({ kind: "valid", token: "second-token" });
    await client.request("/api/v1/language-profile");

    expect(authorizationValues(fetchInitAt(fetchImpl, 0))).toEqual([
      "Bearer first-token",
    ]);
    expect(authorizationValues(fetchInitAt(fetchImpl, 1))).toEqual([
      "Bearer second-token",
    ]);
  });

  it("pauses before fetch when the identity token is expired (FR-OFF-006)", async () => {
    const provider = new FakeAuthTokenProvider({ kind: "expired" });
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse());
    const client = new AuthenticatedApiClient({ auth: provider, fetch: fetchImpl });

    await expect(client.request("/api/v1/language-profile")).rejects.toMatchObject({
      name: "AuthTokenProviderError",
      code: "token_expired",
      message: "error.token_expired",
    });
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("fail-closes without fetching when the session is missing, invalid, or unavailable", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse());

    await expect(
      new AuthenticatedApiClient({
        auth: new FakeAuthTokenProvider({ kind: "absent" }),
        fetch: fetchImpl,
      }).request("/api/v1/language-profile"),
    ).rejects.toMatchObject({ code: "authentication_required" });

    await expect(
      new AuthenticatedApiClient({
        auth: new FakeAuthTokenProvider({ kind: "invalid" }),
        fetch: fetchImpl,
      }).request("/api/v1/language-profile"),
    ).rejects.toMatchObject({ code: "invalid_token" });

    await expect(
      new AuthenticatedApiClient({
        auth: new FakeAuthTokenProvider({ kind: "unavailable" }),
        fetch: fetchImpl,
      }).request("/api/v1/language-profile"),
    ).rejects.toMatchObject({ code: "authentication_unavailable" });

    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("fail-closes unexpected provider throws as authentication_unavailable without leaking the cause", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse());
    const client = new AuthenticatedApiClient({
      auth: {
        getValidIdToken: async () => {
          throw new Error("issuer=https://example.invalid subject=uid-secret");
        },
        refresh: async () => {
          throw new Error("refresh must not run");
        },
      },
      fetch: fetchImpl,
    });

    const error = await client
      .request("/api/v1/language-profile")
      .catch((caught: unknown) => caught);

    expect(error).toBeInstanceOf(AuthTokenProviderError);
    expect(error).toMatchObject({
      name: "AuthTokenProviderError",
      code: "authentication_unavailable",
      message: "error.authentication_unavailable",
    });
    expect(JSON.stringify(error)).not.toMatch(/issuer/i);
    expect(JSON.stringify(error)).not.toMatch(/uid-secret/);
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("rejects empty, whitespace, comma, and oversized tokens without sending a request", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse());

    await expect(
      new AuthenticatedApiClient({
        auth: new FakeAuthTokenProvider({ kind: "valid", token: "" }),
        fetch: fetchImpl,
      }).request("/api/v1/language-profile"),
    ).rejects.toMatchObject({ code: "invalid_token" });

    await expect(
      new AuthenticatedApiClient({
        auth: {
          getValidIdToken: async () => "token with space",
          refresh: async () => "unused",
        },
        fetch: fetchImpl,
      }).request("/api/v1/language-profile"),
    ).rejects.toMatchObject({ code: "invalid_token" });

    await expect(
      new AuthenticatedApiClient({
        auth: {
          getValidIdToken: async () => "first,second",
          refresh: async () => "unused",
        },
        fetch: fetchImpl,
      }).request("/api/v1/language-profile"),
    ).rejects.toMatchObject({ code: "invalid_token" });

    await expect(
      new AuthenticatedApiClient({
        auth: {
          getValidIdToken: async () => "a".repeat(MAX_BEARER_TOKEN_BYTES + 1),
          refresh: async () => "unused",
        },
        fetch: fetchImpl,
      }).request("/api/v1/language-profile"),
    ).rejects.toMatchObject({ code: "invalid_token" });

    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("sends a token at the exact 16 KiB ceiling", async () => {
    const token = "a".repeat(MAX_BEARER_TOKEN_BYTES);
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse());
    const client = new AuthenticatedApiClient({
      auth: new FakeAuthTokenProvider({ kind: "valid", token }),
      fetch: fetchImpl,
    });

    await client.request("/api/v1/language-profile");

    expect(authorizationValues(fetchInitAt(fetchImpl, 0))).toEqual([
      `Bearer ${token}`,
    ]);
  });

  it("does not persist tokens via IndexedDB, Web Storage, Cache API, or a service worker", async () => {
    const localStorageSetItem = vi.spyOn(localStorage, "setItem");
    const sessionStorageSetItem = vi.spyOn(sessionStorage, "setItem");
    const indexedDbOpen = vi.fn(() => {
      throw new Error("indexedDB.open must not be called by the API client");
    });
    const indexedDbDeleteDatabase = vi.fn(() => {
      throw new Error(
        "indexedDB.deleteDatabase must not be called by the API client",
      );
    });
    const cachesOpen = vi.fn(() => {
      throw new Error("caches.open must not be called by the API client");
    });
    const cachesMatch = vi.fn(() => {
      throw new Error("caches.match must not be called by the API client");
    });
    const serviceWorkerRegister = vi.fn(() => {
      throw new Error(
        "serviceWorker.register must not be called by the API client",
      );
    });

    Object.defineProperty(globalThis, "indexedDB", {
      configurable: true,
      value: {
        open: indexedDbOpen,
        deleteDatabase: indexedDbDeleteDatabase,
      },
    });
    Object.defineProperty(globalThis, "caches", {
      configurable: true,
      value: {
        open: cachesOpen,
        match: cachesMatch,
      },
    });
    Object.defineProperty(navigator, "serviceWorker", {
      configurable: true,
      value: { register: serviceWorkerRegister },
    });

    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse());
    const client = new AuthenticatedApiClient({
      auth: new FakeAuthTokenProvider({
        kind: "valid",
        token: FAKE_AUTH_TOKEN,
      }),
      fetch: fetchImpl,
    });

    await client.request("/api/v1/language-profile", { method: "POST" });

    expect(fetchImpl).toHaveBeenCalledTimes(1);
    expect(localStorageSetItem).not.toHaveBeenCalled();
    expect(sessionStorageSetItem).not.toHaveBeenCalled();
    expect(indexedDbOpen).not.toHaveBeenCalled();
    expect(indexedDbDeleteDatabase).not.toHaveBeenCalled();
    expect(cachesOpen).not.toHaveBeenCalled();
    expect(cachesMatch).not.toHaveBeenCalled();
    expect(serviceWorkerRegister).not.toHaveBeenCalled();
  });
});
