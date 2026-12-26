import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AuthTokenProviderError } from "@/app/auth/auth_token_provider";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import { parseClientCapabilities } from "@/shared/contracts/validate";
import {
  SCREEN_ACTION_TYPES,
  SCREEN_COMPONENT_TYPES,
} from "@/features/onboarding/interface/renderer/registry";
import {
  createCompactRendererRegistry,
  createGuidedRendererRegistry,
  createRendererRegistry,
} from "@/features/onboarding/interface/renderer";
import {
  DEFAULT_PRESENTATION_LOCALE,
  DEFAULT_WEB_APPLICATION_VERSION,
  MAX_SCREEN_DOCUMENT_BYTES,
  SCREEN_RESOLVE_PATH,
  WEB_CLIENT_PLATFORM,
  WEB_CONTRACT_MAJOR,
  WEB_DOCUMENT_SCHEMA_VERSIONS,
  createScreenResolveClient,
  reportClientCapabilities,
  resolveScreenDocument,
} from "@/features/onboarding/application/resolve_screen";
import { PRESENTATION_LOCALES, resolvePresentationLocale } from "@/shared/i18n";
import { withCatalogueScreen } from "./catalogue_options";

const APPLICATION_ORIGIN = "https://app.example.test";
const SAMPLE_OPERATION_ID = "550e8400-e29b-41d4-a716-446655440000";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../contracts/onboarding/fixtures/v1",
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

describe("reportClientCapabilities", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("reports platform, version, schemas, components, variants, actions, and locale (FR-SCR-006)", () => {
    const capabilities = reportClientCapabilities();

    expect(capabilities.contractMajor).toBe(WEB_CONTRACT_MAJOR);
    expect(capabilities.platform).toBe(WEB_CLIENT_PLATFORM);
    expect(capabilities.platform).toBe("web");
    expect(capabilities.applicationVersion).toBe(DEFAULT_WEB_APPLICATION_VERSION);
    expect(capabilities.requestedPresentationLocale).toBe(
      resolvePresentationLocale(navigator.language),
    );
    expect(capabilities.documentSchemaVersions).toEqual([
      ...WEB_DOCUMENT_SCHEMA_VERSIONS,
    ]);
    expect(capabilities.supportedComponents).toEqual([...SCREEN_COMPONENT_TYPES]);
    expect(capabilities.supportedActions).toEqual([...SCREEN_ACTION_TYPES]);
    expect(capabilities.supportedVariants).toEqual([
      "default",
      "guided",
      "compact",
    ]);
    expect(capabilities.supportedLocales).toEqual([...PRESENTATION_LOCALES]);
    expect(capabilities.supportedExtensions).toBeUndefined();

    const parsed = parseClientCapabilities(capabilities);
    expect(parsed.ok, JSON.stringify(parsed)).toBe(true);
  });

  it("maps navigator.language onto a catalog locale, ar and he onto en (T240)", () => {
    const language = vi.spyOn(window.navigator, "language", "get");
    language.mockReturnValue("ar-SA");
    expect(reportClientCapabilities().requestedPresentationLocale).toBe("en");
    language.mockReturnValue("he-IL");
    expect(reportClientCapabilities().requestedPresentationLocale).toBe("en");
    expect(reportClientCapabilities().supportedLocales).toEqual(["en"]);
    language.mockReturnValue("en-US");
    expect(reportClientCapabilities().requestedPresentationLocale).toBe(
      DEFAULT_PRESENTATION_LOCALE,
    );
  });

  it("accepts the contract baseline-v1 capabilities fixture", () => {
    const fixture = readFixture("capabilities/baseline-v1.json");
    expect(parseClientCapabilities(fixture).ok).toBe(true);
  });

  it("omits compact when the guided registry has no compact renderer", () => {
    const capabilities = reportClientCapabilities({
      registry: createGuidedRendererRegistry(),
    });

    expect(capabilities.supportedComponents).not.toContain(
      "compact_language_profile_selector",
    );
    expect(capabilities.supportedVariants).toEqual(["default", "guided"]);
    expect(capabilities.supportedComponents).toContain("language_role_selector");
    expect(capabilities.supportedComponents).toContain(
      "learning_language_selector_fallback",
    );
    expect(parseClientCapabilities(capabilities).ok).toBe(true);
  });

  it("includes compact when the compact-capable registry is registered", () => {
    const capabilities = reportClientCapabilities({
      registry: createCompactRendererRegistry(),
    });

    expect(capabilities.supportedComponents).toContain(
      "compact_language_profile_selector",
    );
    expect(capabilities.supportedVariants).toContain("compact");
    expect(parseClientCapabilities(capabilities).ok).toBe(true);
  });

  it("fails schema validation when the registry reports no components", () => {
    const capabilities = reportClientCapabilities({
      registry: createRendererRegistry(),
    });
    expect(capabilities.supportedComponents).toEqual([]);
    expect(parseClientCapabilities(capabilities).ok).toBe(false);
  });
});

describe("resolveScreenDocument", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("POSTs operationId and validated capabilities through the authenticated client", async () => {
    const document = withCatalogueScreen(
      readFixture("screen-document/guided-without-assignment-no-timing-anchor.json"),
    );
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(document));
    const api = createClient(fetchImpl);
    const capabilities = reportClientCapabilities({
      registry: createGuidedRendererRegistry(),
    });

    const result = await resolveScreenDocument(api, {
      operationId: SAMPLE_OPERATION_ID,
      capabilities,
    });

    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.document.screenDocumentId).toBeDefined();
      expect(result.document.operationId).toBeDefined();
    }
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    const url = requestUrlAt(fetchImpl, 0);
    expect(url.origin).toBe(APPLICATION_ORIGIN);
    expect(url.pathname).toBe(SCREEN_RESOLVE_PATH);
    const init = fetchInitAt(fetchImpl, 0);
    expect(init.method).toBe("POST");
    const headers = new Headers(init.headers);
    expect(headers.get("Authorization")).toBe(`Bearer ${FAKE_AUTH_TOKEN}`);
    expect(headers.get("Content-Type")).toBe("application/json");
    expect(typeof init.body).toBe("string");
    const parsedBody = JSON.parse(String(init.body)) as {
      operationId: string;
      capabilities: unknown;
    };
    expect(parsedBody.operationId).toBe(SAMPLE_OPERATION_ID);
    expect(parseClientCapabilities(parsedBody.capabilities).ok).toBe(true);
    expect(parsedBody.capabilities).toMatchObject({
      platform: "web",
      contractMajor: 1,
      applicationVersion: DEFAULT_WEB_APPLICATION_VERSION,
    });
  });

  it("rejects an invalid OperationId before fetch", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const api = createClient(fetchImpl);

    const result = await resolveScreenDocument(api, {
      operationId: "not-a-uuid",
    });

    expect(result).toEqual({ ok: false, reason: "invalid_operation_id" });
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("rejects schema-invalid capabilities before fetch", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const api = createClient(fetchImpl);

    const result = await resolveScreenDocument(api, {
      operationId: SAMPLE_OPERATION_ID,
      capabilitiesOptions: { registry: createRendererRegistry() },
    });

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("invalid_capabilities");
      expect(result.issues?.length).toBeGreaterThan(0);
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("maps HTTP 406 screen_compatibility_unavailable without treating it as a document", async () => {
    const errorBody = readFixture("errors/screen-compatibility-unavailable.json");
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(errorBody, 406));
    const api = createClient(fetchImpl);

    const result = await resolveScreenDocument(api, {
      operationId: SAMPLE_OPERATION_ID,
    });

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("screen_compatibility_unavailable");
      expect(result.status).toBe(406);
      expect(result.error?.code).toBe("screen_compatibility_unavailable");
      expect(result.error?.screenDocumentId).toBeDefined();
      expect(result.error?.onboardingSessionId).toBeDefined();
    }
  });

  it("maps HTTP 409 account_access_unavailable as a typed api_error", async () => {
    const errorBody = readFixture(
      "errors/account-access-unavailable-resolve-screen-document.json",
    );
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(errorBody, 409));
    const api = createClient(fetchImpl);

    const result = await resolveScreenDocument(api, {
      operationId: SAMPLE_OPERATION_ID,
    });

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("api_error");
      expect(result.status).toBe(409);
      expect(result.error?.code).toBe("account_access_unavailable");
    }
  });

  it("rejects an oversized ScreenDocument body before schema parse (FR-SEC-002)", async () => {
    const oversized = "x".repeat(MAX_SCREEN_DOCUMENT_BYTES + 1);
    const fetchImpl = vi.fn<typeof fetch>(
      async () =>
        new Response(oversized, {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
    );
    const api = createClient(fetchImpl);

    const result = await resolveScreenDocument(api, {
      operationId: SAMPLE_OPERATION_ID,
    });

    expect(result).toEqual({
      ok: false,
      reason: "oversized_document",
      status: 200,
    });
  });

  it("rejects a 200 body that is not a ScreenDocument", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({ not: "a document" }));
    const api = createClient(fetchImpl);

    const result = await resolveScreenDocument(api, {
      operationId: SAMPLE_OPERATION_ID,
    });

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("invalid_document");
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

    const error = await resolveScreenDocument(api, {
      operationId: SAMPLE_OPERATION_ID,
    }).catch((caught: unknown) => caught);

    expect(error).toBeInstanceOf(AuthTokenProviderError);
    if (error instanceof AuthTokenProviderError) {
      expect(error.code).toBe("authentication_required");
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("exposes reportCapabilities and resolve on the composed client", async () => {
    const document = withCatalogueScreen(
      readFixture("screen-document/guided-without-assignment-no-timing-anchor.json"),
    );
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(document));
    const client = createScreenResolveClient(createClient(fetchImpl));

    const reported = client.reportCapabilities({
      requestedPresentationLocale: "en",
      supportedLocales: ["en", "en-GB"],
    });
    expect(reported.supportedLocales).toEqual(["en", "en-GB"]);
    expect(parseClientCapabilities(reported).ok).toBe(true);

    const result = await client.resolve({
      operationId: SAMPLE_OPERATION_ID,
      capabilities: reported,
    });
    expect(result.ok).toBe(true);
  });
});
