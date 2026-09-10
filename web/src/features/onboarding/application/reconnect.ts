/**
 * Reconnect orchestrator (T226).
 *
 * FR-OFF-006: synchronization pauses while the T186/T189 token provider has no
 * valid token. Retry does not resume until `getValidIdToken` succeeds. This
 * module never persists tokens and never treats AccountBindingId as
 * authorization.
 *
 * FR-OFF-009 / ADR-0005: after a valid token, attempt the related stored
 * exposure first, then the independently idempotent pending mutation. Exposure
 * delay or failure MUST NOT block or roll back a valid profile save
 * (AC-US4-005, FR-OFF-010, FM-OFF-006).
 *
 * FR-OFF-010 / CL-002: a delayed exposure stays queued for at most 10 delivery
 * attempts or until the stored server-issued 7-day deadline, whichever first.
 * Each delivery attempt MUST durably consume retry budget with an atomic
 * compare-and-increment of the persisted count before it can be retried; if
 * that write fails, reconnect fails closed and does not send. Client instants
 * are used only to stop retries; they MUST NOT extend the deadline
 * (FR-OFF-008).
 *
 * T213: reconnect replays a stored `experiment_variant_rendered` envelope that
 * already carries visible / accessibility-tree / operable evidence. It does not
 * re-evaluate the live DOM gate and MUST NOT invent an exposure.
 *
 * T228 wires this orchestrator into controller phases. T227 owns account-switch
 * partition hide. This module does not import Vue, a router, or a global state
 * library.
 */

import {
  isAuthTokenProviderError,
  type AuthTokenProvider,
  type AuthTokenProviderErrorCode,
} from "@/app/auth/auth_token_provider";
import type { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import type {
  OnboardingEvent,
  OnboardingEventIngestionResult,
} from "@/shared/contracts/types";
import {
  emitOnboardingEvent,
  type EmitOnboardingEventResult,
} from "./events";
import type { ExposureEvidenceObservation } from "./exposure_gate";
import {
  mapMutationResult,
  type MappedMutationResult,
} from "./mutation_result_map";
import { mutateLanguageProfile } from "../infrastructure/profile_api";
import type {
  OfflineStore,
  OfflineStoreFailureReason,
  StoredPendingEvent,
  StoredPendingMutation,
} from "../infrastructure/offline_store";

/** FR-OFF-010 / CL-002: at most 10 exposure delivery attempts. */
export const EXPOSURE_RETRY_ATTEMPT_LIMIT = 10;

export type ReconnectClock = {
  /**
   * Client instant used only to fail-closed stop exposure retries against the
   * stored server-issued deadline. Never added to that deadline.
   */
  now(): Date;
};

export type ReconnectAuthenticationPaused = {
  readonly ok: false;
  readonly reason: "authentication_paused";
  readonly code: AuthTokenProviderErrorCode;
};

export type ReconnectStoreFailure = {
  readonly ok: false;
  readonly reason: OfflineStoreFailureReason;
};

export type ReconnectExposureDelivered = {
  readonly status: "delivered";
  readonly result: OnboardingEventIngestionResult;
};

export type ReconnectExposureQueued = {
  readonly status: "queued";
  readonly attemptCount: number;
  readonly deadline: string;
};

export type ReconnectExposureExhausted = {
  readonly status: "exhausted";
  readonly cause: "attempt_limit" | "deadline";
};

export type ReconnectExposureSkipped = {
  readonly status: "not_queued" | "skipped_ungated";
};

export type ReconnectExposureOutcome =
  | ReconnectExposureDelivered
  | ReconnectExposureQueued
  | ReconnectExposureExhausted
  | ReconnectExposureSkipped;

export type ReconnectMutationCompleted = {
  readonly status: "completed";
  readonly result: MappedMutationResult;
};

export type ReconnectMutationRetryable = {
  readonly status: "retryable_failure";
};

export type ReconnectMutationOutcome =
  | { readonly status: "not_queued" }
  | ReconnectMutationCompleted
  | ReconnectMutationRetryable;

export type ReconnectSynchronized = {
  readonly ok: true;
  readonly exposure: ReconnectExposureOutcome;
  readonly mutation: ReconnectMutationOutcome;
};

export type ReconnectResult =
  | ReconnectSynchronized
  | ReconnectAuthenticationPaused
  | ReconnectStoreFailure;

export type CreateReconnectOrchestratorOptions = {
  readonly auth: AuthTokenProvider;
  readonly api: AuthenticatedApiClient;
  readonly store: OfflineStore;
  readonly clock?: ReconnectClock;
};

export type ReconnectOrchestrator = {
  synchronize(): Promise<ReconnectResult>;
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function storedExposureObservation(
  event: OnboardingEvent,
): ExposureEvidenceObservation {
  const evidence = isRecord(event.renderEvidence) ? event.renderEvidence : undefined;
  return {
    visible: evidence?.visible === true,
    inAccessibilityTree: evidence?.inAccessibilityTree === true,
    operable: evidence?.operable === true,
  };
}

/**
 * T213 fail-closed check on stored evidence. Reconnect never scans the DOM for
 * a substitute control.
 */
export function storedEventHasGatedExposureEvidence(
  event: OnboardingEvent,
): boolean {
  if (event.eventType !== "experiment_variant_rendered") {
    return false;
  }
  const observation = storedExposureObservation(event);
  return (
    observation.visible &&
    observation.inAccessibilityTree &&
    observation.operable
  );
}

function authenticationPaused(
  code: AuthTokenProviderErrorCode,
): ReconnectAuthenticationPaused {
  return { ok: false, reason: "authentication_paused", code };
}

function pauseFromUnknown(error: unknown): ReconnectAuthenticationPaused {
  if (isAuthTokenProviderError(error)) {
    return authenticationPaused(error.code);
  }
  return authenticationPaused("authentication_unavailable");
}

async function requireValidToken(
  auth: AuthTokenProvider,
): Promise<ReconnectAuthenticationPaused | undefined> {
  try {
    const token = await auth.getValidIdToken();
    if (typeof token !== "string" || token.length === 0) {
      return authenticationPaused("invalid_token");
    }
    return undefined;
  } catch (error) {
    return pauseFromUnknown(error);
  }
}

function parseDeadlineMs(deadline: string): number | undefined {
  const parsed = Date.parse(deadline);
  return Number.isFinite(parsed) ? parsed : undefined;
}

function exposureDeadlineReached(deadline: string, now: Date): boolean {
  const expiresAt = parseDeadlineMs(deadline);
  if (expiresAt === undefined) {
    return true;
  }
  return now.getTime() >= expiresAt;
}

function isTerminalMutationResult(result: MappedMutationResult): boolean {
  if (result.ok) {
    return true;
  }
  return (
    result.kind === "operation_expired" ||
    result.kind === "operation_identifier_reused" ||
    result.kind === "language_set_version_conflict"
  );
}

type ExposureStep =
  | { readonly kind: "paused"; readonly paused: ReconnectAuthenticationPaused }
  | { readonly kind: "outcome"; readonly exposure: ReconnectExposureOutcome };

type MutationStep =
  | { readonly kind: "paused"; readonly paused: ReconnectAuthenticationPaused }
  | { readonly kind: "outcome"; readonly mutation: ReconnectMutationOutcome };

type ReservedExposureAttempt =
  | { readonly kind: "reserved"; readonly attemptCount: number }
  | { readonly kind: "blocked"; readonly exposure: ReconnectExposureQueued };

function queuedExposure(
  pending: StoredPendingEvent,
  attemptCount: number,
): ReconnectExposureQueued {
  return {
    status: "queued",
    attemptCount,
    deadline: pending.deadline,
  };
}

/**
 * Persist the next attempt count before any network send by atomically
 * incrementing the currently persisted count (FR-OFF-010). A later or
 * overlapping reconnect must not reread a stale snapshot and retry without
 * bound. If the write fails, fail closed and do not send.
 */
async function consumeExposureAttemptBudget(
  store: OfflineStore,
  pending: StoredPendingEvent,
): Promise<ReservedExposureAttempt> {
  const written = await store.reserveExposureAttempt(pending.eventId);
  if (!written.ok) {
    return {
      kind: "blocked",
      exposure: queuedExposure(pending, pending.attemptCount),
    };
  }
  return { kind: "reserved", attemptCount: written.value.attemptCount };
}

async function restoreExposureAttemptBudget(
  store: OfflineStore,
  pending: StoredPendingEvent,
  reservedCount: number,
): Promise<void> {
  await store.releaseExposureAttempt(pending.eventId, reservedCount);
}

async function pendingExposureCleared(store: OfflineStore): Promise<boolean> {
  const cleared = await store.clearPendingEvent();
  return cleared.ok;
}

function mapExposureDelivery(
  delivered: EmitOnboardingEventResult,
):
  | { readonly kind: "delivered"; readonly result: OnboardingEventIngestionResult }
  | { readonly kind: "failed" } {
  if (delivered.ok) {
    return { kind: "delivered", result: delivered.result };
  }
  return { kind: "failed" };
}

function exhaustedExposure(
  cause: ReconnectExposureExhausted["cause"],
): ReconnectExposureExhausted {
  return { status: "exhausted", cause };
}

async function deliverExposure(
  api: AuthenticatedApiClient,
  store: OfflineStore,
  pending: StoredPendingEvent,
  now: Date,
): Promise<ExposureStep> {
  if (!storedEventHasGatedExposureEvidence(pending.event)) {
    return { kind: "outcome", exposure: { status: "skipped_ungated" } };
  }
  if (pending.attemptCount >= EXPOSURE_RETRY_ATTEMPT_LIMIT) {
    await pendingExposureCleared(store);
    return {
      kind: "outcome",
      exposure: exhaustedExposure("attempt_limit"),
    };
  }
  if (exposureDeadlineReached(pending.deadline, now)) {
    await pendingExposureCleared(store);
    return {
      kind: "outcome",
      exposure: exhaustedExposure("deadline"),
    };
  }

  const reserved = await consumeExposureAttemptBudget(store, pending);
  if (reserved.kind === "blocked") {
    return { kind: "outcome", exposure: reserved.exposure };
  }

  try {
    const delivered = await emitOnboardingEvent(api, pending.event);
    const mapped = mapExposureDelivery(delivered);
    if (mapped.kind === "delivered") {
      const cleared = await pendingExposureCleared(store);
      if (!cleared) {
        return {
          kind: "outcome",
          exposure: queuedExposure(pending, reserved.attemptCount),
        };
      }
      return {
        kind: "outcome",
        exposure: { status: "delivered", result: mapped.result },
      };
    }
    if (reserved.attemptCount >= EXPOSURE_RETRY_ATTEMPT_LIMIT) {
      await pendingExposureCleared(store);
      return {
        kind: "outcome",
        exposure: exhaustedExposure("attempt_limit"),
      };
    }
    return {
      kind: "outcome",
      exposure: queuedExposure(pending, reserved.attemptCount),
    };
  } catch (error) {
    if (isAuthTokenProviderError(error)) {
      await restoreExposureAttemptBudget(store, pending, reserved.attemptCount);
      return { kind: "paused", paused: authenticationPaused(error.code) };
    }
    if (reserved.attemptCount >= EXPOSURE_RETRY_ATTEMPT_LIMIT) {
      await pendingExposureCleared(store);
      return {
        kind: "outcome",
        exposure: exhaustedExposure("attempt_limit"),
      };
    }
    return {
      kind: "outcome",
      exposure: queuedExposure(pending, reserved.attemptCount),
    };
  }
}

async function deliverMutation(
  api: AuthenticatedApiClient,
  store: OfflineStore,
  pending: StoredPendingMutation,
): Promise<MutationStep> {
  try {
    const mutated = await mutateLanguageProfile(api, pending.request);
    const mapped = mapMutationResult(mutated);
    if (isTerminalMutationResult(mapped)) {
      await store.clearPendingMutation();
    }
    return {
      kind: "outcome",
      mutation: { status: "completed", result: mapped },
    };
  } catch (error) {
    if (isAuthTokenProviderError(error)) {
      return { kind: "paused", paused: authenticationPaused(error.code) };
    }
    return { kind: "outcome", mutation: { status: "retryable_failure" } };
  }
}

export async function synchronizeReconnect(
  options: CreateReconnectOrchestratorOptions,
): Promise<ReconnectResult> {
  const paused = await requireValidToken(options.auth);
  if (paused !== undefined) {
    return paused;
  }

  const snapshot = await options.store.read();
  if (!snapshot.ok) {
    return { ok: false, reason: snapshot.reason };
  }

  const now = (options.clock ?? { now: () => new Date() }).now();
  let exposure: ReconnectExposureOutcome = { status: "not_queued" };
  const pendingEvent = snapshot.value.pendingEvent;
  if (pendingEvent !== undefined) {
    const step = await deliverExposure(
      options.api,
      options.store,
      pendingEvent,
      now,
    );
    if (step.kind === "paused") {
      return step.paused;
    }
    exposure = step.exposure;
  }

  let mutation: ReconnectMutationOutcome = { status: "not_queued" };
  const pendingMutation = snapshot.value.pendingMutation;
  if (pendingMutation !== undefined) {
    const step = await deliverMutation(
      options.api,
      options.store,
      pendingMutation,
    );
    if (step.kind === "paused") {
      return step.paused;
    }
    mutation = step.mutation;
  }

  return { ok: true, exposure, mutation };
}

export function createReconnectOrchestrator(
  options: CreateReconnectOrchestratorOptions,
): ReconnectOrchestrator {
  return {
    synchronize() {
      return synchronizeReconnect(options);
    },
  };
}
