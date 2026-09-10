/**
 * Onboarding application controller / state machine (T214, T217, T228).
 *
 * Observable phases: resolving, rendering, editing, submitting, completed,
 * compatibility_fallback, authentication_paused, reconnect_required, and
 * terminal_failure.
 *
 * Guided baseline (FR-SCR-001..009, AC-US1-003) composes T208 resolve, T204
 * semantic dispatch, and T211 submit. It MUST NOT require experiment assignment,
 * timing anchors, event emitters, or the exposure gate. T217 composes T212
 * event emitters and the T213 exposure gate only for experiment-capable
 * assigned documents (FR-EXP-007/009/010, RISK-007). Assignment, document
 * receipt, cache storage, and compatibility transitions never count as
 * exposure or as `safe_fallback_rendered` (FR-EXP-006/009). The fallback
 * event is emitted only after `continueSafeLocalFallback` produces the
 * limited local continuation and the view supplies mounted, visible,
 * accessibility-tree, and operable evidence for that local fallback.
 * Concurrent acknowledgements reserve an in-flight/terminal fallback
 * emission before the event POST so at most one `safe_fallback_rendered`
 * is sent (FR-EXP-009/011).
 * FR-OFF-006: expired/missing identity tokens pause in `authentication_paused`.
 * Network transport failure enters `reconnect_required`. T228 wires the T226
 * reconnect orchestrator into those phases: retry first `synchronize()`s queued
 * work (token pause, then exposure, then mutation) and only then retries an
 * interrupted guided resolve. AC-US4-001: a disconnected submit queues one
 * pending mutation that reuses the already-created OperationId.
 * FM-LS-004 / FR-OFF-005: `language_set_version_conflict` mints a new
 * OperationId and re-resolves so the current profile (and observedVersion) are
 * refreshed before another submit. FM-OFF-002 / FR-OFF-003: changed-payload
 * `operation_identifier_reused` likewise starts a new logical mutation with a
 * new OperationId. Local validation remains editing-only recovery.
 *
 * This module does not import Vue, a router, or a global state library.
 */

import {
  isAuthTokenProviderError,
  type AuthTokenProviderErrorCode,
} from "@/app/auth/auth_token_provider";
import {
  AuthenticatedApiClientError,
  type AuthenticatedApiClient,
} from "@/shared/contracts/api_client";
import type { ScreenDocument } from "@/shared/contracts/types";
import {
  dispatchSemanticAction,
  type AllowlistedDispatchedAction,
  type SemanticActionDispatchResult,
  type SemanticActionHandlers,
} from "./action_dispatch";
import {
  SAFE_FALLBACK_REASONS,
  SYNCHRONIZATION_FAILURE_CODES,
  type ExperimentEventContext,
  type OnboardingEventClient,
  type SafeFallbackReason,
  type SynchronizationFailureCode,
} from "./events";
import {
  emitGatedExperimentVariantRendered,
  evaluateExposureGate,
  type RequiredControlRef,
} from "./exposure_gate";
import {
  isOperationId,
  isOperationIdLifecycleError,
  type OperationIdLifecycle,
} from "./operation_id";
import type { AccountGuard } from "./account_guard";
import type { ReconnectOrchestrator, ReconnectResult } from "./reconnect";
import {
  DEFAULT_WEB_APPLICATION_VERSION,
  type ResolveScreenFailureReason,
  type ResolveScreenResult,
  type ScreenResolveClient,
} from "./resolve_screen";
import type {
  SubmitProfileMutation,
  SubmitProfileMutationResult,
} from "./submit_profile_mutation";
import {
  isOfflinePartitionKey,
  type OfflinePartitionKey,
  type OfflineStore,
} from "../infrastructure/offline_store";
import {
  LANGUAGE_PROFILE_FORM_ROLES,
  type LanguageProfileForm,
  type LanguageProfileFormRole,
  type LanguageProfileFormSnapshot,
} from "../domain/language_profile_form";
import {
  readScreenAllowlists,
  type DocumentRenderPlan,
  type RendererRegistry,
  type ScreenAllowlistsView,
} from "../interface/renderer/registry";

export const ONBOARDING_CONTROLLER_PHASES = [
  "resolving",
  "rendering",
  "editing",
  "submitting",
  "completed",
  "compatibility_fallback",
  "authentication_paused",
  "reconnect_required",
  "terminal_failure",
] as const;

export type OnboardingControllerPhase =
  (typeof ONBOARDING_CONTROLLER_PHASES)[number];

const AUTH_PAUSE_CODES: readonly string[] = [
  "authentication_required",
  "token_expired",
  "invalid_token",
  "authentication_unavailable",
];

const COMPATIBILITY_RESOLVE_REASONS: readonly ResolveScreenFailureReason[] = [
  "screen_compatibility_unavailable",
  "oversized_document",
  "invalid_document",
];

const LOCAL_EDITING_SUBMIT_KINDS: readonly string[] = [
  "local_validation",
  "validation",
];

const FRESH_RESOLVE_SUBMIT_KINDS: readonly string[] = [
  "language_set_version_conflict",
  "operation_identifier_reused",
];

export type OnboardingInterruptedCommand = "resolve" | "submit";

export type OnboardingControllerFailure = {
  readonly reason: string;
  readonly status?: number;
  readonly messageId?: string;
};

export type OnboardingControllerSnapshot = {
  readonly phase: OnboardingControllerPhase;
  readonly form: LanguageProfileFormSnapshot;
  readonly document: ScreenDocument | undefined;
  readonly renderPlan: DocumentRenderPlan | undefined;
  readonly resolved: ResolveScreenResult | undefined;
  readonly submitResult: SubmitProfileMutationResult | undefined;
  readonly lastDispatch: SemanticActionDispatchResult | undefined;
  readonly visibleRequiredSectionIndex: number;
  readonly diagnosticRequired: boolean;
  readonly interruptedCommand: OnboardingInterruptedCommand | undefined;
  readonly failure: OnboardingControllerFailure | undefined;
  readonly safeFallbackContinued: boolean;
};

export type OnboardingControllerListener = () => void;

export type OnboardingExposureSubject = {
  readonly host: Element | null | undefined;
  readonly requiredControls: RequiredControlRef | readonly RequiredControlRef[];
};

export type OnboardingController = {
  getSnapshot(): OnboardingControllerSnapshot;
  subscribe(listener: OnboardingControllerListener): () => void;
  form(): LanguageProfileForm;
  start(): Promise<void>;
  acknowledgeRendered(evidence?: OnboardingExposureSubject): Promise<void>;
  dispatchAction(candidate: unknown): Promise<SemanticActionDispatchResult>;
  revealRequiredSection(index: number): void;
  continueSafeLocalFallback(): Promise<void>;
  resumeAfterAuthentication(): Promise<void>;
  retryReconnect(): Promise<void>;
};

export type OnboardingControllerOptions = {
  readonly resolve: ScreenResolveClient;
  readonly submit: SubmitProfileMutation;
  readonly operationIds: OperationIdLifecycle;
  readonly form: LanguageProfileForm;
  readonly registry: Pick<RendererRegistry, "resolveDocument" | "isRegistered">;
  /**
   * Optional T212/T213 composition. Guided baseline omits this so assignment,
   * events, and exposure are never required (AC-US1-003).
   */
  readonly events?: OnboardingEventClient;
  readonly eventApi?: AuthenticatedApiClient;
  readonly applicationVersion?: string;
  readonly createEventId?: () => string;
  readonly monotonicNow?: () => number;
  readonly occurredAt?: () => string;
  /**
   * Optional T226 reconnect. Direct controller tests MAY omit this so
   * offline queue and synchronize are not required. Production composition
   * supplies `reconnect`, `offlineStore`, and `accountGuard` together so
   * `resumeAfterAuthentication` / `retryReconnect` pause on expired tokens
   * (FR-OFF-006) and replay the one queued mutation (AC-US4-001). Partition
   * open/hide stays on the account-guard; token-expiry pause does not hide
   * the still-known original account.
   */
  readonly reconnect?: ReconnectOrchestrator;
  readonly offlineStore?: OfflineStore;
  readonly accountGuard?: AccountGuard;
};

type MutableControllerState = {
  phase: OnboardingControllerPhase;
  document: ScreenDocument | undefined;
  renderPlan: DocumentRenderPlan | undefined;
  resolved: ResolveScreenResult | undefined;
  submitResult: SubmitProfileMutationResult | undefined;
  lastDispatch: SemanticActionDispatchResult | undefined;
  visibleRequiredSectionIndex: number;
  diagnosticRequired: boolean;
  interruptedCommand: OnboardingInterruptedCommand | undefined;
  failure: OnboardingControllerFailure | undefined;
  safeFallbackContinued: boolean;
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isFormRole(value: unknown): value is LanguageProfileFormRole {
  return (
    typeof value === "string" &&
    (LANGUAGE_PROFILE_FORM_ROLES as readonly string[]).includes(value)
  );
}

function readString(value: unknown): string | undefined {
  return typeof value === "string" && value.length > 0 ? value : undefined;
}

function readStringArray(value: unknown): readonly string[] | undefined {
  if (!Array.isArray(value)) {
    return undefined;
  }
  const items: string[] = [];
  for (const item of value) {
    if (typeof item !== "string") {
      return undefined;
    }
    items.push(item);
  }
  return items;
}

function isAuthPauseCode(
  value: string | undefined,
): value is AuthTokenProviderErrorCode {
  return typeof value === "string" && AUTH_PAUSE_CODES.includes(value);
}

function isNetworkFailure(error: unknown): boolean {
  return error instanceof TypeError;
}

function errorMessageId(error: unknown): string | undefined {
  if (error instanceof Error && error.message.startsWith("error.")) {
    return error.message;
  }
  return undefined;
}

function requiredSectionCount(plan: DocumentRenderPlan | undefined): number {
  return plan !== undefined && plan.kind === "render" ? plan.required.length : 0;
}

function cloneSnapshot(
  state: MutableControllerState,
  form: LanguageProfileForm,
): OnboardingControllerSnapshot {
  return {
    phase: state.phase,
    form: form.snapshot(),
    document: state.document,
    renderPlan: state.renderPlan,
    resolved: state.resolved,
    submitResult: state.submitResult,
    lastDispatch: state.lastDispatch,
    visibleRequiredSectionIndex: state.visibleRequiredSectionIndex,
    diagnosticRequired: state.diagnosticRequired,
    interruptedCommand: state.interruptedCommand,
    failure: state.failure,
    safeFallbackContinued: state.safeFallbackContinued,
  };
}

function allowlistsOf(
  document: ScreenDocument | undefined,
): ScreenAllowlistsView | undefined {
  return document === undefined ? undefined : readScreenAllowlists(document);
}

function readAssignedExperiment(
  document: ScreenDocument | undefined,
): ExperimentEventContext | undefined {
  if (document === undefined || !isRecord(document.experimentDelivery)) {
    return undefined;
  }
  const delivery = document.experimentDelivery;
  if (delivery.kind !== "assigned") {
    return undefined;
  }
  const experimentKey = readString(delivery.experimentKey);
  const experimentVersion = readString(delivery.experimentVersion);
  const assignmentId = readString(delivery.assignmentId);
  const variant = delivery.variant;
  if (
    experimentKey === undefined ||
    experimentVersion === undefined ||
    assignmentId === undefined ||
    (variant !== "guided" && variant !== "compact")
  ) {
    return undefined;
  }
  return { experimentKey, experimentVersion, assignmentId, variant };
}

function readTimingAnchor(
  document: ScreenDocument | undefined,
): { readonly anchorId: string; readonly token: string } | undefined {
  if (document === undefined || !isRecord(document.timingAnchor)) {
    return undefined;
  }
  const anchorId = readString(document.timingAnchor.anchorId);
  const token = readString(document.timingAnchor.token);
  if (anchorId === undefined || token === undefined) {
    return undefined;
  }
  return { anchorId, token };
}

function readEventEnvelope(
  document: ScreenDocument | undefined,
):
  | {
      readonly onboardingSessionId: string;
      readonly screenDocumentId: string;
      readonly correlationId: string;
      readonly operationId: string;
    }
  | undefined {
  if (document === undefined) {
    return undefined;
  }
  const onboardingSessionId = readString(document.onboardingSessionId);
  const screenDocumentId = readString(document.screenDocumentId);
  const correlationId = readString(document.correlationId);
  const operationId = readString(document.operationId);
  if (
    onboardingSessionId === undefined ||
    screenDocumentId === undefined ||
    correlationId === undefined ||
    operationId === undefined
  ) {
    return undefined;
  }
  return {
    onboardingSessionId,
    screenDocumentId,
    correlationId,
    operationId,
  };
}

function assignedPrimaryRendered(
  plan: DocumentRenderPlan | undefined,
  experiment: ExperimentEventContext,
): boolean {
  if (plan === undefined || plan.kind !== "render") {
    return false;
  }
  const first = plan.required[0];
  return (
    first !== undefined &&
    first.source === "primary" &&
    first.variant === experiment.variant
  );
}

function isSafeFallbackReason(value: string): value is SafeFallbackReason {
  return (SAFE_FALLBACK_REASONS as readonly string[]).includes(value);
}

function safeFallbackReasonFrom(
  reason: string,
): SafeFallbackReason | undefined {
  if (isSafeFallbackReason(reason)) {
    return reason;
  }
  if (
    reason === "screen_compatibility_unavailable" ||
    reason === "oversized_document" ||
    reason === "invalid_document" ||
    reason === "safe_local_fallback"
  ) {
    return "document_incompatible";
  }
  return undefined;
}

function isSynchronizationFailureCode(
  value: string,
): value is SynchronizationFailureCode {
  return (SYNCHRONIZATION_FAILURE_CODES as readonly string[]).includes(value);
}

function retryableSynchronizationCode(code: SynchronizationFailureCode): boolean {
  return (
    AUTH_PAUSE_CODES.includes(code) ||
    code === "rate_limit_exceeded" ||
    code === "eligibility_unavailable"
  );
}

function partitionKeyFromDocument(
  document: ScreenDocument,
): OfflinePartitionKey | undefined {
  const accountBindingId = readString(document.accountBindingId);
  const onboardingSessionId = readString(document.onboardingSessionId);
  if (accountBindingId === undefined || onboardingSessionId === undefined) {
    return undefined;
  }
  const key = { accountBindingId, onboardingSessionId };
  return isOfflinePartitionKey(key) ? key : undefined;
}

function isoOccurredAt(): string {
  return new Date().toISOString();
}

function monotonicElapsed(
  baseline: number | undefined,
  now: number | undefined,
): number | undefined {
  if (baseline === undefined || now === undefined) {
    return undefined;
  }
  const elapsed = now - baseline;
  if (!Number.isFinite(elapsed) || elapsed < 0) {
    return undefined;
  }
  return Math.min(Math.trunc(elapsed), 0xffffffff);
}

/**
 * Create the guided-baseline onboarding state machine.
 * Call `start()` after `subscribe` so resolving is observable.
 * T217 event/exposure composition is inert unless `events` is provided and the
 * resolved document is assigned.
 */
export function createOnboardingController(
  options: OnboardingControllerOptions,
): OnboardingController {
  const listeners = new Set<OnboardingControllerListener>();
  const state: MutableControllerState = {
    phase: "resolving",
    document: undefined,
    renderPlan: undefined,
    resolved: undefined,
    submitResult: undefined,
    lastDispatch: undefined,
    visibleRequiredSectionIndex: 0,
    diagnosticRequired: false,
    interruptedCommand: undefined,
    failure: undefined,
    safeFallbackContinued: false,
  };
  let startRequested = false;
  let generation = 0;
  let submitInFlight: Promise<void> | undefined;
  let recoveryInFlight: Promise<void> | undefined;
  let monotonicBaseline: number | undefined;
  let startedEmitted = false;
  let exposureEmitted = false;
  let exitedEmitted = false;
  let completedEmitted = false;
  let fallbackEmitted = false;
  let fallbackEmissionInFlight = false;
  let submitAttemptNumber = 0;

  function notify(): void {
    for (const listener of listeners) {
      listener();
    }
  }

  function snapshot(): OnboardingControllerSnapshot {
    return cloneSnapshot(state, options.form);
  }

  function enter(
    phase: OnboardingControllerPhase,
    extras: Partial<
      Omit<MutableControllerState, "phase" | "visibleRequiredSectionIndex">
    > & {
      readonly visibleRequiredSectionIndex?: number;
    } = {},
  ): void {
    state.phase = phase;
    if (extras.document !== undefined) {
      state.document = extras.document;
    }
    if (extras.renderPlan !== undefined) {
      state.renderPlan = extras.renderPlan;
    }
    if (extras.resolved !== undefined) {
      state.resolved = extras.resolved;
    }
    if (extras.submitResult !== undefined) {
      state.submitResult = extras.submitResult;
    }
    if (extras.lastDispatch !== undefined) {
      state.lastDispatch = extras.lastDispatch;
    }
    if (extras.visibleRequiredSectionIndex !== undefined) {
      state.visibleRequiredSectionIndex = extras.visibleRequiredSectionIndex;
    }
    if (extras.diagnosticRequired !== undefined) {
      state.diagnosticRequired = extras.diagnosticRequired;
    }
    if (extras.interruptedCommand !== undefined) {
      state.interruptedCommand = extras.interruptedCommand;
    }
    if (extras.failure !== undefined) {
      state.failure = extras.failure;
    }
    if (
      phase !== "authentication_paused" &&
      phase !== "reconnect_required" &&
      extras.interruptedCommand === undefined
    ) {
      state.interruptedCommand = undefined;
    }
    if (
      phase !== "terminal_failure" &&
      phase !== "authentication_paused" &&
      phase !== "reconnect_required" &&
      extras.failure === undefined
    ) {
      state.failure = undefined;
    }
    if (phase !== "compatibility_fallback") {
      state.safeFallbackContinued = false;
    }
    notify();
  }

  function enterCompatibility(resolved: ResolveScreenResult | undefined): void {
    enter("compatibility_fallback", {
      resolved,
      diagnosticRequired: true,
      failure: {
        reason:
          resolved !== undefined && !resolved.ok
            ? resolved.reason
            : "safe_local_fallback",
        ...(resolved !== undefined && !resolved.ok && resolved.status !== undefined
          ? { status: resolved.status }
          : {}),
      },
    });
  }

  function enterTerminal(
    reason: string,
    extras: { readonly status?: number; readonly messageId?: string } = {},
  ): void {
    enter("terminal_failure", {
      failure: {
        reason,
        ...(extras.status === undefined ? {} : { status: extras.status }),
        ...(extras.messageId === undefined ? {} : { messageId: extras.messageId }),
      },
    });
  }

  function enterAuthPaused(
    command: OnboardingInterruptedCommand,
    extras: { readonly reason?: string; readonly messageId?: string } = {},
  ): void {
    enter("authentication_paused", {
      interruptedCommand: command,
      failure: {
        reason: extras.reason ?? "token_expired",
        ...(extras.messageId === undefined
          ? { messageId: "error.token_expired" }
          : { messageId: extras.messageId }),
      },
    });
  }

  function enterReconnect(command: OnboardingInterruptedCommand): void {
    enter("reconnect_required", {
      interruptedCommand: command,
      failure: { reason: "reconnect_required" },
    });
  }

  function resetExperimentSession(): void {
    startedEmitted = false;
    exposureEmitted = false;
    exitedEmitted = false;
    completedEmitted = false;
    fallbackEmitted = false;
    fallbackEmissionInFlight = false;
    submitAttemptNumber = 0;
    monotonicBaseline = undefined;
  }

  function captureMonotonicBaseline(): void {
    try {
      monotonicBaseline =
        options.monotonicNow !== undefined
          ? options.monotonicNow()
          : performance.now();
    } catch {
      monotonicBaseline = undefined;
    }
  }

  function mintEventId(): string | undefined {
    try {
      const created =
        options.createEventId !== undefined
          ? options.createEventId()
          : globalThis.crypto.randomUUID();
      return isOperationId(created) ? created : undefined;
    } catch {
      return undefined;
    }
  }

  function occurrenceTime(): string {
    try {
      return options.occurredAt !== undefined
        ? options.occurredAt()
        : isoOccurredAt();
    } catch {
      return isoOccurredAt();
    }
  }

  function eventBase():
    | {
        readonly eventId: string;
        readonly occurredAt: string;
        readonly onboardingSessionId: string;
        readonly applicationVersion: string;
        readonly screenDocumentId: string;
        readonly correlationId: string;
        readonly operationId: string;
        readonly experiment?: ExperimentEventContext;
      }
    | undefined {
    if (options.events === undefined) {
      return undefined;
    }
    const experiment = readAssignedExperiment(state.document);
    if (experiment === undefined) {
      return undefined;
    }
    const envelope = readEventEnvelope(state.document);
    const eventId = mintEventId();
    if (envelope === undefined || eventId === undefined) {
      return undefined;
    }
    return {
      eventId,
      occurredAt: occurrenceTime(),
      onboardingSessionId: envelope.onboardingSessionId,
      applicationVersion:
        options.applicationVersion ?? DEFAULT_WEB_APPLICATION_VERSION,
      screenDocumentId: envelope.screenDocumentId,
      correlationId: envelope.correlationId,
      operationId: envelope.operationId,
      experiment,
    };
  }

  async function ignoreInstrumentation(run: () => Promise<unknown>): Promise<void> {
    try {
      await run();
    } catch {
      // Telemetry must not pause or fail the guided product path.
    }
  }

  async function emitStartedIfNeeded(): Promise<void> {
    const events = options.events;
    const base = eventBase();
    if (events === undefined || base === undefined || startedEmitted) {
      return;
    }
    await ignoreInstrumentation(async () => {
      const result = await events.emitOnboardingStarted({
        eventId: base.eventId,
        occurredAt: base.occurredAt,
        onboardingSessionId: base.onboardingSessionId,
        applicationVersion: base.applicationVersion,
        screenDocumentId: base.screenDocumentId,
        correlationId: base.correlationId,
        operationId: base.operationId,
        experiment: base.experiment,
      });
      if (result.ok) {
        startedEmitted = true;
      }
    });
  }

  async function emitExposureIfNeeded(
    evidence: OnboardingExposureSubject | undefined,
  ): Promise<void> {
    const events = options.events;
    const api = options.eventApi;
    const base = eventBase();
    const experiment = base?.experiment;
    const anchor = readTimingAnchor(state.document);
    if (
      events === undefined ||
      api === undefined ||
      base === undefined ||
      experiment === undefined ||
      evidence === undefined ||
      exposureEmitted ||
      !assignedPrimaryRendered(state.renderPlan, experiment)
    ) {
      return;
    }
    let now: number | undefined;
    try {
      now =
        options.monotonicNow !== undefined
          ? options.monotonicNow()
          : performance.now();
    } catch {
      now = undefined;
    }
    const elapsed = monotonicElapsed(monotonicBaseline, now);
    const timing =
      anchor === undefined
        ? undefined
        : elapsed === undefined
          ? {
              anchorId: anchor.anchorId,
              token: anchor.token,
              kind: "clock_discontinuity" as const,
            }
          : {
              anchorId: anchor.anchorId,
              token: anchor.token,
              elapsedMilliseconds: elapsed,
            };
    if (timing === undefined) {
      return;
    }
    await ignoreInstrumentation(async () => {
      const result = await emitGatedExperimentVariantRendered(api, {
        eventId: base.eventId,
        occurredAt: base.occurredAt,
        onboardingSessionId: base.onboardingSessionId,
        applicationVersion: base.applicationVersion,
        screenDocumentId: base.screenDocumentId,
        correlationId: base.correlationId,
        operationId: base.operationId,
        experiment,
        host: evidence.host,
        requiredControls: evidence.requiredControls,
        timing,
      });
      if (result.ok) {
        exposureEmitted = true;
      }
    });
  }

  async function emitValidationIfNeeded(
    result: SubmitProfileMutationResult,
  ): Promise<void> {
    const events = options.events;
    const base = eventBase();
    if (
      events === undefined ||
      base === undefined ||
      result.ok ||
      result.kind !== "local_validation" ||
      result.issues.length === 0
    ) {
      return;
    }
    await ignoreInstrumentation(async () => {
      await events.emitValidationError({
        eventId: base.eventId,
        occurredAt: base.occurredAt,
        onboardingSessionId: base.onboardingSessionId,
        applicationVersion: base.applicationVersion,
        screenDocumentId: base.screenDocumentId,
        correlationId: base.correlationId,
        operationId: base.operationId,
        experiment: base.experiment,
        preventedAction: "save",
        issues: result.issues.slice(0, 16).map((issue) => ({
          code: issue.code,
          field: issue.field,
          messageId: issue.messageId,
        })),
      });
    });
  }

  async function emitCompletedIfNeeded(
    result: SubmitProfileMutationResult,
  ): Promise<void> {
    const events = options.events;
    const base = eventBase();
    if (
      events === undefined ||
      base === undefined ||
      completedEmitted ||
      !result.ok ||
      result.kind !== "accepted"
    ) {
      return;
    }
    const profile = result.result.profile;
    if (
      result.result.createdFirstLanguageSet !== true ||
      !isRecord(profile)
    ) {
      return;
    }
    const languageSetId = profile.languageSetId;
    const languageSetVersion = profile.version;
    if (typeof languageSetId !== "string" || typeof languageSetVersion !== "number") {
      return;
    }
    await ignoreInstrumentation(async () => {
      const emitted = await events.emitOnboardingCompleted({
        eventId: base.eventId,
        occurredAt: base.occurredAt,
        onboardingSessionId: base.onboardingSessionId,
        applicationVersion: base.applicationVersion,
        screenDocumentId: base.screenDocumentId,
        correlationId: base.correlationId,
        operationId: base.operationId,
        experiment: base.experiment,
        languageSetId,
        languageSetVersion,
      });
      if (emitted.ok) {
        completedEmitted = true;
      }
    });
  }

  async function emitExitedIfNeeded(): Promise<void> {
    const events = options.events;
    const base = eventBase();
    if (
      events === undefined ||
      base === undefined ||
      !startedEmitted ||
      exitedEmitted ||
      completedEmitted
    ) {
      return;
    }
    await ignoreInstrumentation(async () => {
      const emitted = await events.emitOnboardingExited({
        eventId: base.eventId,
        occurredAt: base.occurredAt,
        onboardingSessionId: base.onboardingSessionId,
        applicationVersion: base.applicationVersion,
        screenDocumentId: base.screenDocumentId,
        correlationId: base.correlationId,
        operationId: base.operationId,
        experiment: base.experiment,
        reason: "user_selected_exit",
      });
      if (emitted.ok) {
        exitedEmitted = true;
      }
    });
  }

  async function emitFallbackIfNeeded(
    reason: string,
    evidence: OnboardingExposureSubject,
  ): Promise<void> {
    const events = options.events;
    const mapped = safeFallbackReasonFrom(reason);
    if (
      events === undefined ||
      mapped === undefined ||
      fallbackEmitted ||
      fallbackEmissionInFlight ||
      !evaluateExposureGate(evidence).ok
    ) {
      return;
    }
    const base = eventBase();
    if (base === undefined) {
      return;
    }
    fallbackEmissionInFlight = true;
    const failedSectionId =
      state.renderPlan !== undefined &&
      state.renderPlan.kind === "safe_local_fallback"
        ? state.renderPlan.failedSectionId
        : undefined;
    try {
      await ignoreInstrumentation(async () => {
        const emitted = await events.emitSafeFallbackRendered({
          eventId: base.eventId,
          occurredAt: base.occurredAt,
          onboardingSessionId: base.onboardingSessionId,
          applicationVersion: base.applicationVersion,
          screenDocumentId: base.screenDocumentId,
          correlationId: base.correlationId,
          operationId: base.operationId,
          experiment: base.experiment,
          reason: mapped,
          ...(failedSectionId === undefined ? {} : { failedSectionId }),
        });
        if (emitted.ok) {
          fallbackEmitted = true;
        }
      });
    } finally {
      fallbackEmissionInFlight = false;
    }
  }

  async function emitSynchronizationIfNeeded(
    result: SubmitProfileMutationResult,
  ): Promise<void> {
    const events = options.events;
    const base = eventBase();
    if (events === undefined || base === undefined || result.ok) {
      return;
    }
    if (
      result.kind === "local_validation" ||
      result.kind === "language_set_version_conflict" ||
      result.kind === "operation_identifier_reused" ||
      result.kind === "screen_resolve_failed"
    ) {
      return;
    }
    const code =
      "code" in result && typeof result.code === "string"
        ? result.code
        : result.kind;
    if (!isSynchronizationFailureCode(code)) {
      return;
    }
    const retryable =
      "context" in result &&
      isRecord(result.context) &&
      result.context.retryable === true
        ? true
        : retryableSynchronizationCode(code);
    await ignoreInstrumentation(async () => {
      await events.emitSynchronizationFailed({
        eventId: base.eventId,
        occurredAt: base.occurredAt,
        onboardingSessionId: base.onboardingSessionId,
        applicationVersion: base.applicationVersion,
        screenDocumentId: base.screenDocumentId,
        correlationId: base.correlationId,
        operationId: base.operationId,
        experiment: base.experiment,
        resultCode: code,
        retryable,
        attemptNumber: Math.max(submitAttemptNumber, 1),
      });
    });
  }

  function applyThrown(
    error: unknown,
    command: OnboardingInterruptedCommand,
  ): void {
    if (isAuthTokenProviderError(error)) {
      enterAuthPaused(command, {
        reason: error.code,
        messageId: error.message,
      });
      return;
    }
    if (isNetworkFailure(error)) {
      enterReconnect(command);
      return;
    }
    if (error instanceof AuthenticatedApiClientError) {
      enterTerminal(error.code, { messageId: error.message });
      return;
    }
    enterTerminal("terminal_failure", {
      messageId: errorMessageId(error),
    });
  }

  function hydrateCurrentProfile(document: ScreenDocument): void {
    if (!isRecord(document.currentProfile)) {
      return;
    }
    options.form.hydrateFromLanguageProfileView(document.currentProfile);
  }

  async function persistResolvedDocument(
    document: ScreenDocument,
  ): Promise<void> {
    const store = options.offlineStore;
    if (store === undefined) {
      return;
    }
    try {
      const guard = options.accountGuard;
      if (guard !== undefined) {
        const applied = await guard.applyOnlineResolution(document);
        if (!applied.ok) {
          return;
        }
      } else {
        const key = partitionKeyFromDocument(document);
        if (key === undefined) {
          return;
        }
        const opened = await store.open(key);
        if (!opened.ok) {
          return;
        }
      }
      await store.putDocument(document);
    } catch {
      // Persistence must not pause or fail the guided product path.
    }
  }

  function pendingMutationRequestFromState(): unknown | undefined {
    const document = state.document;
    if (document === undefined) {
      return undefined;
    }
    const selections = options.form.languageSetSelections();
    if (selections === undefined) {
      return undefined;
    }
    let operationId: string;
    try {
      operationId = options.operationIds.requireForDocumentResolve();
    } catch {
      return undefined;
    }
    const screenDocumentId = readString(document.screenDocumentId);
    const onboardingSessionId = readString(document.onboardingSessionId);
    const correlationId = readString(document.correlationId);
    const documentOperationId = readString(document.operationId);
    if (
      screenDocumentId === undefined ||
      onboardingSessionId === undefined ||
      correlationId === undefined ||
      documentOperationId !== operationId
    ) {
      return undefined;
    }
    const request: Record<string, unknown> = {
      operationId,
      screenDocumentId,
      onboardingSessionId,
      correlationId,
      nativeLanguageOptionId: selections.nativeLanguageOptionId,
      learningLanguageOptionId: selections.learningLanguageOptionId,
      targetLanguageOptionIds: [...selections.targetLanguageOptionIds],
    };
    const observedVersion = options.form.snapshot().observedVersion;
    if (observedVersion !== undefined) {
      request.observedVersion = observedVersion;
    }
    return request;
  }

  async function queuePendingSubmitMutation(): Promise<void> {
    const store = options.offlineStore;
    if (store === undefined) {
      return;
    }
    if (
      options.accountGuard !== undefined &&
      !options.accountGuard.maySubmitPendingMutation()
    ) {
      return;
    }
    const request = pendingMutationRequestFromState();
    if (request === undefined) {
      return;
    }
    try {
      await store.putPendingMutation(request);
    } catch {
      // Queue failure must not replace the authentication-paused or
      // reconnect recovery phase.
    }
  }

  async function applySuccessfulDocument(
    document: ScreenDocument,
    resolved: ResolveScreenResult,
  ): Promise<void> {
    resetExperimentSession();
    hydrateCurrentProfile(document);
    const renderPlan = options.registry.resolveDocument(document);
    state.document = document;
    state.renderPlan = renderPlan;
    state.resolved = resolved;
    if (readAssignedExperiment(document) !== undefined) {
      captureMonotonicBaseline();
    }
    await persistResolvedDocument(document);
    if (renderPlan.kind === "safe_local_fallback") {
      enter("compatibility_fallback", {
        document,
        renderPlan,
        resolved,
        diagnosticRequired: true,
        failure: { reason: renderPlan.reason },
      });
      return;
    }
    enter("rendering", {
      document,
      renderPlan,
      resolved,
      visibleRequiredSectionIndex: 0,
      diagnosticRequired: false,
    });
  }

  async function applyResolveResult(resolved: ResolveScreenResult): Promise<void> {
    state.resolved = resolved;
    if (resolved.ok) {
      await applySuccessfulDocument(resolved.document, resolved);
      return;
    }
    const errorCode = isRecord(resolved.error)
      ? readString(resolved.error.code)
      : undefined;
    if (isAuthPauseCode(errorCode)) {
      enterAuthPaused("resolve", {
        reason: errorCode,
        messageId: readString(resolved.error?.messageId),
      });
      return;
    }
    if (COMPATIBILITY_RESOLVE_REASONS.includes(resolved.reason)) {
      enterCompatibility(resolved);
      return;
    }
    enterTerminal(resolved.reason, {
      ...(resolved.status === undefined ? {} : { status: resolved.status }),
      ...(readString(resolved.error?.messageId) === undefined
        ? {}
        : { messageId: readString(resolved.error?.messageId) }),
    });
  }

  async function runResolve(
    input: { readonly replaceOperationId?: boolean } = {},
  ): Promise<void> {
    if (input.replaceOperationId === true) {
      try {
        options.operationIds.beginNewLogicalMutation();
      } catch (error) {
        if (isOperationIdLifecycleError(error)) {
          enterTerminal(error.code, { messageId: error.message });
          return;
        }
        applyThrown(error, "resolve");
        return;
      }
    }
    const token = ++generation;
    enter("resolving", { interruptedCommand: undefined, failure: undefined });
    try {
      const operationId = options.operationIds.createBeforeDocumentResolve();
      const resolved = await options.resolve.resolve({
        operationId,
        capabilitiesOptions: { registry: options.registry },
      });
      if (token !== generation) {
        return;
      }
      await applyResolveResult(resolved);
    } catch (error) {
      if (token !== generation) {
        return;
      }
      applyThrown(error, "resolve");
    }
  }

  async function applySubmitResult(
    result: SubmitProfileMutationResult,
  ): Promise<void> {
    state.submitResult = result;
    if (result.ok) {
      enter("completed", { submitResult: result, diagnosticRequired: false });
      await emitCompletedIfNeeded(result);
      return;
    }
    if (result.kind === "screen_resolve_failed") {
      if (COMPATIBILITY_RESOLVE_REASONS.includes(result.reason)) {
        enterCompatibility({
          ok: false,
          reason: result.reason,
          ...(result.status === undefined ? {} : { status: result.status }),
        });
        return;
      }
      enterTerminal(result.reason, {
        ...(result.status === undefined ? {} : { status: result.status }),
      });
      return;
    }
    if (result.kind === "api_error" && isAuthPauseCode(result.code)) {
      await queuePendingSubmitMutation();
      enterAuthPaused("submit", {
        reason: result.code,
        messageId: result.messageId,
      });
      await emitSynchronizationIfNeeded(result);
      return;
    }
    if (LOCAL_EDITING_SUBMIT_KINDS.includes(result.kind)) {
      enter("editing", { submitResult: result });
      await emitValidationIfNeeded(result);
      return;
    }
    if (FRESH_RESOLVE_SUBMIT_KINDS.includes(result.kind)) {
      await runResolve({ replaceOperationId: true });
      return;
    }
    enterTerminal(result.kind, {
      ...("status" in result && result.status !== undefined
        ? { status: result.status }
        : {}),
      ...("messageId" in result && result.messageId !== undefined
        ? { messageId: result.messageId }
        : {}),
    });
    await emitSynchronizationIfNeeded(result);
  }

  async function runSubmit(): Promise<void> {
    if (state.resolved === undefined) {
      enterTerminal("screen_resolve_failed");
      return;
    }
    const token = ++generation;
    submitAttemptNumber += 1;
    enter("submitting", { interruptedCommand: undefined, failure: undefined });
    try {
      const result = await options.submit.submit({
        form: options.form.snapshot(),
        resolved: state.resolved,
      });
      if (token !== generation) {
        return;
      }
      await applySubmitResult(result);
    } catch (error) {
      if (token !== generation) {
        return;
      }
      if (isAuthTokenProviderError(error) || isNetworkFailure(error)) {
        await queuePendingSubmitMutation();
      }
      applyThrown(error, "submit");
    }
  }

  function beginSubmit(): void {
    submitInFlight = runSubmit();
  }

  async function retryInterrupted(): Promise<void> {
    if (recoveryInFlight !== undefined) {
      await recoveryInFlight;
      return;
    }
    recoveryInFlight = recoverInterrupted();
    try {
      await recoveryInFlight;
    } finally {
      recoveryInFlight = undefined;
    }
  }

  async function recoverInterrupted(): Promise<void> {
    const command = state.interruptedCommand;
    if (
      command === undefined ||
      (state.phase !== "authentication_paused" &&
        state.phase !== "reconnect_required")
    ) {
      return;
    }
    const reconnect = options.reconnect;
    if (reconnect !== undefined) {
      let synchronized: ReconnectResult;
      try {
        synchronized = await reconnect.synchronize();
      } catch (error) {
        applyThrown(error, command);
        return;
      }
      if (!synchronized.ok) {
        if (synchronized.reason === "authentication_paused") {
          enterAuthPaused(command, {
            reason: synchronized.code,
            messageId: `error.${synchronized.code}`,
          });
          return;
        }
        if (command === "submit") {
          enterReconnect(command);
          return;
        }
      } else if (synchronized.mutation.status === "completed") {
        await applySubmitResult(synchronized.mutation.result);
        return;
      } else if (synchronized.mutation.status === "retryable_failure") {
        enterReconnect(command);
        return;
      }
    }
    if (command === "resolve") {
      await runResolve();
      return;
    }
    await runSubmit();
  }

  function applyConfirmRole(dispatched: AllowlistedDispatchedAction): void {
    const context = dispatched.localContext;
    if (context === undefined) {
      return;
    }
    const nativeOptionId = readString(context.nativeOptionId);
    const learningOptionId = readString(context.learningOptionId);
    const compactTargets = readStringArray(context.targetOptionIds);
    if (
      nativeOptionId !== undefined ||
      learningOptionId !== undefined ||
      compactTargets !== undefined
    ) {
      options.form.applyCompactSelection({
        nativeOptionId,
        learningOptionId,
        targetOptionIds: compactTargets ?? [],
      });
      return;
    }
    const role = context.role;
    const selected = readStringArray(context.selectedOptionIds);
    if (isFormRole(role) && selected !== undefined) {
      options.form.applyRoleSelection(role, selected);
    }
  }

  function applyAdvance(delta: number): void {
    const maxIndex = Math.max(requiredSectionCount(state.renderPlan) - 1, 0);
    const next = Math.min(
      Math.max(state.visibleRequiredSectionIndex + delta, 0),
      maxIndex,
    );
    state.visibleRequiredSectionIndex = next;
  }

  function revealRequiredSection(index: number): void {
    const maxIndex = Math.max(requiredSectionCount(state.renderPlan) - 1, 0);
    const next = Math.min(Math.max(index, 0), maxIndex);
    if (next === state.visibleRequiredSectionIndex) {
      return;
    }
    state.visibleRequiredSectionIndex = next;
    notify();
  }

  const handlers: SemanticActionHandlers = {
    advance(dispatched) {
      // Compact Continue emits advance plus role selections in localContext
      // (T239 / AC-US5-001). Guided advance has no localContext and is a no-op
      // inside applyConfirmRole.
      applyConfirmRole(dispatched);
      applyAdvance(1);
    },
    go_back() {
      applyAdvance(-1);
    },
    confirm_role(dispatched) {
      applyConfirmRole(dispatched);
    },
    submit_language_profile() {
      beginSubmit();
    },
    exit_onboarding() {
      // Guided baseline keeps the editing phase. T217 emits onboarding_exited
      // for experiment-capable documents after start and before completion.
    },
  };

  return {
    getSnapshot: snapshot,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    form() {
      return options.form;
    },
    revealRequiredSection,
    async start() {
      if (startRequested) {
        return;
      }
      startRequested = true;
      await runResolve();
    },
    async acknowledgeRendered(evidence) {
      if (state.phase === "compatibility_fallback") {
        if (
          !state.safeFallbackContinued ||
          evidence === undefined ||
          !evaluateExposureGate(evidence).ok
        ) {
          return;
        }
        const reason =
          state.renderPlan !== undefined &&
          state.renderPlan.kind === "safe_local_fallback"
            ? state.renderPlan.reason
            : (state.failure?.reason ?? "document_incompatible");
        await emitFallbackIfNeeded(reason, evidence);
        return;
      }
      if (state.phase !== "rendering") {
        return;
      }
      enter("editing");
      if (evidence === undefined) {
        return;
      }
      if (!evaluateExposureGate(evidence).ok) {
        return;
      }
      await emitStartedIfNeeded();
      await emitExposureIfNeeded(evidence);
    },
    async dispatchAction(candidate) {
      if (state.phase !== "editing") {
        const rejected: SemanticActionDispatchResult = {
          kind: "rejected",
          reason: "forbidden",
          actionType: undefined,
          emitDiagnostic: true,
        };
        state.lastDispatch = rejected;
        return rejected;
      }
      const allowlists = allowlistsOf(state.document);
      if (allowlists === undefined) {
        const rejected: SemanticActionDispatchResult = {
          kind: "rejected",
          reason: "forbidden",
          actionType: undefined,
          emitDiagnostic: true,
        };
        enter("compatibility_fallback", {
          lastDispatch: rejected,
          diagnosticRequired: true,
          failure: { reason: "document_incompatible" },
        });
        return rejected;
      }
      const result = dispatchSemanticAction(candidate, allowlists, handlers);
      state.lastDispatch = result;
      if (result.kind === "rejected" && result.emitDiagnostic) {
        state.diagnosticRequired = true;
      }
      notify();
      if (
        result.kind === "dispatched" &&
        result.actionType === "exit_onboarding"
      ) {
        await emitExitedIfNeeded();
      }
      if (
        result.kind === "dispatched" &&
        result.actionType === "submit_language_profile" &&
        submitInFlight !== undefined
      ) {
        await submitInFlight;
      }
      return result;
    },
    async continueSafeLocalFallback() {
      if (state.phase !== "compatibility_fallback") {
        return;
      }
      if (state.safeFallbackContinued) {
        return;
      }
      state.safeFallbackContinued = true;
      notify();
    },
    resumeAfterAuthentication() {
      return retryInterrupted();
    },
    retryReconnect() {
      return retryInterrupted();
    },
  };
}
