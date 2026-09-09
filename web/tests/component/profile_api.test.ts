import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AuthTokenProviderError } from "@/app/auth/auth_token_provider";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import {
  parseLanguageProfileView,
  parseProfileMutationRequest,
  parseProfileMutationResult,
} from "@/shared/contracts/validate";
import {
  LANGUAGE_PROFILE_MUTATIONS_PATH,
  LANGUAGE_PROFILE_PATH,
  MAX_PROFILE_MUTATION_REQUEST_BYTES,
  MAX_PROFILE_RESPONSE_BYTES,
  createProfileApiClient,
  getLanguageProfile,
  mutateLanguageProfile,
} from "@/features/onboarding/infrastructure/profile_api";

const APPLICATION_ORIGIN = "https://app.example.test";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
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

function requestUrlAt(
  fetchImpl: ReturnType<typeof vi.fn<typeof fetch>>,
  index: number,
): URL {
  const input = fetchImpl.mock.calls[index]?.[0];
  expect(input).toBeInstanceOf(URL);
  return input as URL;
}

function createClient(fetchImpl: typeof fetch): AuthenticatedApiClient {
  return new AuthenticatedApiClient({
    auth: new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    }),
    fetch: fetchImpl,
    origin: APPLICATION_ORIGIN,
  });
}

function validMutationRequest(): Record<string, unknown> {
  return readFixture("mutations/request-valid.json") as Record<string, unknown>;
}

describe("getLanguageProfile", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("GETs the TypeSpec path through the authenticated client with no owner identifiers (FR-AUTH-010)", async () => {
    const profile = readFixture("profile/language-profile-view-valid.json");
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(profile));
    const api = createClient(fetchImpl);

    const result = await getLanguageProfile(api);

    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(parseLanguageProfileView(result.profile).ok).toBe(true);
    }
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    const url = requestUrlAt(fetchImpl, 0);
    expect(url.origin).toBe(APPLICATION_ORIGIN);
    expect(url.pathname).toBe(LANGUAGE_PROFILE_PATH);
    expect(url.search).toBe("");
    expect(url.pathname).not.toMatch(/productUser|accountBinding/i);
    const init = fetchInitAt(fetchImpl, 0);
    expect(init.method).toBe("GET");
    const headers = new Headers(init.headers);
    expect(headers.get("Authorization")).toBe(`Bearer ${FAKE_AUTH_TOKEN}`);
    expect(headers.get("Accept")).toBe("application/json");
    expect(init.body).toBeUndefined();
  });

  it("maps HTTP 404 resource_not_found as a typed api_error", async () => {
    const errorBody = readFixture("errors/resource-not-found.json");
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(errorBody, 404));
    const api = createClient(fetchImpl);

    const result = await getLanguageProfile(api);

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("api_error");
      expect(result.status).toBe(404);
      expect(result.error?.code).toBe("resource_not_found");
    }
  });

  it("maps HTTP 409 account_access_unavailable as a typed api_error", async () => {
    const errorBody = readFixture(
      "errors/account-access-unavailable-get-language-profile.json",
    );
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(errorBody, 409));
    const api = createClient(fetchImpl);

    const result = await getLanguageProfile(api);

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("api_error");
      expect(result.status).toBe(409);
      expect(result.error?.code).toBe("account_access_unavailable");
    }
  });

  it("rejects a 200 body that is not a LanguageProfileView", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({ not: "a profile" }));
    const api = createClient(fetchImpl);

    const result = await getLanguageProfile(api);

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("invalid_profile");
      expect(result.status).toBe(200);
    }
  });

  it("rejects an oversized LanguageProfileView body before schema parse", async () => {
    const oversized = "x".repeat(MAX_PROFILE_RESPONSE_BYTES + 1);
    const fetchImpl = vi.fn<typeof fetch>(
      async () =>
        new Response(oversized, {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
    );
    const api = createClient(fetchImpl);

    const result = await getLanguageProfile(api);

    expect(result).toEqual({
      ok: false,
      reason: "oversized_response",
      status: 200,
    });
  });

  it("fails closed when the token provider has no valid token", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const api = new AuthenticatedApiClient({
      auth: new FakeAuthTokenProvider({ kind: "absent" }),
      fetch: fetchImpl,
      origin: APPLICATION_ORIGIN,
    });

    const error = await getLanguageProfile(api).catch((caught: unknown) => caught);

    expect(error).toBeInstanceOf(AuthTokenProviderError);
    if (error instanceof AuthTokenProviderError) {
      expect(error.code).toBe("authentication_required");
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });
});

describe("mutateLanguageProfile", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("POSTs a contract-valid request through the authenticated client without ownership fields (FR-AUTH-010)", async () => {
    const accepted = readFixture("mutations/accepted.json");
    const request = validMutationRequest();
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(accepted));
    const api = createClient(fetchImpl);

    const result = await mutateLanguageProfile(api, request);

    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.result.kind).toBe("accepted");
      expect(parseProfileMutationResult(result.result).ok).toBe(true);
    }
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    const url = requestUrlAt(fetchImpl, 0);
    expect(url.origin).toBe(APPLICATION_ORIGIN);
    expect(url.pathname).toBe(LANGUAGE_PROFILE_MUTATIONS_PATH);
    expect(url.search).toBe("");
    const init = fetchInitAt(fetchImpl, 0);
    expect(init.method).toBe("POST");
    const headers = new Headers(init.headers);
    expect(headers.get("Authorization")).toBe(`Bearer ${FAKE_AUTH_TOKEN}`);
    expect(headers.get("Content-Type")).toBe("application/json");
    expect(typeof init.body).toBe("string");
    const parsedBody = JSON.parse(String(init.body)) as Record<string, unknown>;
    expect(parseProfileMutationRequest(parsedBody).ok).toBe(true);
    expect(parsedBody).not.toHaveProperty("productUserId");
    expect(parsedBody).not.toHaveProperty("accountBindingId");
    expect(Object.keys(parsedBody).sort()).toEqual(
      [
        "correlationId",
        "learningLanguageOptionId",
        "nativeLanguageOptionId",
        "observedVersion",
        "onboardingSessionId",
        "operationId",
        "screenDocumentId",
        "targetLanguageOptionIds",
      ].sort(),
    );
  });

  it("returns an unchanged ProfileMutationResult without application mapping (T210 deferred)", async () => {
    const unchanged = readFixture("mutations/unchanged.json");
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(unchanged));
    const api = createClient(fetchImpl);

    const result = await mutateLanguageProfile(api, validMutationRequest());

    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.result.kind).toBe("unchanged");
      expect(result.result.changed).toBe(false);
    }
  });

  it("rejects a schema-invalid request before fetch", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const api = createClient(fetchImpl);
    const invalid = readFixture("mutations/schema-negative/too-many-targets.json");

    const result = await mutateLanguageProfile(api, invalid);

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("invalid_request");
      expect(result.issues?.length).toBeGreaterThan(0);
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("rejects ProductUserId on the mutation request before fetch (FR-AUTH-010)", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const api = createClient(fetchImpl);
    const request = {
      ...validMutationRequest(),
      productUserId: "00000000-0000-4000-8000-000000000099",
    };

    const result = await mutateLanguageProfile(api, request);

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("invalid_request");
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("rejects AccountBindingId on the mutation request before fetch (ADR-0007)", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const api = createClient(fetchImpl);
    const request = {
      ...validMutationRequest(),
      accountBindingId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
    };

    const result = await mutateLanguageProfile(api, request);

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("invalid_request");
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("rejects an oversized mutation body before fetch (FR-SEC-002)", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const api = createClient(fetchImpl);
    const request = {
      padding: "x".repeat(MAX_PROFILE_MUTATION_REQUEST_BYTES + 1),
    };

    const result = await mutateLanguageProfile(api, request);

    expect(result).toEqual({ ok: false, reason: "oversized_request" });
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("maps HTTP 409 account_access_unavailable as a typed api_error", async () => {
    const errorBody = readFixture(
      "errors/account-access-unavailable-mutate-language-profile.json",
    );
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(errorBody, 409));
    const api = createClient(fetchImpl);

    const result = await mutateLanguageProfile(api, validMutationRequest());

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("api_error");
      expect(result.status).toBe(409);
      expect(result.error?.code).toBe("account_access_unavailable");
    }
  });

  it("rejects a 200 body that is not a ProfileMutationResult", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({ not: "a result" }));
    const api = createClient(fetchImpl);

    const result = await mutateLanguageProfile(api, validMutationRequest());

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("invalid_result");
      expect(result.status).toBe(200);
    }
  });

  it("fails closed when the token provider has no valid token", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const api = new AuthenticatedApiClient({
      auth: new FakeAuthTokenProvider({ kind: "absent" }),
      fetch: fetchImpl,
      origin: APPLICATION_ORIGIN,
    });

    const error = await mutateLanguageProfile(api, validMutationRequest()).catch(
      (caught: unknown) => caught,
    );

    expect(error).toBeInstanceOf(AuthTokenProviderError);
    if (error instanceof AuthTokenProviderError) {
      expect(error.code).toBe("authentication_required");
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });
});

describe("createProfileApiClient", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("exposes getLanguageProfile and mutateLanguageProfile on the composed client", async () => {
    const profile = readFixture("profile/language-profile-view-valid.json");
    const accepted = readFixture("mutations/accepted.json");
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === LANGUAGE_PROFILE_PATH) {
        return jsonResponse(profile);
      }
      return jsonResponse(accepted);
    });
    const client = createProfileApiClient(createClient(fetchImpl));

    const read = await client.getLanguageProfile();
    expect(read.ok).toBe(true);

    const mutated = await client.mutateLanguageProfile(validMutationRequest());
    expect(mutated.ok).toBe(true);
    expect(fetchImpl).toHaveBeenCalledTimes(2);
  });
});
