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
  parseOnboardingEvent,
  parseOnboardingEventIngestionResult,
} from "@/shared/contracts/validate";
import {
  MAX_ONBOARDING_EVENT_BYTES,
  ONBOARDING_COMPLETED_MEANING,
  ONBOARDING_EVENTS_PATH,
  ONBOARDING_STARTED_MEANING,
  SAFE_FALLBACK_RENDERED_MEANING,
  WEB_EVENT_PLATFORM,
  WEB_EVENT_SCHEMA_VERSION,
  createOnboardingEventClient,
  emitExperimentVariantRendered,
  emitOnboardingCompleted,
  emitOnboardingEvent,
  emitOnboardingExited,
  emitOnboardingStarted,
  emitSafeFallbackRendered,
  emitSynchronizationFailed,
  emitValidationError,
  type ExperimentEventContext,
  type ExperimentVariantRenderedInput,
  type ExposureRenderEvidence,
  type OnboardingCompletedInput,
  type OnboardingExitedInput,
  type OnboardingStartedInput,
  type SafeFallbackRenderedInput,
  type SynchronizationFailedInput,
  type ValidationErrorInput,
} from "@/features/onboarding/application/events";

const APPLICATION_ORIGIN = "https://app.example.test";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

const SEVEN_EVENT_FIXTURES = [
  "events/onboarding-started.json",
  "events/experiment-variant-rendered.json",
  "events/validation-error.json",
  "events/onboarding-completed.json",
  "events/onboarding-exited.json",
  "events/safe-fallback-rendered.json",
  "events/synchronization-failed-account-access-unavailable.json",
] as const;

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

function asRecord(value: unknown): Record<string, unknown> {
  expect(value).toBeTypeOf("object");
  expect(value).not.toBeNull();
  return value as Record<string, unknown>;
}

function envelopeFrom(event: Record<string, unknown>) {
  return {
    eventId: String(event.eventId),
    occurredAt: String(event.occurredAt),
    onboardingSessionId: String(event.onboardingSessionId),
    applicationVersion: String(event.applicationVersion),
    screenDocumentId: String(event.screenDocumentId),
    correlationId: String(event.correlationId),
    experiment: event.experiment as ExperimentEventContext | undefined,
  };
}

function recordedResult(): unknown {
  return readFixture("ingestion/recorded.json");
}

describe("emitOnboardingEvent", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it.each(SEVEN_EVENT_FIXTURES)(
    "POSTs TypeSpec fixture %s through the authenticated client (FR-EXP-009/010)",
    async (relativePath) => {
      const event = asRecord(readFixture(relativePath));
      expect(parseOnboardingEvent(event).ok).toBe(true);
      const ingestion = recordedResult();
      const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(ingestion));
      const api = createClient(fetchImpl);

      const result = await emitOnboardingEvent(api, event);

      expect(result.ok).toBe(true);
      if (result.ok) {
        expect(parseOnboardingEventIngestionResult(result.result).ok).toBe(true);
      }
      expect(fetchImpl).toHaveBeenCalledTimes(1);
      const url = requestUrlAt(fetchImpl, 0);
      expect(url.origin).toBe(APPLICATION_ORIGIN);
      expect(url.pathname).toBe(ONBOARDING_EVENTS_PATH);
      const init = fetchInitAt(fetchImpl, 0);
      expect(init.method).toBe("POST");
      const headers = new Headers(init.headers);
      expect(headers.get("Authorization")).toBe(`Bearer ${FAKE_AUTH_TOKEN}`);
      expect(headers.get("Content-Type")).toBe("application/json");
      const posted = asRecord(JSON.parse(String(init.body)));
      expect(posted.eventId).toBe(event.eventId);
      expect(posted.eventType).toBe(event.eventType);
      expect(posted.schemaVersion).toBe(WEB_EVENT_SCHEMA_VERSION);
      expect(posted.occurredAt).toBe(event.occurredAt);
      expect(posted.onboardingSessionId).toBe(event.onboardingSessionId);
      expect(posted.platform).toBe(WEB_EVENT_PLATFORM);
      expect(posted.applicationVersion).toBe(event.applicationVersion);
      expect(posted.screenDocumentId).toBe(event.screenDocumentId);
      expect(posted.correlationId).toBe(event.correlationId);
    },
  );

  it("rejects a schema-invalid event before fetch", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const api = createClient(fetchImpl);
    const invalid = readFixture("events/schema-negative/unknown-event-type.json");

    const result = await emitOnboardingEvent(api, invalid);

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("invalid_event");
      expect(result.issues?.length).toBeGreaterThan(0);
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("rejects ProductUserId on the event body before fetch (FR-AUTH-010)", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const api = createClient(fetchImpl);
    const event = {
      ...asRecord(readFixture("events/onboarding-started.json")),
      productUserId: "00000000-0000-4000-8000-000000000099",
    };

    const result = await emitOnboardingEvent(api, event);

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("invalid_event");
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("rejects AccountBindingId on the event body before fetch (ADR-0007)", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const api = createClient(fetchImpl);
    const event = {
      ...asRecord(readFixture("events/onboarding-started.json")),
      accountBindingId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
    };

    const result = await emitOnboardingEvent(api, event);

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("invalid_event");
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("rejects an oversized event envelope before fetch (FR-SEC-002)", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const api = createClient(fetchImpl);
    const event = {
      ...asRecord(readFixture("events/onboarding-started.json")),
      padding: "x".repeat(MAX_ONBOARDING_EVENT_BYTES + 1),
    };

    const result = await emitOnboardingEvent(api, event);

    expect(result).toEqual({ ok: false, reason: "oversized_request" });
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("maps HTTP 409 event_identifier_reused as a typed api_error", async () => {
    const errorBody = readFixture("errors/event-identifier-reused.json");
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(errorBody, 409));
    const api = createClient(fetchImpl);

    const result = await emitOnboardingEvent(
      api,
      readFixture("events/onboarding-started.json"),
    );

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("api_error");
      expect(result.status).toBe(409);
      expect(result.error?.code).toBe("event_identifier_reused");
    }
  });

  it("maps HTTP 409 account_access_unavailable as a typed api_error", async () => {
    const errorBody = readFixture(
      "errors/account-access-unavailable-ingest-onboarding-event.json",
    );
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(errorBody, 409));
    const api = createClient(fetchImpl);

    const result = await emitOnboardingEvent(
      api,
      readFixture("events/onboarding-started.json"),
    );

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("api_error");
      expect(result.status).toBe(409);
      expect(result.error?.code).toBe("account_access_unavailable");
    }
  });

  it("parses counted and diagnostic_only ingestion results (FR-EXP-010)", async () => {
    const counted = readFixture("ingestion/counted.json");
    const diagnostic = readFixture("ingestion/diagnostic-only.json");
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(counted));
    const api = createClient(fetchImpl);

    const countedResult = await emitOnboardingEvent(
      api,
      readFixture("events/experiment-variant-rendered.json"),
    );
    expect(countedResult.ok).toBe(true);
    if (countedResult.ok) {
      expect(countedResult.result.kind).toBe("counted");
      expect(countedResult.result.canonicalExposureAt).toBeDefined();
      expect(countedResult.result.receivedAt).toBeDefined();
    }

    fetchImpl.mockImplementationOnce(async () => jsonResponse(diagnostic));
    const diagnosticResult = await emitOnboardingEvent(
      api,
      readFixture("events/experiment-variant-rendered.json"),
    );
    expect(diagnosticResult.ok).toBe(true);
    if (diagnosticResult.ok) {
      expect(diagnosticResult.result.kind).toBe("diagnostic_only");
      expect(diagnosticResult.result.reason).toBe("anchor_expired");
    }
  });

  it("rejects a 200 body that is not an OnboardingEventIngestionResult", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({ not: "a result" }));
    const api = createClient(fetchImpl);

    const result = await emitOnboardingEvent(
      api,
      readFixture("events/onboarding-started.json"),
    );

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

    const error = await emitOnboardingEvent(
      api,
      readFixture("events/onboarding-started.json"),
    ).catch((caught: unknown) => caught);

    expect(error).toBeInstanceOf(AuthTokenProviderError);
    if (error instanceof AuthTokenProviderError) {
      expect(error.code).toBe("authentication_required");
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });
});

describe("typed event emitters", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("stamps onboarding_started meaning first_interactive_content_operable (FR-EXP-009)", async () => {
    const fixture = asRecord(readFixture("events/onboarding-started.json"));
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(recordedResult()));
    const api = createClient(fetchImpl);
    const input: OnboardingStartedInput = {
      ...envelopeFrom(fixture),
      operationId: String(fixture.operationId),
    };

    const result = await emitOnboardingStarted(api, input);

    expect(result.ok).toBe(true);
    const posted = asRecord(JSON.parse(String(fetchInitAt(fetchImpl, 0).body)));
    expect(posted.eventType).toBe("onboarding_started");
    expect(posted.meaning).toBe(ONBOARDING_STARTED_MEANING);
    expect(posted.platform).toBe(WEB_EVENT_PLATFORM);
    expect(parseOnboardingEvent(posted).ok).toBe(true);
  });

  it("requires experiment, assignment, and operable render evidence for experiment_variant_rendered (FR-EXP-007/010)", async () => {
    const fixture = asRecord(readFixture("events/experiment-variant-rendered.json"));
    const fetchImpl = vi.fn<typeof fetch>(async () =>
      jsonResponse(readFixture("ingestion/counted.json")),
    );
    const api = createClient(fetchImpl);
    const input: ExperimentVariantRenderedInput = {
      ...envelopeFrom(fixture),
      operationId: String(fixture.operationId),
      experiment: fixture.experiment as ExperimentEventContext,
      renderEvidence: fixture.renderEvidence as ExposureRenderEvidence,
    };

    const result = await emitExperimentVariantRendered(api, input);

    expect(result.ok).toBe(true);
    const posted = asRecord(JSON.parse(String(fetchInitAt(fetchImpl, 0).body)));
    expect(posted.eventType).toBe("experiment_variant_rendered");
    expect(posted.experiment).toEqual(fixture.experiment);
    expect(posted.renderEvidence).toEqual({
      visible: true,
      inAccessibilityTree: true,
      operable: true,
      timing: fixture.renderEvidence && asRecord(fixture.renderEvidence).timing,
    });
    expect(parseOnboardingEvent(posted).ok).toBe(true);
  });

  it("rejects experiment_variant_rendered without operable evidence before fetch", async () => {
    const fixture = asRecord(readFixture("events/experiment-variant-rendered.json"));
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const api = createClient(fetchImpl);
    const evidence = asRecord(fixture.renderEvidence);

    const result = await emitExperimentVariantRendered(api, {
      ...envelopeFrom(fixture),
      operationId: String(fixture.operationId),
      experiment: fixture.experiment as ExperimentEventContext,
      renderEvidence: {
        ...evidence,
        visible: false,
      } as unknown as ExposureRenderEvidence,
    });

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("invalid_event");
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("emits validation_error with preventedAction and issues", async () => {
    const fixture = asRecord(readFixture("events/validation-error.json"));
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(recordedResult()));
    const api = createClient(fetchImpl);
    const input: ValidationErrorInput = {
      ...envelopeFrom(fixture),
      operationId: String(fixture.operationId),
      preventedAction: fixture.preventedAction as "advance" | "save",
      issues: fixture.issues as ValidationErrorInput["issues"],
    };

    const result = await emitValidationError(api, input);

    expect(result.ok).toBe(true);
    const posted = asRecord(JSON.parse(String(fetchInitAt(fetchImpl, 0).body)));
    expect(posted.eventType).toBe("validation_error");
    expect(posted.preventedAction).toBe("advance");
    expect(posted.issues).toEqual(fixture.issues);
  });

  it("stamps onboarding_completed meaning accepted_first_language_set (FR-EXP-009)", async () => {
    const fixture = asRecord(readFixture("events/onboarding-completed.json"));
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(recordedResult()));
    const api = createClient(fetchImpl);
    const input: OnboardingCompletedInput = {
      ...envelopeFrom(fixture),
      operationId: String(fixture.operationId),
      languageSetId: String(fixture.languageSetId),
      languageSetVersion: Number(fixture.languageSetVersion),
    };

    const result = await emitOnboardingCompleted(api, input);

    expect(result.ok).toBe(true);
    const posted = asRecord(JSON.parse(String(fetchInitAt(fetchImpl, 0).body)));
    expect(posted.eventType).toBe("onboarding_completed");
    expect(posted.meaning).toBe(ONBOARDING_COMPLETED_MEANING);
    expect(posted.languageSetId).toBe(fixture.languageSetId);
    expect(posted.languageSetVersion).toBe(1);
  });

  it("emits onboarding_exited without treating it as abandonment", async () => {
    const fixture = asRecord(readFixture("events/onboarding-exited.json"));
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(recordedResult()));
    const api = createClient(fetchImpl);
    const input: OnboardingExitedInput = {
      ...envelopeFrom(fixture),
      operationId: String(fixture.operationId),
      reason: fixture.reason as OnboardingExitedInput["reason"],
    };

    const result = await emitOnboardingExited(api, input);

    expect(result.ok).toBe(true);
    const posted = asRecord(JSON.parse(String(fetchInitAt(fetchImpl, 0).body)));
    expect(posted.eventType).toBe("onboarding_exited");
    expect(posted.reason).toBe("user_selected_exit");
    expect(posted.eventType).not.toBe("experiment_abandoned");
  });

  it("stamps safe_fallback_rendered meaning local_fallback_operable (FR-EXP-009)", async () => {
    const fixture = asRecord(readFixture("events/safe-fallback-rendered.json"));
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(recordedResult()));
    const api = createClient(fetchImpl);
    const input: SafeFallbackRenderedInput = {
      ...envelopeFrom(fixture),
      operationId: String(fixture.operationId),
      reason: fixture.reason as SafeFallbackRenderedInput["reason"],
      failedSectionId: String(fixture.failedSectionId),
    };

    const result = await emitSafeFallbackRendered(api, input);

    expect(result.ok).toBe(true);
    const posted = asRecord(JSON.parse(String(fetchInitAt(fetchImpl, 0).body)));
    expect(posted.eventType).toBe("safe_fallback_rendered");
    expect(posted.meaning).toBe(SAFE_FALLBACK_RENDERED_MEANING);
    expect(posted.failedSectionId).toBe(fixture.failedSectionId);
  });

  it("emits synchronization_failed with typed resultCode", async () => {
    const fixture = asRecord(
      readFixture("events/synchronization-failed-account-access-unavailable.json"),
    );
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(recordedResult()));
    const api = createClient(fetchImpl);
    const input: SynchronizationFailedInput = {
      ...envelopeFrom(fixture),
      operationId: String(fixture.operationId),
      resultCode: fixture.resultCode as SynchronizationFailedInput["resultCode"],
      retryable: Boolean(fixture.retryable),
      attemptNumber: Number(fixture.attemptNumber),
    };

    const result = await emitSynchronizationFailed(api, input);

    expect(result.ok).toBe(true);
    const posted = asRecord(JSON.parse(String(fetchInitAt(fetchImpl, 0).body)));
    expect(posted.eventType).toBe("synchronization_failed");
    expect(posted.resultCode).toBe("account_access_unavailable");
    expect(posted.retryable).toBe(false);
    expect(posted.attemptNumber).toBe(1);
  });
});

describe("createOnboardingEventClient", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("exposes all seven typed emitters plus generic emit", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(recordedResult()));
    const client = createOnboardingEventClient(createClient(fetchImpl));
    const started = asRecord(readFixture("events/onboarding-started.json"));

    const generic = await client.emit(started);
    expect(generic.ok).toBe(true);

    const typed = await client.emitOnboardingStarted({
      ...envelopeFrom(started),
      operationId: String(started.operationId),
    });
    expect(typed.ok).toBe(true);
    expect(fetchImpl).toHaveBeenCalledTimes(2);
    expect(typeof client.emitExperimentVariantRendered).toBe("function");
    expect(typeof client.emitValidationError).toBe("function");
    expect(typeof client.emitOnboardingCompleted).toBe("function");
    expect(typeof client.emitOnboardingExited).toBe("function");
    expect(typeof client.emitSafeFallbackRendered).toBe("function");
    expect(typeof client.emitSynchronizationFailed).toBe("function");
  });
});
