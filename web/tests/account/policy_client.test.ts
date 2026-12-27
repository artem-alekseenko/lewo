import { readFileSync } from "node:fs";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import {
  ACCOUNT_POLICY_ACCEPT_PATH,
  ACCOUNT_POLICY_SYNC_PATH,
  POLICY_MAX_RESPONSE_BYTES,
  PolicyClient,
  PolicyClientError,
  parsePolicy,
  safeDocumentHref,
} from "@/features/account/policy_client";
import {
  eligiblePolicyState,
  readPolicyFixture,
  requestPathname,
} from "./policy_test_support";

const APPLICATION_ORIGIN = "https://app.example.test";

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json", "Cache-Control": "no-store" },
  });
}

describe("parsePolicy", () => {
  it("accepts the eligible contract fixture including fixtures:// sources", () => {
    const parsed = parsePolicy(eligiblePolicyState());
    expect(parsed.state).toBe("eligible");
    expect(parsed.emailVerified).toBe(true);
    expect(parsed.adultConfirmed).toBe(true);
    expect(parsed.documents).toHaveLength(2);
    expect(safeDocumentHref(parsed.documents[0]?.source ?? "")).toBeUndefined();
  });

  it("accepts unverified consent_required and never treats it as eligible", () => {
    const parsed = parsePolicy(
      readPolicyFixture("states/consent-required-unverified.json"),
    );
    expect(parsed.state).toBe("consent_required");
    expect(parsed.emailVerified).toBe(false);
  });

  it("rejects eligible projections that omit required evidence", () => {
    const invalid = {
      ...(eligiblePolicyState() as Record<string, unknown>),
      emailVerified: false,
    };
    expect(() => parsePolicy(invalid)).toThrow(PolicyClientError);
  });

  it("rejects unknown fields so they cannot supply identity authority", () => {
    const invalid = {
      ...(eligiblePolicyState() as Record<string, unknown>),
      email: "user@example.test",
    };
    expect(() => parsePolicy(invalid)).toThrow(PolicyClientError);
  });

  it("rejects javascript: document sources", () => {
    const invalid = structuredClone(eligiblePolicyState()) as {
      documents: Array<{ source: string }>;
    };
    invalid.documents[0]!.source = "javascript:alert(1)";
    expect(() => parsePolicy(invalid)).toThrow(PolicyClientError);
  });

  it("exposes hrefs only for the canonical legal allowlist", () => {
    expect(safeDocumentHref("https://lewo.app/legal/terms-v1")).toBe(
      "https://lewo.app/legal/terms-v1",
    );
    expect(safeDocumentHref("fixtures://account-policy/terms-v1")).toBeUndefined();
    expect(safeDocumentHref("https://evil.example/legal/terms")).toBeUndefined();
  });
});

describe("PolicyClient", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("POSTs sync with no-store through the authenticated transport and parses eligible state", async () => {
    const provider = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    });
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(eligiblePolicyState()));
    const client = new PolicyClient(provider, fetchImpl, APPLICATION_ORIGIN);

    const state = await client.request("sync");

    expect(state.state).toBe("eligible");
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    const [input, init] = fetchImpl.mock.calls[0] ?? [];
    expect(requestPathname(input ?? "")).toBe(ACCOUNT_POLICY_SYNC_PATH);
    expect(init?.method).toBe("POST");
    expect(init?.cache).toBe("no-store");
    expect(init?.redirect).toBe("error");
    const headers = new Headers(init?.headers);
    expect(headers.get("Authorization")).toBe(`Bearer ${FAKE_AUTH_TOKEN}`);
  });

  it("accepts verified access without documents only in closed preview", async () => {
    const provider = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    });
    const previewState = {
      state: "eligible",
      emailVerified: true,
      documents: [],
      adultConfirmed: false,
      analytics: false,
      marketing: false,
    };
    const client = new PolicyClient(provider, async () => {
      const response = jsonResponse(previewState);
      response.headers.set("X-Lewo-Closed-Preview", "true");
      return response;
    }, APPLICATION_ORIGIN);

    await expect(client.request("sync")).resolves.toEqual(previewState);
    expect(() => parsePolicy(previewState)).toThrow(PolicyClientError);
    expect(() => parsePolicy({ ...previewState, emailVerified: false }, true))
      .toThrow(PolicyClientError);
    expect(() => parsePolicy(eligiblePolicyState(), true)).toThrow(PolicyClientError);
  });

  it("fails closed on non-OK, oversized, and malformed bodies", async () => {
    const provider = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    });
    const fetchImpl = vi.fn<typeof fetch>();
    const client = new PolicyClient(provider, fetchImpl, APPLICATION_ORIGIN);

    fetchImpl.mockResolvedValueOnce(jsonResponse({ code: "policy_unavailable" }, 503));
    await expect(client.request("sync")).rejects.toBeInstanceOf(PolicyClientError);

    fetchImpl.mockResolvedValueOnce(
      new Response("x".repeat(POLICY_MAX_RESPONSE_BYTES + 1), { status: 200 }),
    );
    await expect(client.request("sync")).rejects.toBeInstanceOf(PolicyClientError);

    fetchImpl.mockResolvedValueOnce(
      new Response("{not-json", { status: 200, headers: { "Content-Type": "application/json" } }),
    );
    await expect(client.request("sync")).rejects.toBeInstanceOf(PolicyClientError);
  });

  it("does not persist auth or policy material in Web Storage or IndexedDB", async () => {
    const localStorageSetItem = vi.spyOn(localStorage, "setItem");
    const sessionStorageSetItem = vi.spyOn(sessionStorage, "setItem");
    const indexedDbOpen = vi.fn(() => {
      throw new Error("indexedDB.open must not be called by the policy client");
    });
    Object.defineProperty(globalThis, "indexedDB", {
      configurable: true,
      value: { open: indexedDbOpen, deleteDatabase: vi.fn() },
    });
    const provider = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    });
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(eligiblePolicyState()));
    const client = new PolicyClient(provider, fetchImpl, APPLICATION_ORIGIN);

    await client.request("accept", {
      operationId: "00000000-0000-4000-8000-000000000001",
      documents: (eligiblePolicyState() as { documents: unknown[] }).documents,
      adultConfirmed: true,
    });

    expect(requestPathname(fetchImpl.mock.calls[0]?.[0] ?? "")).toBe(
      ACCOUNT_POLICY_ACCEPT_PATH,
    );
    expect(localStorageSetItem).not.toHaveBeenCalled();
    expect(sessionStorageSetItem).not.toHaveBeenCalled();
    expect(indexedDbOpen).not.toHaveBeenCalled();
    expect(readFileSync("src/features/account/policy_client.ts", "utf8")).not.toMatch(
      /\b(localStorage|sessionStorage|indexedDB)\b/,
    );
  });
});

describe("legal document href allowlist", () => {
  afterEach(() => {
    vi.unstubAllEnvs();
  });

  it("production_href_allowlist_unchanged", () => {
    vi.unstubAllEnvs();
    expect(safeDocumentHref("https://lewo.app/legal/terms-v1")).toBe(
      "https://lewo.app/legal/terms-v1",
    );
    expect(safeDocumentHref("https://test.lewo.app/legal/terms")).toBeUndefined();
    expect(safeDocumentHref("https://evil.example/legal/terms")).toBeUndefined();
    expect(safeDocumentHref("fixtures://account-policy/terms-v1")).toBeUndefined();

    vi.stubEnv("VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT", "lewo-prod");
    vi.stubEnv("VITE_FIREBASE_PROJECT_ID", "lewo-prod");
    expect(safeDocumentHref("https://lewo.app/legal/terms-v1")).toBe(
      "https://lewo.app/legal/terms-v1",
    );
    expect(safeDocumentHref("https://test.lewo.app/legal/terms")).toBeUndefined();

    vi.unstubAllEnvs();
    vi.stubEnv("VITE_FIREBASE_PROJECT_ID", "lewo-test");
    expect(safeDocumentHref("https://lewo.app/legal/terms-v1")).toBe(
      "https://lewo.app/legal/terms-v1",
    );
    expect(safeDocumentHref("https://test.lewo.app/legal/terms")).toBeUndefined();
  });

  it("isolated_href_allowlist_is_test_origin_only", () => {
    vi.stubEnv("VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT", "lewo-test");
    vi.stubEnv("VITE_FIREBASE_PROJECT_ID", "lewo-test");
    expect(safeDocumentHref("https://test.lewo.app/legal/terms")).toBe(
      "https://test.lewo.app/legal/terms",
    );
    expect(safeDocumentHref("https://lewo.app/legal/terms")).toBeUndefined();
  });

  it("mismatched_vite_pair_links_nothing", () => {
    const mismatchedPairs = [
      ["lewo-test", "lewo-prod"],
      ["lewo-prod", "lewo-test"],
      ["lewo-prod", "demo-project"],
    ] as const;
    for (const [context, projectId] of mismatchedPairs) {
      vi.stubEnv("VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT", context);
      vi.stubEnv("VITE_FIREBASE_PROJECT_ID", projectId);
      expect(safeDocumentHref("https://lewo.app/legal/terms")).toBeUndefined();
      expect(safeDocumentHref("https://lewo.app/legal/terms-v1")).toBeUndefined();
      expect(safeDocumentHref("https://test.lewo.app/legal/terms")).toBeUndefined();
    }
  });
});
