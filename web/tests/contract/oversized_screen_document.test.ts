/**
 * Oversized ScreenDocument contract (T223).
 *
 * FR-SEC-002: ScreenDocument values MUST be at most 256 KiB. The client rejects
 * an oversized body before the T034 AJV ScreenDocument parse.
 * FM-SCR-003: forbidden actions and values are never executed; the client
 * invokes the fixed safe local fallback and requires a diagnostic.
 *
 * T221 covers composed-root fallback UI for 406 / missing-renderer cases and
 * explicitly defers oversized-document contract coverage here.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import { parseScreenDocument } from "@/shared/contracts/validate";
import { createLanguageProfileForm } from "@/features/onboarding/domain/language_profile_form";
import { createOnboardingController } from "@/features/onboarding/application/onboarding_controller";
import { createOperationIdLifecycle } from "@/features/onboarding/application/operation_id";
import {
  MAX_SCREEN_DOCUMENT_BYTES,
  createScreenResolveClient,
  resolveScreenDocument,
} from "@/features/onboarding/application/resolve_screen";
import { createSubmitProfileMutation } from "@/features/onboarding/application/submit_profile_mutation";
import { LANGUAGE_PROFILE_MUTATIONS_PATH } from "@/features/onboarding/infrastructure/profile_api";
import OnboardingView from "@/features/onboarding/interface/OnboardingView.vue";
import {
  SCREEN_COMPONENT_TYPES,
  createRendererRegistry,
  findForbiddenContent,
  type RendererRegistry,
} from "@/features/onboarding/interface/renderer/registry";

const APPLICATION_ORIGIN = "https://app.example.test";
const SAMPLE_OPERATION_ID = "550e8400-e29b-41d4-a716-446655440000";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

const utf8 = new TextEncoder();

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

function cloneRecord(value: unknown): Record<string, unknown> {
  return JSON.parse(JSON.stringify(value)) as Record<string, unknown>;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function createApi(fetchImpl: typeof fetch): AuthenticatedApiClient {
  return new AuthenticatedApiClient({
    auth: new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    }),
    fetch: fetchImpl,
    origin: APPLICATION_ORIGIN,
  });
}

/**
 * Schema-shaped ScreenDocument JSON that exceeds 256 KiB and embeds forbidden
 * executable keys/values. Size rejection MUST win before T034 parse or T195
 * registry execution.
 */
function oversizedForbiddenScreenDocumentBody(): string {
  const document = cloneRecord(
    readFixture(
      "screen-document/guided-without-assignment-no-timing-anchor.json",
    ),
  );
  const sections = document.requiredSections;
  if (!Array.isArray(sections) || !isRecord(sections[0])) {
    throw new Error("expected a required section in the guided fixture");
  }
  const primary = sections[0].primary;
  if (!isRecord(primary)) {
    throw new Error("expected a primary component in the guided fixture");
  }
  primary.script = "alert(1)";
  primary.href = "javascript:alert(1)";
  primary.command = "run_unrestricted";
  document.padding = "x".repeat(MAX_SCREEN_DOCUMENT_BYTES);
  const body = JSON.stringify(document);
  if (utf8.encode(body).byteLength <= MAX_SCREEN_DOCUMENT_BYTES) {
    throw new Error("expected constructed ScreenDocument body to exceed 256 KiB");
  }
  return body;
}

function oversizedResponse(body: string): Response {
  return new Response(body, {
    status: 200,
    headers: { "Content-Type": "application/json" },
  });
}

function stubRegistry(): RendererRegistry {
  const registry = createRendererRegistry();
  for (const componentType of SCREEN_COMPONENT_TYPES) {
    registry.register(componentType, { name: componentType });
  }
  return registry;
}

function createController(input: {
  readonly fetchImpl: typeof fetch;
  readonly registry: Pick<RendererRegistry, "resolveDocument" | "isRegistered">;
}) {
  const api = createApi(input.fetchImpl);
  const operationIds = createOperationIdLifecycle();
  const form = createLanguageProfileForm();
  return createOnboardingController({
    resolve: createScreenResolveClient(api),
    submit: createSubmitProfileMutation(api, operationIds),
    operationIds,
    form,
    registry: input.registry,
  });
}

function mountView(
  fetchImpl: typeof fetch,
  controller: ReturnType<typeof createOnboardingController>,
) {
  const attachTo = document.createElement("div");
  document.body.append(attachTo);
  return mount(OnboardingView, {
    attachTo,
    props: { controller, fetch: fetchImpl, origin: APPLICATION_ORIGIN },
  });
}

async function waitForPhase(
  wrapper: ReturnType<typeof mount>,
  phase: string,
): Promise<void> {
  await vi.waitFor(() => {
    expect(wrapper.get(".onboarding-view").attributes("data-phase")).toBe(phase);
  });
}

function mutationRequested(
  fetchImpl: ReturnType<typeof vi.fn<typeof fetch>>,
): boolean {
  return fetchImpl.mock.calls.some((call) => {
    const input = call[0];
    return (
      input instanceof URL && input.pathname === LANGUAGE_PROFILE_MUTATIONS_PATH
    );
  });
}

describe("oversized ScreenDocument contract (T223, FR-SEC-002, FM-SCR-003)", () => {
  afterEach(() => {
    document.body.replaceChildren();
    vi.restoreAllMocks();
  });

  it("rejects an invalid oversized ScreenDocument before T034 schema parse (FR-SEC-002)", async () => {
    const body = oversizedForbiddenScreenDocumentBody();
    expect(utf8.encode(body).byteLength).toBeGreaterThan(MAX_SCREEN_DOCUMENT_BYTES);

    const parsedWire = JSON.parse(body) as unknown;
    expect(findForbiddenContent(parsedWire)).toBe(true);
    expect(parseScreenDocument(parsedWire).ok).toBe(false);

    const fetchImpl = vi.fn<typeof fetch>(async () => oversizedResponse(body));
    const result = await resolveScreenDocument(createApi(fetchImpl), {
      operationId: SAMPLE_OPERATION_ID,
    });

    expect(result).toEqual({
      ok: false,
      reason: "oversized_document",
      status: 200,
    });
    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result).not.toHaveProperty("document");
    }
  });

  it("invokes the fixed safe local fallback without executing the oversized payload (FM-SCR-003)", async () => {
    const body = oversizedForbiddenScreenDocumentBody();
    const fetchImpl = vi.fn<typeof fetch>(async () => oversizedResponse(body));
    const registry = stubRegistry();
    const resolveDocument = vi.spyOn(registry, "resolveDocument");
    const controller = createController({ fetchImpl, registry });
    const wrapper = mountView(fetchImpl, controller);

    await waitForPhase(wrapper, "compatibility_fallback");
    await flushPromises();

    const snapshot = controller.getSnapshot();
    expect(snapshot.phase).toBe("compatibility_fallback");
    expect(snapshot.diagnosticRequired).toBe(true);
    expect(snapshot.document).toBeUndefined();
    expect(snapshot.renderPlan).toBeUndefined();
    expect(snapshot.failure).toMatchObject({
      reason: "oversized_document",
      status: 200,
    });
    expect(snapshot.resolved).toMatchObject({
      ok: false,
      reason: "oversized_document",
    });
    expect(resolveDocument).not.toHaveBeenCalled();

    expect(wrapper.get(".onboarding-view__status").text()).toBe(
      "This screen cannot be shown safely.",
    );
    expect(
      wrapper.get(".onboarding-view__status").attributes("data-fallback-reason"),
    ).toBe("oversized_document");
    expect(
      wrapper.get(".onboarding-view__safe-fallback").attributes("data-fallback-kind"),
    ).toBe("safe_local_fallback");
    expect(wrapper.find(".onboarding-view__document").exists()).toBe(false);
    expect(wrapper.find("script").exists()).toBe(false);
    expect(wrapper.html()).not.toMatch(/javascript:/i);
    expect(wrapper.html()).not.toMatch(/alert\(1\)/);

    const dispatched = await controller.dispatchAction({
      actionType: "run_command",
      href: "javascript:alert(1)",
      script: "alert(1)",
    });
    expect(dispatched).toMatchObject({
      kind: "rejected",
      reason: "forbidden",
      emitDiagnostic: true,
    });
    expect(controller.getSnapshot().phase).toBe("compatibility_fallback");
    expect(resolveDocument).not.toHaveBeenCalled();
    expect(mutationRequested(fetchImpl)).toBe(false);

    await wrapper
      .get('[data-action="continue-safe-local-fallback"]')
      .trigger("click");
    await flushPromises();

    expect(controller.getSnapshot().safeFallbackContinued).toBe(true);
    expect(
      wrapper.get(".onboarding-view__safe-fallback").attributes(
        "data-fallback-continued",
      ),
    ).toBe("true");
    expect(
      wrapper.find("[data-fallback-screen='limited_local']").exists(),
    ).toBe(true);
    expect(mutationRequested(fetchImpl)).toBe(false);
    expect(resolveDocument).not.toHaveBeenCalled();
    wrapper.unmount();
  });
});
