/**
 * Onboarding application controller / state machine (T214).
 *
 * Observable phases: resolving, rendering, editing, submitting, completed,
 * compatibility_fallback, authentication_paused, reconnect_required, and
 * terminal_failure.
 *
 * Guided baseline (FR-SCR-001..009, AC-US1-003) composes T208 resolve, T204
 * semantic dispatch, and T211 submit. It MUST NOT require experiment assignment,
 * timing anchors, event emitters, or the exposure gate (those remain T217).
 * FR-OFF-006: expired/missing identity tokens pause in `authentication_paused`.
 * Network transport failure enters `reconnect_required`. T228 later wires the
 * T226 reconnect orchestrator into those phases; this module only retries the
 * interrupted guided resolve or submit.
 * FM-LS-004 / FR-OFF-005: `language_set_version_conflict` mints a new
 * OperationId and re-resolves so the current profile (and observedVersion) are
 * refreshed before another submit. FM-OFF-002 / FR-OFF-003: changed-payload
 * `operation_identifier_reused` likewise starts a new logical mutation with a
 * new OperationId. Local validation remains editing-only recovery.
 *
 * This module does not import Vue, a router, a global state library, events.ts,
 * or exposure_gate.ts.
 */

import {
  isAuthTokenProviderError,
  type AuthTokenProviderErrorCode,
} from "@/app/auth/auth_token_provider";
import { AuthenticatedApiClientError } from "@/shared/contracts/api_client";
import type { ScreenDocument } from "@/shared/contracts/types";
import {
  dispatchSemanticAction,
  type AllowlistedDispatchedAction,
  type SemanticActionDispatchResult,
  type SemanticActionHandlers,
} from "./action_dispatch";
import {
  isOperationIdLifecycleError,
  type OperationIdLifecycle,
} from "./operation_id";
import type {
  ResolveScreenFailureReason,
  ResolveScreenResult,
  ScreenResolveClient,
} from "./resolve_screen";
import type {
  SubmitProfileMutation,
  SubmitProfileMutationResult,
} from "./submit_profile_mutation";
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
};

export type OnboardingControllerListener = () => void;

export type OnboardingController = {
  getSnapshot(): OnboardingControllerSnapshot;
  subscribe(listener: OnboardingControllerListener): () => void;
  form(): LanguageProfileForm;
  start(): Promise<void>;
  acknowledgeRendered(): void;
  dispatchAction(candidate: unknown): Promise<SemanticActionDispatchResult>;
  resumeAfterAuthentication(): Promise<void>;
  retryReconnect(): Promise<void>;
};

export type OnboardingControllerOptions = {
  readonly resolve: ScreenResolveClient;
  readonly submit: SubmitProfileMutation;
  readonly operationIds: OperationIdLifecycle;
  readonly form: LanguageProfileForm;
  readonly registry: Pick<RendererRegistry, "resolveDocument" | "isRegistered">;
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
  };
}

function allowlistsOf(
  document: ScreenDocument | undefined,
): ScreenAllowlistsView | undefined {
  return document === undefined ? undefined : readScreenAllowlists(document);
}

/**
 * Create the guided-baseline onboarding state machine.
 * Call `start()` after `subscribe` so resolving is observable.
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
  };
  let startRequested = false;
  let generation = 0;
  let submitInFlight: Promise<void> | undefined;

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

  function applySuccessfulDocument(
    document: ScreenDocument,
    resolved: ResolveScreenResult,
  ): void {
    hydrateCurrentProfile(document);
    const renderPlan = options.registry.resolveDocument(document);
    state.document = document;
    state.renderPlan = renderPlan;
    state.resolved = resolved;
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

  function applyResolveResult(resolved: ResolveScreenResult): void {
    state.resolved = resolved;
    if (resolved.ok) {
      applySuccessfulDocument(resolved.document, resolved);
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
      applyResolveResult(resolved);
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
      enterAuthPaused("submit", {
        reason: result.code,
        messageId: result.messageId,
      });
      return;
    }
    if (LOCAL_EDITING_SUBMIT_KINDS.includes(result.kind)) {
      enter("editing", { submitResult: result });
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
  }

  async function runSubmit(): Promise<void> {
    if (state.resolved === undefined) {
      enterTerminal("screen_resolve_failed");
      return;
    }
    const token = ++generation;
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
      applyThrown(error, "submit");
    }
  }

  function beginSubmit(): void {
    submitInFlight = runSubmit();
  }

  async function retryInterrupted(): Promise<void> {
    const command = state.interruptedCommand;
    if (
      command === undefined ||
      (state.phase !== "authentication_paused" &&
        state.phase !== "reconnect_required")
    ) {
      return;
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

  const handlers: SemanticActionHandlers = {
    advance() {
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
      // T217 emits onboarding_exited. Guided baseline keeps the editing phase.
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
    async start() {
      if (startRequested) {
        return;
      }
      startRequested = true;
      await runResolve();
    },
    acknowledgeRendered() {
      if (state.phase !== "rendering") {
        return;
      }
      enter("editing");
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
        result.actionType === "submit_language_profile" &&
        submitInFlight !== undefined
      ) {
        await submitInFlight;
      }
      return result;
    },
    resumeAfterAuthentication() {
      return retryInterrupted();
    },
    retryReconnect() {
      return retryInterrupted();
    },
  };
}
