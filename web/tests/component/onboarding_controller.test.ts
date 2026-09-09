import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AuthTokenProviderError } from "@/app/auth/auth_token_provider";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import { parseProfileMutationRequest } from "@/shared/contracts/validate";
import { createLanguageProfileForm } from "@/features/onboarding/domain/language_profile_form";
import {
  createOperationIdLifecycle,
  type OperationIdEntropy,
} from "@/features/onboarding/application/operation_id";
import {
  SCREEN_RESOLVE_PATH,
  createScreenResolveClient,
} from "@/features/onboarding/application/resolve_screen";
import { LANGUAGE_PROFILE_MUTATIONS_PATH } from "@/features/onboarding/infrastructure/profile_api";
import { createSubmitProfileMutation } from "@/features/onboarding/application/submit_profile_mutation";
import {
  ONBOARDING_CONTROLLER_PHASES,
  createOnboardingController,
  type OnboardingController,
  type OnboardingControllerPhase,
} from "@/features/onboarding/application/onboarding_controller";
import {
  SCREEN_COMPONENT_TYPES,
  createRendererRegistry,
  type ScreenActionType,
  type ScreenComponentType,
} from "@/features/onboarding/interface/renderer/registry";

const APPLICATION_ORIGIN = "https://app.example.test";
const DOCUMENT_OPERATION_ID = "00000000-0000-4000-8000-000000000003";
const REFRESH_OPERATION_ID = "550e8400-e29b-41d4-a716-446655440000";
const ONBOARDING_EVENTS_PATH = "/api/v1/onboarding/events";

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

function entropyFor(id: string): OperationIdEntropy {
  return { randomUUID: () => id };
}

function sequenceEntropy(ids: readonly string[]): OperationIdEntropy {
  let index = 0;
  return {
    randomUUID() {
      const next = ids[index];
      index += 1;
      if (next === undefined) {
        throw new Error("entropy exhausted");
      }
      return next;
    },
  };
}

function cloneRecord(value: unknown): Record<string, unknown> {
  return JSON.parse(JSON.stringify(value)) as Record<string, unknown>;
}

function operationIdFromInit(init: RequestInit | undefined): string | undefined {
  if (init === undefined || init.body === undefined) {
    return undefined;
  }
  const parsed = JSON.parse(String(init.body)) as Record<string, unknown>;
  return typeof parsed.operationId === "string" ? parsed.operationId : undefined;
}

function documentForResolve(
  base: Record<string, unknown>,
  init: RequestInit | undefined,
): Record<string, unknown> {
  const clone = cloneRecord(base);
  const operationId = operationIdFromInit(init);
  if (operationId !== undefined) {
    clone.operationId = operationId;
  }
  return clone;
}

function withCurrentProfileVersion(
  document: Record<string, unknown>,
  version: number,
): Record<string, unknown> {
  const clone = cloneRecord(document);
  const profile = clone.currentProfile;
  if (isRecord(profile)) {
    profile.version = version;
  }
  return clone;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function stubRenderer(name: string): { readonly name: string } {
  return { name };
}

function registerAll(
  types: readonly ScreenComponentType[] = SCREEN_COMPONENT_TYPES,
): ReturnType<typeof createRendererRegistry> {
  const registry = createRendererRegistry();
  for (const componentType of types) {
    registry.register(componentType, stubRenderer(componentType));
  }
  return registry;
}

function firstSaveDocument(): Record<string, unknown> {
  const document = readFixture(
    "screen-document/guided-without-assignment-no-timing-anchor.json",
  ) as Record<string, unknown>;
  const clone = JSON.parse(JSON.stringify(document)) as Record<string, unknown>;
  delete clone.currentProfile;
  return clone;
}

function existingProfileDocument(): Record<string, unknown> {
  return cloneRecord(
    readFixture(
      "screen-document/guided-without-assignment-no-timing-anchor.json",
    ),
  );
}

function screenAction(
  actionType: ScreenActionType,
  actionId = `${actionType}_id`,
): Record<string, unknown> {
  return {
    actionId,
    actionType,
    label: { messageId: `action.${actionType}`, fallbackText: actionType },
    emphasis: "primary",
  };
}

function createApi(
  fetchImpl: typeof fetch,
  auth: FakeAuthTokenProvider = new FakeAuthTokenProvider({
    kind: "valid",
    token: FAKE_AUTH_TOKEN,
  }),
): AuthenticatedApiClient {
  return new AuthenticatedApiClient({
    auth,
    fetch: fetchImpl,
    origin: APPLICATION_ORIGIN,
  });
}

function createController(input: {
  readonly fetchImpl: typeof fetch;
  readonly auth?: FakeAuthTokenProvider;
  readonly registry?: ReturnType<typeof createRendererRegistry>;
  readonly entropy?: OperationIdEntropy;
}): {
  readonly controller: OnboardingController;
  readonly operationIds: ReturnType<typeof createOperationIdLifecycle>;
  readonly auth: FakeAuthTokenProvider;
} {
  const auth =
    input.auth ??
    new FakeAuthTokenProvider({ kind: "valid", token: FAKE_AUTH_TOKEN });
  const api = createApi(input.fetchImpl, auth);
  const operationIds = createOperationIdLifecycle({
    entropy: input.entropy ?? entropyFor(DOCUMENT_OPERATION_ID),
  });
  const form = createLanguageProfileForm();
  const registry = input.registry ?? registerAll();
  const controller = createOnboardingController({
    resolve: createScreenResolveClient(api),
    submit: createSubmitProfileMutation(api, operationIds),
    operationIds,
    form,
    registry,
  });
  return { controller, operationIds, auth };
}

async function waitForPhase(
  controller: OnboardingController,
  phase: OnboardingControllerPhase,
): Promise<void> {
  if (controller.getSnapshot().phase === phase) {
    return;
  }
  await new Promise<void>((resolve, reject) => {
    const timeout = setTimeout(() => {
      unsubscribe();
      reject(
        new Error(
          `timed out waiting for ${phase}, was ${controller.getSnapshot().phase}`,
        ),
      );
    }, 2000);
    const unsubscribe = controller.subscribe(() => {
      if (controller.getSnapshot().phase === phase) {
        clearTimeout(timeout);
        unsubscribe();
        resolve();
      }
    });
    if (controller.getSnapshot().phase === phase) {
      clearTimeout(timeout);
      unsubscribe();
      resolve();
    }
  });
}

async function reachEditing(
  controller: OnboardingController,
): Promise<void> {
  const started = controller.start();
  await waitForPhase(controller, "rendering");
  controller.acknowledgeRendered();
  await waitForPhase(controller, "editing");
  await started;
}

describe("onboarding controller", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("exposes every required observable phase", () => {
    expect([...ONBOARDING_CONTROLLER_PHASES]).toEqual([
      "resolving",
      "rendering",
      "editing",
      "submitting",
      "completed",
      "compatibility_fallback",
      "authentication_paused",
      "reconnect_required",
      "terminal_failure",
    ]);
  });

  it("starts in resolving so loading is observable before fetch settles", async () => {
    let release: ((value: Response) => void) | undefined;
    const fetchImpl = vi.fn<typeof fetch>(
      () =>
        new Promise<Response>((resolve) => {
          release = resolve;
        }),
    );
    const { controller } = createController({ fetchImpl });
    expect(controller.getSnapshot().phase).toBe("resolving");

    const started = controller.start();
    expect(controller.getSnapshot().phase).toBe("resolving");
    await vi.waitFor(() => {
      expect(release).toBeDefined();
    });
    release?.(jsonResponse(firstSaveDocument()));
    await waitForPhase(controller, "rendering");
    await started;
  });

  it("completes the guided first save without assignment, timing anchors, events, or exposure (AC-US1-003)", async () => {
    const document = firstSaveDocument();
    expect(document).not.toHaveProperty("currentProfile");
    expect(document).not.toHaveProperty("timingAnchor");
    expect(document.experimentDelivery).toMatchObject({
      kind: "guided_without_assignment",
    });
    const accepted = readFixture("mutations/accepted.json");
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === SCREEN_RESOLVE_PATH) {
        return jsonResponse(document);
      }
      return jsonResponse(accepted);
    });
    const { controller, operationIds } = createController({ fetchImpl });
    const observed: OnboardingControllerPhase[] = [];
    controller.subscribe(() => {
      observed.push(controller.getSnapshot().phase);
    });

    await reachEditing(controller);
    expect(
      controller.form().applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["de"],
      }),
    ).toBe(true);

    const dispatched = await controller.dispatchAction(
      screenAction("submit_language_profile", "submit_profile"),
    );
    expect(dispatched).toMatchObject({
      kind: "dispatched",
      actionType: "submit_language_profile",
    });
    expect(controller.getSnapshot().phase).toBe("completed");
    expect(observed).toContain("resolving");
    expect(observed).toContain("rendering");
    expect(observed).toContain("editing");
    expect(observed).toContain("submitting");
    expect(observed).toContain("completed");

    const submitResult = controller.getSnapshot().submitResult;
    expect(submitResult).toMatchObject({
      ok: true,
      kind: "accepted",
    });
    if (submitResult?.ok && submitResult.kind === "accepted") {
      expect(submitResult.result.createdFirstLanguageSet).toBe(true);
      expect(submitResult.result.profile).toMatchObject({ version: 1 });
    }

    expect(fetchImpl).toHaveBeenCalledTimes(2);
    expect(requestUrlAt(fetchImpl, 0).pathname).toBe(SCREEN_RESOLVE_PATH);
    expect(requestUrlAt(fetchImpl, 1).pathname).toBe(
      LANGUAGE_PROFILE_MUTATIONS_PATH,
    );
    for (const index of [0, 1]) {
      expect(requestUrlAt(fetchImpl, index).pathname).not.toBe(
        ONBOARDING_EVENTS_PATH,
      );
    }
    const mutationBody = JSON.parse(String(fetchInitAt(fetchImpl, 1).body)) as Record<
      string,
      unknown
    >;
    expect(parseProfileMutationRequest(mutationBody).ok).toBe(true);
    expect(mutationBody.operationId).toBe(DOCUMENT_OPERATION_ID);
    expect(mutationBody.operationId).toBe(operationIds.current());
    expect(mutationBody).not.toHaveProperty("observedVersion");
    expect(mutationBody).not.toHaveProperty("productUserId");
    expect(mutationBody).not.toHaveProperty("accountBindingId");
    expect(controller.getSnapshot().renderPlan?.kind).toBe("render");
  });

  it("dispatches confirm_role into form state and advances guided sections (FR-SCR-003/004)", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () =>
      jsonResponse(firstSaveDocument()),
    );
    const { controller } = createController({ fetchImpl });
    await reachEditing(controller);

    const confirm = await controller.dispatchAction({
      action: screenAction("confirm_role", "confirm_native"),
      role: "native",
      selectedOptionIds: ["en"],
    });
    expect(confirm.kind).toBe("dispatched");
    expect(controller.getSnapshot().form.nativeLanguageOptionId).toBe("en");

    expect(controller.getSnapshot().visibleRequiredSectionIndex).toBe(0);
    await controller.dispatchAction(screenAction("advance", "advance_roles"));
    expect(controller.getSnapshot().visibleRequiredSectionIndex).toBe(1);
    await controller.dispatchAction(screenAction("go_back", "back_profile"));
    expect(controller.getSnapshot().visibleRequiredSectionIndex).toBe(0);
  });

  it("rejects forbidden actions without submitting (FR-SCR-005)", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () =>
      jsonResponse(firstSaveDocument()),
    );
    const { controller } = createController({ fetchImpl });
    await reachEditing(controller);

    const rejected = await controller.dispatchAction({
      actionId: "exec",
      actionType: "run_script",
      script: "alert(1)",
    });
    expect(rejected).toMatchObject({
      kind: "rejected",
      reason: "forbidden",
      emitDiagnostic: true,
    });
    expect(controller.getSnapshot().phase).toBe("editing");
    expect(controller.getSnapshot().diagnosticRequired).toBe(true);
    expect(fetchImpl).toHaveBeenCalledTimes(1);
  });

  it("returns to editing when local LanguageSet validation fails", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () =>
      jsonResponse(firstSaveDocument()),
    );
    const { controller } = createController({ fetchImpl });
    await reachEditing(controller);

    await controller.dispatchAction(
      screenAction("submit_language_profile", "submit_profile"),
    );
    expect(controller.getSnapshot().phase).toBe("editing");
    expect(controller.getSnapshot().submitResult).toMatchObject({
      ok: false,
      kind: "local_validation",
    });
    expect(fetchImpl).toHaveBeenCalledTimes(1);
  });

  it("refreshes profile and OperationId after language_set_version_conflict so a corrected retry succeeds (FM-LS-004)", async () => {
    const staleDocument = existingProfileDocument();
    const refreshedDocument = withCurrentProfileVersion(staleDocument, 2);
    const conflict = readFixture(
      "mutations/errors/language-set-version-conflict.json",
    );
    const accepted = readFixture("mutations/accepted.json");
    const fetchImpl = vi.fn<typeof fetch>(async (input, init) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === SCREEN_RESOLVE_PATH) {
        const requested = operationIdFromInit(init);
        const base =
          requested === REFRESH_OPERATION_ID ? refreshedDocument : staleDocument;
        return jsonResponse(documentForResolve(base, init));
      }
      const mutation = JSON.parse(String(init?.body)) as Record<string, unknown>;
      if (
        mutation.operationId === REFRESH_OPERATION_ID &&
        mutation.observedVersion === 2
      ) {
        return jsonResponse(accepted);
      }
      return jsonResponse(conflict, 409);
    });
    const { controller, operationIds } = createController({
      fetchImpl,
      entropy: sequenceEntropy([DOCUMENT_OPERATION_ID, REFRESH_OPERATION_ID]),
    });

    await reachEditing(controller);
    expect(controller.getSnapshot().form.observedVersion).toBe(1);

    await controller.dispatchAction(
      screenAction("submit_language_profile", "submit_stale"),
    );
    expect(controller.getSnapshot().phase).toBe("rendering");
    expect(controller.getSnapshot().submitResult).toMatchObject({
      ok: false,
      kind: "language_set_version_conflict",
    });
    expect(operationIds.current()).toBe(REFRESH_OPERATION_ID);
    expect(controller.getSnapshot().form.observedVersion).toBe(2);
    expect(controller.getSnapshot().document?.operationId).toBe(
      REFRESH_OPERATION_ID,
    );

    controller.acknowledgeRendered();
    await waitForPhase(controller, "editing");
    expect(
      controller.form().applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["ar"],
      }),
    ).toBe(true);
    expect(controller.getSnapshot().form.observedVersion).toBe(2);

    await controller.dispatchAction(
      screenAction("submit_language_profile", "submit_corrected"),
    );
    expect(controller.getSnapshot().phase).toBe("completed");
    expect(controller.getSnapshot().submitResult).toMatchObject({
      ok: true,
      kind: "accepted",
    });

    expect(fetchImpl).toHaveBeenCalledTimes(4);
    expect(requestUrlAt(fetchImpl, 0).pathname).toBe(SCREEN_RESOLVE_PATH);
    expect(requestUrlAt(fetchImpl, 1).pathname).toBe(
      LANGUAGE_PROFILE_MUTATIONS_PATH,
    );
    expect(requestUrlAt(fetchImpl, 2).pathname).toBe(SCREEN_RESOLVE_PATH);
    expect(requestUrlAt(fetchImpl, 3).pathname).toBe(
      LANGUAGE_PROFILE_MUTATIONS_PATH,
    );
    const firstMutation = JSON.parse(
      String(fetchInitAt(fetchImpl, 1).body),
    ) as Record<string, unknown>;
    const correctedMutation = JSON.parse(
      String(fetchInitAt(fetchImpl, 3).body),
    ) as Record<string, unknown>;
    expect(firstMutation.operationId).toBe(DOCUMENT_OPERATION_ID);
    expect(firstMutation.observedVersion).toBe(1);
    expect(correctedMutation.operationId).toBe(REFRESH_OPERATION_ID);
    expect(correctedMutation.observedVersion).toBe(2);
    expect(correctedMutation.targetLanguageOptionIds).toEqual(["ar"]);
    expect(parseProfileMutationRequest(correctedMutation).ok).toBe(true);
  });

  it("mints a new OperationId after operation_identifier_reused so a corrected retry succeeds (FM-OFF-002)", async () => {
    const document = firstSaveDocument();
    const reused = readFixture(
      "mutations/errors/operation-identifier-reused.json",
    );
    const accepted = readFixture("mutations/accepted.json");
    const fetchImpl = vi.fn<typeof fetch>(async (input, init) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === SCREEN_RESOLVE_PATH) {
        return jsonResponse(documentForResolve(document, init));
      }
      const mutation = JSON.parse(String(init?.body)) as Record<string, unknown>;
      if (mutation.operationId === REFRESH_OPERATION_ID) {
        return jsonResponse(accepted);
      }
      return jsonResponse(reused, 409);
    });
    const { controller, operationIds } = createController({
      fetchImpl,
      entropy: sequenceEntropy([DOCUMENT_OPERATION_ID, REFRESH_OPERATION_ID]),
    });

    await reachEditing(controller);
    expect(
      controller.form().applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["de"],
      }),
    ).toBe(true);

    await controller.dispatchAction(
      screenAction("submit_language_profile", "submit_reused"),
    );
    expect(controller.getSnapshot().phase).toBe("rendering");
    expect(controller.getSnapshot().submitResult).toMatchObject({
      ok: false,
      kind: "operation_identifier_reused",
    });
    expect(operationIds.current()).toBe(REFRESH_OPERATION_ID);
    expect(controller.getSnapshot().document?.operationId).toBe(
      REFRESH_OPERATION_ID,
    );

    controller.acknowledgeRendered();
    await waitForPhase(controller, "editing");
    expect(
      controller.form().applyCompactSelection({
        nativeOptionId: "en",
        learningOptionId: "es",
        targetOptionIds: ["ar"],
      }),
    ).toBe(true);

    await controller.dispatchAction(
      screenAction("submit_language_profile", "submit_corrected"),
    );
    expect(controller.getSnapshot().phase).toBe("completed");
    expect(controller.getSnapshot().submitResult).toMatchObject({
      ok: true,
      kind: "accepted",
    });

    const firstMutation = JSON.parse(
      String(fetchInitAt(fetchImpl, 1).body),
    ) as Record<string, unknown>;
    const correctedMutation = JSON.parse(
      String(fetchInitAt(fetchImpl, 3).body),
    ) as Record<string, unknown>;
    expect(firstMutation.operationId).toBe(DOCUMENT_OPERATION_ID);
    expect(correctedMutation.operationId).toBe(REFRESH_OPERATION_ID);
    expect(correctedMutation.operationId).not.toBe(firstMutation.operationId);
    expect(correctedMutation.targetLanguageOptionIds).toEqual(["ar"]);
    expect(parseProfileMutationRequest(correctedMutation).ok).toBe(true);
  });

  it("enters compatibility_fallback on 406 screen_compatibility_unavailable (FR-SCR-009)", async () => {
    const errorBody = readFixture("errors/screen-compatibility-unavailable.json");
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(errorBody, 406));
    const { controller } = createController({ fetchImpl });
    await controller.start();
    expect(controller.getSnapshot().phase).toBe("compatibility_fallback");
    expect(controller.getSnapshot().diagnosticRequired).toBe(true);
    expect(controller.getSnapshot().failure).toMatchObject({
      reason: "screen_compatibility_unavailable",
      status: 406,
    });
  });

  it("enters compatibility_fallback when the registry requires the fixed safe local fallback", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () =>
      jsonResponse(firstSaveDocument()),
    );
    const { controller } = createController({
      fetchImpl,
      registry: registerAll(["progress_indicator"]),
    });
    await controller.start();
    expect(controller.getSnapshot().phase).toBe("compatibility_fallback");
    expect(controller.getSnapshot().renderPlan).toMatchObject({
      kind: "safe_local_fallback",
      emitDiagnostic: true,
    });
    expect(controller.getSnapshot().diagnosticRequired).toBe(true);
  });

  it("keeps declared independently supportable fallbacks on the render path (FR-SCR-007..009)", async () => {
    const types: ScreenComponentType[] = [
      "text_notice_fallback",
      "native_language_selector_fallback",
      "learning_language_selector_fallback",
      "target_language_selector_fallback",
      "guided_language_profile_selection_fallback",
      "profile_summary_fallback",
      "submission_fallback",
      "progress_indicator",
      "validation_summary",
    ];
    const fetchImpl = vi.fn<typeof fetch>(async () =>
      jsonResponse(firstSaveDocument()),
    );
    const { controller } = createController({
      fetchImpl,
      registry: registerAll(types),
    });
    await reachEditing(controller);
    const plan = controller.getSnapshot().renderPlan;
    expect(plan?.kind).toBe("render");
    if (plan?.kind === "render") {
      expect(plan.required.every((section) => section.source === "fallback")).toBe(
        true,
      );
    }
  });

  it("pauses on expired identity tokens and resumes when a valid token is available (FR-OFF-006)", async () => {
    const document = firstSaveDocument();
    const auth = new FakeAuthTokenProvider({ kind: "expired" });
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(document));
    const { controller } = createController({ fetchImpl, auth });
    await controller.start();
    expect(controller.getSnapshot().phase).toBe("authentication_paused");
    expect(controller.getSnapshot().interruptedCommand).toBe("resolve");
    expect(fetchImpl).not.toHaveBeenCalled();

    auth.setSession({ kind: "valid", token: FAKE_AUTH_TOKEN });
    await controller.resumeAfterAuthentication();
    await waitForPhase(controller, "rendering");
    expect(fetchImpl).toHaveBeenCalledTimes(1);
  });

  it("enters reconnect_required when fetch fails with a network TypeError", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => {
      throw new TypeError("Failed to fetch");
    });
    const { controller } = createController({ fetchImpl });
    await controller.start();
    expect(controller.getSnapshot().phase).toBe("reconnect_required");
    expect(controller.getSnapshot().interruptedCommand).toBe("resolve");

    const document = firstSaveDocument();
    fetchImpl.mockImplementation(async () => jsonResponse(document));
    await controller.retryReconnect();
    await waitForPhase(controller, "rendering");
  });

  it("enters terminal_failure for an unrecoverable typed API error", async () => {
    const errorBody = {
      code: "account_access_unavailable",
      messageId: "error.account_access_unavailable",
      correlationId: "00000000-0000-4000-8000-000000000001",
    };
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(errorBody, 409));
    const { controller } = createController({ fetchImpl });
    await controller.start();
    expect(controller.getSnapshot().phase).toBe("terminal_failure");
    expect(controller.getSnapshot().failure).toMatchObject({
      reason: "api_error",
      status: 409,
    });
  });

  it("observes submitting then completed across the mutation round-trip", async () => {
    const document = firstSaveDocument();
    let release: ((value: Response) => void) | undefined;
    let resolveCount = 0;
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === SCREEN_RESOLVE_PATH) {
        resolveCount += 1;
        return jsonResponse(document);
      }
      return new Promise<Response>((resolve) => {
        release = resolve;
      });
    });
    const { controller } = createController({ fetchImpl });
    await reachEditing(controller);
    controller.form().applyCompactSelection({
      nativeOptionId: "en",
      learningOptionId: "es",
      targetOptionIds: ["de"],
    });

    const submitting = controller.dispatchAction(
      screenAction("submit_language_profile", "submit_profile"),
    );
    await waitForPhase(controller, "submitting");
    await vi.waitFor(() => {
      expect(release).toBeDefined();
    });
    release?.(jsonResponse(readFixture("mutations/accepted.json")));
    await submitting;
    expect(controller.getSnapshot().phase).toBe("completed");
    expect(resolveCount).toBe(1);
  });

  it("does not import Vue, a router, events, exposure, assignment, or timing in the application module", () => {
    const source = readFileSync(
      "src/features/onboarding/application/onboarding_controller.ts",
      "utf8",
    );
    expect(source).not.toMatch(/vue-router|pinia|vuex|redux/i);
    expect(source).not.toMatch(/\bfrom\s+["']vue["']/);
    expect(source).not.toMatch(/\bfrom\s+["']ajv["']/);
    expect(source).not.toMatch(/from\s+["']\.\/events["']/);
    expect(source).not.toMatch(/from\s+["']\.\/exposure_gate["']/);
    expect(source).not.toMatch(/emitExperimentVariantRendered|evaluateExposureGate/);
    expect(source).toMatch(/FR-SCR-001\.\.009/);
    expect(source).toMatch(/FR-OFF-006/);
    expect(source).toMatch(/AC-US1-003/);
    expect(source).toMatch(/MUST NOT require experiment assignment/);
  });

  it("maps AuthTokenProviderError during submit to authentication_paused", async () => {
    const document = firstSaveDocument();
    const auth = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    });
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === SCREEN_RESOLVE_PATH) {
        return jsonResponse(document);
      }
      throw new Error("mutate must not run after token expiry");
    });
    const { controller } = createController({ fetchImpl, auth });
    await reachEditing(controller);
    controller.form().applyCompactSelection({
      nativeOptionId: "en",
      learningOptionId: "es",
      targetOptionIds: ["de"],
    });
    auth.setSession({ kind: "expired" });
    await controller.dispatchAction(
      screenAction("submit_language_profile", "submit_profile"),
    );
    expect(controller.getSnapshot().phase).toBe("authentication_paused");
    expect(controller.getSnapshot().interruptedCommand).toBe("submit");
    const error = new AuthTokenProviderError("token_expired");
    expect(error.code).toBe("token_expired");
  });
});
