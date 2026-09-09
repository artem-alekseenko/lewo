/**
 * Onboarding event emitters (T212).
 *
 * FR-EXP-009: this module emits the seven closed TypeSpec variants
 * (`onboarding_started`, `experiment_variant_rendered`, `validation_error`,
 * `onboarding_completed`, `onboarding_exited`, `safe_fallback_rendered`,
 * `synchronization_failed`) with the required meaning literals. FR-EXP-010:
 * every request includes the v1 envelope (`eventId`, `eventType`,
 * `schemaVersion`, `occurredAt`, session, platform, application version,
 * document, correlation) plus applicable experiment/assignment/operation
 * identifiers. T163: POST `/api/v1/onboarding/events` through T189
 * AuthenticatedApiClient. FR-SEC-002: event envelopes MUST be at most 16 KiB
 * before fetch. ADR-0007: the body never carries AccountBindingId or
 * ProductUserId.
 *
 * Exposure-gate evidence collection is T213 (`exposure_gate.ts`). Controller
 * composition remains T217. This module does not import Vue, a router, or a
 * global state library. `occurredAt` is caller-supplied (best available
 * occurrence time); this client does not substitute wall-clock or receipt time.
 */

import type { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import type {
  ContractIssue,
  OnboardingEvent,
  OnboardingEventIngestionResult,
} from "@/shared/contracts/types";
import {
  parseApiError,
  parseOnboardingEvent,
  parseOnboardingEventIngestionResult,
} from "@/shared/contracts/validate";

/** TypeSpec `ingestOnboardingEvent` path (ADR-0003 `/api/v1`). */
export const ONBOARDING_EVENTS_PATH = "/api/v1/onboarding/events";

/** FR-SEC-002: event envelopes MUST be at most 16 KiB. */
export const MAX_ONBOARDING_EVENT_BYTES = 16 * 1024;

/**
 * Client bound for OnboardingEventIngestionResult bodies.
 * Same family as the FR-SEC-002 event-envelope ceiling.
 */
export const MAX_ONBOARDING_EVENT_RESPONSE_BYTES = 16 * 1024;

/** v1 event schema the web client emits (fixtures use `"1"`). */
export const WEB_EVENT_SCHEMA_VERSION = "1";

export const WEB_EVENT_PLATFORM = "web" as const;

export const ONBOARDING_EVENT_TYPES = [
  "onboarding_started",
  "experiment_variant_rendered",
  "validation_error",
  "onboarding_completed",
  "onboarding_exited",
  "safe_fallback_rendered",
  "synchronization_failed",
] as const;

export type OnboardingEventType = (typeof ONBOARDING_EVENT_TYPES)[number];

export const ONBOARDING_STARTED_MEANING = "first_interactive_content_operable" as const;
export const ONBOARDING_COMPLETED_MEANING = "accepted_first_language_set" as const;
export const SAFE_FALLBACK_RENDERED_MEANING = "local_fallback_operable" as const;

export const ONBOARDING_EXIT_REASONS = [
  "user_selected_exit",
  "user_closed_onboarding",
  "user_navigated_away",
] as const;

export type OnboardingExitReason = (typeof ONBOARDING_EXIT_REASONS)[number];

export const SAFE_FALLBACK_REASONS = [
  "unsupported_required_component",
  "unsupported_required_action",
  "document_incompatible",
  "document_expired",
  "cached_document_invalid",
] as const;

export type SafeFallbackReason = (typeof SAFE_FALLBACK_REASONS)[number];

export const SYNCHRONIZATION_FAILURE_CODES = [
  "authentication_required",
  "token_expired",
  "invalid_token",
  "identity_not_mappable",
  "consent_required",
  "account_disabled",
  "account_deleted",
  "account_access_unavailable",
  "eligibility_unavailable",
  "resource_not_found",
  "language_set_version_conflict",
  "operation_identifier_reused",
  "operation_expired",
  "input_limit_exceeded",
  "native_language_required",
  "learning_language_required",
  "native_language_is_target",
  "target_language_required",
  "target_language_limit_exceeded",
  "duplicate_target_language",
  "unsupported_language",
  "writing_system_required",
  "rate_limit_exceeded",
  "authentication_unavailable",
] as const;

export type SynchronizationFailureCode =
  (typeof SYNCHRONIZATION_FAILURE_CODES)[number];

export const EVENT_EMITTER_FAILURE_REASONS = [
  "invalid_event",
  "oversized_request",
  "oversized_response",
  "invalid_result",
  "invalid_error",
  "api_error",
] as const;

export type EventEmitterFailureReason =
  (typeof EVENT_EMITTER_FAILURE_REASONS)[number];

type EventEmitterFailure = {
  readonly ok: false;
  readonly reason: EventEmitterFailureReason;
  readonly status?: number;
  readonly error?: Record<string, unknown>;
  readonly issues?: readonly ContractIssue[];
};

export type EmitOnboardingEventResult =
  | {
      readonly ok: true;
      readonly result: OnboardingEventIngestionResult;
    }
  | EventEmitterFailure;

export type ExperimentEventContext = {
  readonly experimentKey: string;
  readonly experimentVersion: string;
  readonly assignmentId: string;
  readonly variant: "guided" | "compact";
};

export type EventEnvelopeInput = {
  readonly eventId: string;
  readonly occurredAt: string;
  readonly onboardingSessionId: string;
  readonly applicationVersion: string;
  readonly screenDocumentId: string;
  readonly correlationId: string;
  readonly experiment?: ExperimentEventContext;
};

export type AnchoredElapsedTimingEvidence = {
  readonly anchorId: string;
  readonly token: string;
  readonly elapsedMilliseconds: number;
  readonly clientOccurredAt?: string;
};

export type ClockDiscontinuityTimingEvidence = {
  readonly anchorId: string;
  readonly token: string;
  readonly kind: "clock_discontinuity";
  readonly clientOccurredAt?: string;
};

export type RenderTimingEvidence =
  | AnchoredElapsedTimingEvidence
  | ClockDiscontinuityTimingEvidence;

export type ExposureRenderEvidence = {
  readonly visible: true;
  readonly inAccessibilityTree: true;
  readonly operable: true;
  readonly timing: RenderTimingEvidence;
};

export type ProfileValidationIssueInput = {
  readonly code: string;
  readonly field: string;
  readonly messageId: string;
  readonly arguments?: readonly unknown[];
};

export type OnboardingStartedInput = EventEnvelopeInput & {
  readonly operationId: string;
};

export type ExperimentVariantRenderedInput = EventEnvelopeInput & {
  readonly operationId: string;
  readonly experiment: ExperimentEventContext;
  readonly renderEvidence: ExposureRenderEvidence;
};

export type ValidationErrorInput = EventEnvelopeInput & {
  readonly operationId: string;
  readonly preventedAction: "advance" | "save";
  readonly issues: readonly ProfileValidationIssueInput[];
};

export type OnboardingCompletedInput = EventEnvelopeInput & {
  readonly operationId: string;
  readonly languageSetId: string;
  readonly languageSetVersion: number;
};

export type OnboardingExitedInput = EventEnvelopeInput & {
  readonly operationId: string;
  readonly reason: OnboardingExitReason;
};

export type SafeFallbackRenderedInput = EventEnvelopeInput & {
  readonly operationId?: string;
  readonly reason: SafeFallbackReason;
  readonly failedSectionId?: string;
};

export type SynchronizationFailedInput = EventEnvelopeInput & {
  readonly operationId: string;
  readonly resultCode: SynchronizationFailureCode;
  readonly retryable: boolean;
  readonly attemptNumber: number;
};

const encoder = new TextEncoder();

const OWNERSHIP_REQUEST_KEYS = ["productUserId", "accountBindingId"] as const;

function rejected(
  reason: EventEmitterFailureReason,
  extras: Omit<EventEmitterFailure, "ok" | "reason"> = {},
): EventEmitterFailure {
  return { ok: false, reason, ...extras };
}

function utf8ByteLength(value: string): number {
  return encoder.encode(value).byteLength;
}

function serializeJson(value: unknown): string | undefined {
  try {
    return JSON.stringify(value);
  } catch {
    return undefined;
  }
}

function requestHasOwnershipFields(value: unknown): boolean {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return false;
  }
  const record = value as Record<string, unknown>;
  return OWNERSHIP_REQUEST_KEYS.some((key) =>
    Object.prototype.hasOwnProperty.call(record, key),
  );
}

function isWebPlatform(value: unknown): boolean {
  return value === WEB_EVENT_PLATFORM;
}

async function readBoundedBody(
  response: Response,
): Promise<
  | { kind: "ok"; value: unknown }
  | { kind: "oversized" }
  | { kind: "invalid_json" }
> {
  const buffer = await response.arrayBuffer();
  if (buffer.byteLength > MAX_ONBOARDING_EVENT_RESPONSE_BYTES) {
    return { kind: "oversized" };
  }
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true }).decode(buffer);
  } catch {
    return { kind: "invalid_json" };
  }
  if (text.length === 0) {
    return { kind: "invalid_json" };
  }
  try {
    return { kind: "ok", value: JSON.parse(text) as unknown };
  } catch {
    return { kind: "invalid_json" };
  }
}

function mapErrorBody(
  status: number,
  body: { kind: "ok"; value: unknown } | { kind: "oversized" } | { kind: "invalid_json" },
): EventEmitterFailure {
  if (body.kind === "oversized") {
    return rejected("oversized_response", { status });
  }
  if (body.kind !== "ok") {
    return rejected("invalid_error", { status });
  }
  const parsedError = parseApiError(body.value);
  if (!parsedError.ok) {
    return rejected("invalid_error", {
      status,
      issues: parsedError.issues,
    });
  }
  return rejected("api_error", { status, error: parsedError.value });
}

function preparedEventBody(
  event: unknown,
):
  | { ok: true; json: string; event: OnboardingEvent }
  | { ok: false; failure: EventEmitterFailure } {
  if (requestHasOwnershipFields(event)) {
    return {
      ok: false,
      failure: rejected("invalid_event", {
        issues: [
          {
            path: "",
            message:
              "OnboardingEvent must not carry ProductUserId or AccountBindingId",
          },
        ],
      }),
    };
  }

  const serialized = serializeJson(event);
  if (serialized === undefined) {
    return { ok: false, failure: rejected("invalid_event") };
  }
  if (utf8ByteLength(serialized) > MAX_ONBOARDING_EVENT_BYTES) {
    return { ok: false, failure: rejected("oversized_request") };
  }

  const parsed = parseOnboardingEvent(event);
  if (!parsed.ok) {
    return {
      ok: false,
      failure: rejected("invalid_event", { issues: parsed.issues }),
    };
  }

  if (!isWebPlatform(parsed.value.platform)) {
    return {
      ok: false,
      failure: rejected("invalid_event", {
        issues: [
          {
            path: "/platform",
            message: "web event emitters send platform web only",
          },
        ],
      }),
    };
  }

  const json = serializeJson(parsed.value);
  if (json === undefined) {
    return { ok: false, failure: rejected("invalid_event") };
  }
  if (utf8ByteLength(json) > MAX_ONBOARDING_EVENT_BYTES) {
    return { ok: false, failure: rejected("oversized_request") };
  }
  return { ok: true, json, event: parsed.value };
}

function envelopeFields(input: EventEnvelopeInput): Record<string, unknown> {
  const envelope: Record<string, unknown> = {
    eventId: input.eventId,
    schemaVersion: WEB_EVENT_SCHEMA_VERSION,
    occurredAt: input.occurredAt,
    onboardingSessionId: input.onboardingSessionId,
    platform: WEB_EVENT_PLATFORM,
    applicationVersion: input.applicationVersion,
    screenDocumentId: input.screenDocumentId,
    correlationId: input.correlationId,
  };
  if (input.experiment !== undefined) {
    envelope.experiment = input.experiment;
  }
  return envelope;
}

/**
 * POST one TypeSpec OnboardingEvent through the authenticated client.
 * Auth/transport failures from AuthenticatedApiClient propagate fail-closed.
 */
export async function emitOnboardingEvent(
  api: AuthenticatedApiClient,
  event: unknown,
): Promise<EmitOnboardingEventResult> {
  const prepared = preparedEventBody(event);
  if (!prepared.ok) {
    return prepared.failure;
  }

  const response = await api.request(ONBOARDING_EVENTS_PATH, {
    method: "POST",
    headers: {
      Accept: "application/json",
      "Content-Type": "application/json",
    },
    body: prepared.json,
  });

  const body = await readBoundedBody(response);
  if (response.status === 200) {
    if (body.kind === "oversized") {
      return rejected("oversized_response", { status: 200 });
    }
    if (body.kind !== "ok") {
      return rejected("invalid_result", { status: 200 });
    }
    const parsed = parseOnboardingEventIngestionResult(body.value);
    if (!parsed.ok) {
      return rejected("invalid_result", {
        status: 200,
        issues: parsed.issues,
      });
    }
    return { ok: true, result: parsed.value };
  }

  return mapErrorBody(response.status, body);
}

export async function emitOnboardingStarted(
  api: AuthenticatedApiClient,
  input: OnboardingStartedInput,
): Promise<EmitOnboardingEventResult> {
  return emitOnboardingEvent(api, {
    ...envelopeFields(input),
    eventType: "onboarding_started",
    operationId: input.operationId,
    meaning: ONBOARDING_STARTED_MEANING,
  });
}

export async function emitExperimentVariantRendered(
  api: AuthenticatedApiClient,
  input: ExperimentVariantRenderedInput,
): Promise<EmitOnboardingEventResult> {
  return emitOnboardingEvent(api, {
    ...envelopeFields(input),
    eventType: "experiment_variant_rendered",
    operationId: input.operationId,
    experiment: input.experiment,
    renderEvidence: input.renderEvidence,
  });
}

export async function emitValidationError(
  api: AuthenticatedApiClient,
  input: ValidationErrorInput,
): Promise<EmitOnboardingEventResult> {
  return emitOnboardingEvent(api, {
    ...envelopeFields(input),
    eventType: "validation_error",
    operationId: input.operationId,
    preventedAction: input.preventedAction,
    issues: input.issues,
  });
}

export async function emitOnboardingCompleted(
  api: AuthenticatedApiClient,
  input: OnboardingCompletedInput,
): Promise<EmitOnboardingEventResult> {
  return emitOnboardingEvent(api, {
    ...envelopeFields(input),
    eventType: "onboarding_completed",
    operationId: input.operationId,
    languageSetId: input.languageSetId,
    languageSetVersion: input.languageSetVersion,
    meaning: ONBOARDING_COMPLETED_MEANING,
  });
}

export async function emitOnboardingExited(
  api: AuthenticatedApiClient,
  input: OnboardingExitedInput,
): Promise<EmitOnboardingEventResult> {
  return emitOnboardingEvent(api, {
    ...envelopeFields(input),
    eventType: "onboarding_exited",
    operationId: input.operationId,
    reason: input.reason,
  });
}

export async function emitSafeFallbackRendered(
  api: AuthenticatedApiClient,
  input: SafeFallbackRenderedInput,
): Promise<EmitOnboardingEventResult> {
  const event: Record<string, unknown> = {
    ...envelopeFields(input),
    eventType: "safe_fallback_rendered",
    reason: input.reason,
    meaning: SAFE_FALLBACK_RENDERED_MEANING,
  };
  if (input.operationId !== undefined) {
    event.operationId = input.operationId;
  }
  if (input.failedSectionId !== undefined) {
    event.failedSectionId = input.failedSectionId;
  }
  return emitOnboardingEvent(api, event);
}

export async function emitSynchronizationFailed(
  api: AuthenticatedApiClient,
  input: SynchronizationFailedInput,
): Promise<EmitOnboardingEventResult> {
  return emitOnboardingEvent(api, {
    ...envelopeFields(input),
    eventType: "synchronization_failed",
    operationId: input.operationId,
    resultCode: input.resultCode,
    retryable: input.retryable,
    attemptNumber: input.attemptNumber,
  });
}

export type OnboardingEventClient = {
  emit(event: unknown): Promise<EmitOnboardingEventResult>;
  emitOnboardingStarted(
    input: OnboardingStartedInput,
  ): Promise<EmitOnboardingEventResult>;
  emitExperimentVariantRendered(
    input: ExperimentVariantRenderedInput,
  ): Promise<EmitOnboardingEventResult>;
  emitValidationError(
    input: ValidationErrorInput,
  ): Promise<EmitOnboardingEventResult>;
  emitOnboardingCompleted(
    input: OnboardingCompletedInput,
  ): Promise<EmitOnboardingEventResult>;
  emitOnboardingExited(
    input: OnboardingExitedInput,
  ): Promise<EmitOnboardingEventResult>;
  emitSafeFallbackRendered(
    input: SafeFallbackRenderedInput,
  ): Promise<EmitOnboardingEventResult>;
  emitSynchronizationFailed(
    input: SynchronizationFailedInput,
  ): Promise<EmitOnboardingEventResult>;
};

export function createOnboardingEventClient(
  api: AuthenticatedApiClient,
): OnboardingEventClient {
  return {
    emit(event) {
      return emitOnboardingEvent(api, event);
    },
    emitOnboardingStarted(input) {
      return emitOnboardingStarted(api, input);
    },
    emitExperimentVariantRendered(input) {
      return emitExperimentVariantRendered(api, input);
    },
    emitValidationError(input) {
      return emitValidationError(api, input);
    },
    emitOnboardingCompleted(input) {
      return emitOnboardingCompleted(api, input);
    },
    emitOnboardingExited(input) {
      return emitOnboardingExited(api, input);
    },
    emitSafeFallbackRendered(input) {
      return emitSafeFallbackRendered(api, input);
    },
    emitSynchronizationFailed(input) {
      return emitSynchronizationFailed(api, input);
    },
  };
}

export type { OnboardingEvent, OnboardingEventIngestionResult };
