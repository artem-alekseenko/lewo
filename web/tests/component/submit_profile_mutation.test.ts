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
import {
  createSubmitProfileMutation,
  submitProfileMutation,
} from "@/features/onboarding/application/submit_profile_mutation";

const APPLICATION_ORIGIN = "https://app.example.test";
const DOCUMENT_OPERATION_ID = "00000000-0000-4000-8000-000000000003";
const OTHER_OPERATION_ID = "550e8400-e29b-41d4-a716-446655440000";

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

function entropyFor(id: string): OperationIdEntropy {
  return { randomUUID: () => id };
}

function firstSaveForm() {
  const form = createLanguageProfileForm();
  expect(
    form.applyCompactSelection({
      nativeOptionId: "en",
      learningOptionId: "es",
      targetOptionIds: ["de"],
    }),
  ).toBe(true);
  return form;
}

function guidedDocument(): Record<string, unknown> {
  return readFixture(
    "screen-document/guided-without-assignment-no-timing-anchor.json",
  ) as Record<string, unknown>;
}

describe("submitProfileMutation", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("creates LanguageSet version 1 on first valid save using the pre-resolve OperationId (FR-OFF-002, FR-LS-002, AC-US1-003)", async () => {
    const document = guidedDocument();
    const accepted = readFixture("mutations/accepted.json");
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      const url = input instanceof URL ? input : new URL(String(input));
      if (url.pathname === SCREEN_RESOLVE_PATH) {
        return jsonResponse(document);
      }
      return jsonResponse(accepted);
    });
    const api = createApi(fetchImpl);
    const operationIds = createOperationIdLifecycle({
      entropy: entropyFor(DOCUMENT_OPERATION_ID),
    });
    const created = operationIds.createBeforeDocumentResolve();
    const resolve = createScreenResolveClient(api);
    const resolved = await resolve.resolve({ operationId: created });
    const submit = createSubmitProfileMutation(api, operationIds);

    const result = await submit.submit({
      form: firstSaveForm().snapshot(),
      resolved,
    });

    expect(result).toMatchObject({
      ok: true,
      kind: "accepted",
    });
    if (result.ok && result.kind === "accepted") {
      expect(result.result.createdFirstLanguageSet).toBe(true);
      expect(result.result.profile).toMatchObject({ version: 1 });
    }
    expect(fetchImpl).toHaveBeenCalledTimes(2);
    expect(requestUrlAt(fetchImpl, 0).pathname).toBe(SCREEN_RESOLVE_PATH);
    expect(requestUrlAt(fetchImpl, 1).pathname).toBe(
      LANGUAGE_PROFILE_MUTATIONS_PATH,
    );
    const mutationInit = fetchInitAt(fetchImpl, 1);
    expect(mutationInit.method).toBe("POST");
    const headers = new Headers(mutationInit.headers);
    expect(headers.get("Authorization")).toBe(`Bearer ${FAKE_AUTH_TOKEN}`);
    const parsedBody = JSON.parse(String(mutationInit.body)) as Record<
      string,
      unknown
    >;
    expect(parseProfileMutationRequest(parsedBody).ok).toBe(true);
    expect(parsedBody.operationId).toBe(DOCUMENT_OPERATION_ID);
    expect(parsedBody.operationId).toBe(created);
    expect(parsedBody).not.toHaveProperty("observedVersion");
    expect(parsedBody).not.toHaveProperty("productUserId");
    expect(parsedBody).not.toHaveProperty("accountBindingId");
    expect(parsedBody.nativeLanguageOptionId).toBe("en");
    expect(parsedBody.learningLanguageOptionId).toBe("es");
    expect(parsedBody.targetLanguageOptionIds).toEqual(["de"]);
    expect(operationIds.current()).toBe(created);
  });

  it("reuses the same OperationId on exact retry and does not mint a new one (FR-OFF-002)", async () => {
    const document = guidedDocument();
    const unchanged = readFixture("mutations/unchanged.json");
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(unchanged));
    const api = createApi(fetchImpl);
    const operationIds = createOperationIdLifecycle({
      entropy: entropyFor(DOCUMENT_OPERATION_ID),
    });
    operationIds.createBeforeDocumentResolve();
    const submit = createSubmitProfileMutation(api, operationIds);
    const form = firstSaveForm().snapshot();
    const resolved = { ok: true as const, document };

    const first = await submit.submit({ form, resolved });
    const second = await submit.submit({ form, resolved });

    expect(first).toMatchObject({ ok: true, kind: "unchanged" });
    expect(second).toMatchObject({ ok: true, kind: "unchanged" });
    expect(fetchImpl).toHaveBeenCalledTimes(2);
    const firstBody = JSON.parse(String(fetchInitAt(fetchImpl, 0).body));
    const secondBody = JSON.parse(String(fetchInitAt(fetchImpl, 1).body));
    expect(firstBody.operationId).toBe(DOCUMENT_OPERATION_ID);
    expect(secondBody.operationId).toBe(DOCUMENT_OPERATION_ID);
    expect(operationIds.current()).toBe(DOCUMENT_OPERATION_ID);
  });

  it("includes observedVersion when the form already has an active LanguageSet", async () => {
    const document = guidedDocument();
    const accepted = readFixture("mutations/accepted.json");
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(accepted));
    const api = createApi(fetchImpl);
    const operationIds = createOperationIdLifecycle({
      entropy: entropyFor(DOCUMENT_OPERATION_ID),
    });
    operationIds.createBeforeDocumentResolve();
    const form = createLanguageProfileForm({
      nativeLanguageOptionId: "en",
      learningLanguageOptionId: "es",
      targetLanguageOptionIds: ["de"],
      observedVersion: 1,
    });

    const result = await createSubmitProfileMutation(api, operationIds).submit({
      form: form.snapshot(),
      resolved: { ok: true, document },
    });

    expect(result.ok).toBe(true);
    const parsedBody = JSON.parse(String(fetchInitAt(fetchImpl, 0).body)) as Record<
      string,
      unknown
    >;
    expect(parsedBody.observedVersion).toBe(1);
  });

  it("rejects local validation failures before fetch (FM-LS / FR-LS-007)", async () => {
    const mutateLanguageProfile = vi.fn(async () => {
      throw new Error("mutateLanguageProfile must not run");
    });
    const operationIds = createOperationIdLifecycle({
      entropy: entropyFor(DOCUMENT_OPERATION_ID),
    });
    operationIds.createBeforeDocumentResolve();
    const form = createLanguageProfileForm();

    const result = await submitProfileMutation({
      operationIds,
      profile: { mutateLanguageProfile },
      form: form.snapshot(),
      resolved: { ok: true, document: guidedDocument() },
    });

    expect(result).toMatchObject({
      ok: false,
      kind: "local_validation",
    });
    if (!result.ok && result.kind === "local_validation") {
      expect(result.issues.map((issue) => issue.code)).toEqual(
        expect.arrayContaining([
          "native_language_required",
          "learning_language_required",
          "target_language_required",
        ]),
      );
    }
    expect(mutateLanguageProfile).not.toHaveBeenCalled();
  });

  it("fails closed when OperationId was never created before resolve", async () => {
    const mutateLanguageProfile = vi.fn(async () => {
      throw new Error("mutateLanguageProfile must not run");
    });
    const operationIds = createOperationIdLifecycle({
      entropy: entropyFor(DOCUMENT_OPERATION_ID),
    });

    const result = await submitProfileMutation({
      operationIds,
      profile: { mutateLanguageProfile },
      form: firstSaveForm().snapshot(),
      resolved: { ok: true, document: guidedDocument() },
    });

    expect(result).toEqual({ ok: false, kind: "operation_id_not_created" });
    expect(mutateLanguageProfile).not.toHaveBeenCalled();
  });

  it("fails closed when the resolved document OperationId does not match the lifecycle", async () => {
    const mutateLanguageProfile = vi.fn(async () => {
      throw new Error("mutateLanguageProfile must not run");
    });
    const operationIds = createOperationIdLifecycle({
      entropy: entropyFor(OTHER_OPERATION_ID),
    });
    operationIds.createBeforeDocumentResolve();

    const result = await submitProfileMutation({
      operationIds,
      profile: { mutateLanguageProfile },
      form: firstSaveForm().snapshot(),
      resolved: { ok: true, document: guidedDocument() },
    });

    expect(result).toEqual({ ok: false, kind: "operation_id_mismatch" });
    expect(mutateLanguageProfile).not.toHaveBeenCalled();
  });

  it("does not mutate when screen resolve failed", async () => {
    const mutateLanguageProfile = vi.fn(async () => {
      throw new Error("mutateLanguageProfile must not run");
    });
    const operationIds = createOperationIdLifecycle({
      entropy: entropyFor(DOCUMENT_OPERATION_ID),
    });
    operationIds.createBeforeDocumentResolve();

    const result = await submitProfileMutation({
      operationIds,
      profile: { mutateLanguageProfile },
      form: firstSaveForm().snapshot(),
      resolved: {
        ok: false,
        reason: "screen_compatibility_unavailable",
        status: 406,
      },
    });

    expect(result).toEqual({
      ok: false,
      kind: "screen_resolve_failed",
      reason: "screen_compatibility_unavailable",
      status: 406,
    });
    expect(mutateLanguageProfile).not.toHaveBeenCalled();
  });

  it("maps language_set_version_conflict without merging (FR-OFF-005)", async () => {
    const document = guidedDocument();
    const errorBody = readFixture(
      "mutations/errors/language-set-version-conflict.json",
    );
    const fetchImpl = vi.fn<typeof fetch>(async () =>
      jsonResponse(errorBody, 409),
    );
    const api = createApi(fetchImpl);
    const operationIds = createOperationIdLifecycle({
      entropy: entropyFor(DOCUMENT_OPERATION_ID),
    });
    operationIds.createBeforeDocumentResolve();

    const result = await createSubmitProfileMutation(api, operationIds).submit({
      form: firstSaveForm().snapshot(),
      resolved: { ok: true, document },
    });

    expect(result).toMatchObject({
      ok: false,
      kind: "language_set_version_conflict",
      merge: "forbidden",
      profileChanged: false,
    });
  });

  it("fails closed when the token provider has no valid token", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const api = new AuthenticatedApiClient({
      auth: new FakeAuthTokenProvider({ kind: "absent" }),
      fetch: fetchImpl,
      origin: APPLICATION_ORIGIN,
    });
    const operationIds = createOperationIdLifecycle({
      entropy: entropyFor(DOCUMENT_OPERATION_ID),
    });
    operationIds.createBeforeDocumentResolve();

    const error = await createSubmitProfileMutation(api, operationIds)
      .submit({
        form: firstSaveForm().snapshot(),
        resolved: { ok: true, document: guidedDocument() },
      })
      .catch((caught: unknown) => caught);

    expect(error).toBeInstanceOf(AuthTokenProviderError);
    if (error instanceof AuthTokenProviderError) {
      expect(error.code).toBe("authentication_required");
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("does not import Vue, a router, a global store, or AJV in the application module", () => {
    const source = readFileSync(
      "src/features/onboarding/application/submit_profile_mutation.ts",
      "utf8",
    );
    expect(source).not.toMatch(/vue-router|pinia|vuex|redux/i);
    expect(source).not.toMatch(/\bfrom\s+["']vue["']/);
    expect(source).not.toMatch(/\bfrom\s+["']ajv["']/);
    expect(source).not.toMatch(/createBeforeDocumentResolve|beginNewLogicalMutation/);
    expect(source).toMatch(/FR-OFF-002/);
    expect(source).toMatch(/FR-LS-002/);
    expect(source).toMatch(/validateLanguageProfileDraft/);
    expect(source).toMatch(/mapMutationResult/);
    expect(source).toMatch(/createProfileApiClient/);
    expect(source).toMatch(/resolve_screen/);
  });
});
