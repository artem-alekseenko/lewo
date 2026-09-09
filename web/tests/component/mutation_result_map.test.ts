import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { mapMutationResult } from "@/features/onboarding/application/mutation_result_map";
import type { MutateLanguageProfileResult } from "@/features/onboarding/infrastructure/profile_api";
import {
  parseApiError,
  parseProfileMutationResult,
} from "@/shared/contracts/validate";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function readFixture(relativePath: string): Record<string, unknown> {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8")) as Record<
    string,
    unknown
  >;
}

function success(
  fixturePath: string,
): Extract<MutateLanguageProfileResult, { ok: true }> {
  const value = readFixture(fixturePath);
  const parsed = parseProfileMutationResult(value);
  expect(parsed.ok).toBe(true);
  if (!parsed.ok) {
    throw new Error(`expected valid ProfileMutationResult: ${fixturePath}`);
  }
  return { ok: true, result: parsed.value };
}

function apiError(
  fixturePath: string,
  status: number,
): Extract<MutateLanguageProfileResult, { ok: false }> {
  const value = readFixture(fixturePath);
  const parsed = parseApiError(value);
  expect(parsed.ok).toBe(true);
  if (!parsed.ok) {
    throw new Error(`expected valid ApiError: ${fixturePath}`);
  }
  return { ok: false, reason: "api_error", status, error: parsed.value };
}

describe("mapMutationResult", () => {
  it("maps a contract-accepted result to application accepted", () => {
    const mapped = mapMutationResult(success("mutations/accepted.json"));

    expect(mapped).toEqual({
      ok: true,
      kind: "accepted",
      result: readFixture("mutations/accepted.json"),
    });
  });

  it("maps exact-payload replay to unchanged, not operation_identifier_reused", () => {
    const mapped = mapMutationResult(success("mutations/unchanged.json"));

    expect(mapped.ok).toBe(true);
    if (mapped.ok) {
      expect(mapped.kind).toBe("unchanged");
      expect(mapped.result.kind).toBe("unchanged");
      expect(mapped.result.changed).toBe(false);
    }
  });

  it("maps changed-payload reuse to operation_identifier_reused without profile change (FR-OFF-003)", () => {
    const mapped = mapMutationResult(
      apiError("mutations/errors/operation-identifier-reused.json", 409),
    );

    expect(mapped.ok).toBe(false);
    if (!mapped.ok) {
      expect(mapped.kind).toBe("operation_identifier_reused");
      expect(mapped).toMatchObject({
        kind: "operation_identifier_reused",
        code: "operation_identifier_reused",
        profileChanged: false,
        status: 409,
        messageId: "error.operation_identifier_reused",
        correlationId: "00000000-0000-4000-8000-000000000001",
        context: { operationId: "00000000-0000-4000-8000-000000000003" },
      });
    }
  });

  it("maps a stale observed version to language_set_version_conflict with merge forbidden (FR-OFF-005)", () => {
    const mapped = mapMutationResult(
      apiError("mutations/errors/language-set-version-conflict.json", 409),
    );

    expect(mapped).toEqual({
      ok: false,
      kind: "language_set_version_conflict",
      code: "language_set_version_conflict",
      profileChanged: false,
      merge: "forbidden",
      observedVersion: 1,
      currentVersion: 2,
      status: 409,
      messageId: "error.language_set_version_conflict",
      correlationId: "00000000-0000-4000-8000-000000000001",
      context: {
        observedVersion: 1,
        currentVersion: 2,
      },
    });
  });

  it("maps operation_expired without treating it as replay or a new LanguageSet (FR-OFF-003)", () => {
    const mapped = mapMutationResult(
      apiError("mutations/errors/operation-expired.json", 410),
    );

    expect(mapped.ok).toBe(false);
    if (!mapped.ok && mapped.kind === "operation_expired") {
      expect(mapped.profileChanged).toBe(false);
      expect(mapped.replayed).toBe(false);
      expect(mapped.status).toBe(410);
      expect(mapped.context).toEqual({
        operationId: "00000000-0000-4000-8000-000000000003",
        retryable: false,
      });
    } else {
      expect.unreachable("expected operation_expired mapping");
    }
  });

  it("maps ProfileValidationApiError codes as validation failures", () => {
    const mapped = mapMutationResult(
      apiError("mutations/errors/native-language-required.json", 422),
    );

    expect(mapped).toEqual({
      ok: false,
      kind: "validation",
      code: "native_language_required",
      status: 422,
      messageId: "error.native_language_required",
      correlationId: "00000000-0000-4000-8000-000000000001",
    });
  });

  it("maps account_access_unavailable without inventing identity fields (RV-SEC-012)", () => {
    const mapped = mapMutationResult(
      apiError("errors/account-access-unavailable-mutate-language-profile.json", 409),
    );

    expect(mapped.ok).toBe(false);
    if (!mapped.ok) {
      expect(mapped.kind).toBe("api_error");
      expect(mapped).toMatchObject({
        kind: "api_error",
        code: "account_access_unavailable",
        status: 409,
        context: { retryable: false },
      });
      expect(JSON.stringify(mapped)).not.toMatch(/issuer|subject|productUserId/i);
    }
  });

  it("maps remaining typed ApiError codes without dropping the wire code", () => {
    const mapped = mapMutationResult(apiError("errors/token-expired.json", 401));

    expect(mapped).toEqual({
      ok: false,
      kind: "api_error",
      code: "token_expired",
      status: 401,
      messageId: "error.token_expired",
      correlationId: "00000000-0000-4000-8000-000000000011",
    });
  });

  it("preserves client-side invalid_request as client_failure", () => {
    const mapped = mapMutationResult({
      ok: false,
      reason: "invalid_request",
      issues: [{ path: "", message: "ProfileMutationRequest must not carry ProductUserId or AccountBindingId" }],
    });

    expect(mapped).toEqual({
      ok: false,
      kind: "client_failure",
      reason: "invalid_request",
      issues: [
        {
          path: "",
          message:
            "ProfileMutationRequest must not carry ProductUserId or AccountBindingId",
        },
      ],
    });
  });

  it("fails closed when a 200 result is not accepted or unchanged", () => {
    const mapped = mapMutationResult({
      ok: true,
      result: { kind: "accepted", changed: false },
    });

    expect(mapped).toEqual({
      ok: false,
      kind: "client_failure",
      reason: "invalid_result",
    });
  });

  it("fails closed when api_error is missing a typed envelope", () => {
    const mapped = mapMutationResult({
      ok: false,
      reason: "api_error",
      status: 409,
    });

    expect(mapped).toEqual({
      ok: false,
      kind: "client_failure",
      reason: "invalid_error",
      status: 409,
    });
  });

  it("strips non-allowlisted error context keys (RV-SEC-012)", () => {
    const mapped = mapMutationResult({
      ok: false,
      reason: "api_error",
      status: 409,
      error: {
        code: "language_set_version_conflict",
        messageId: "error.language_set_version_conflict",
        correlationId: "00000000-0000-4000-8000-000000000001",
        context: {
          observedVersion: 1,
          currentVersion: 2,
          issuer: "https://example.invalid",
          subject: "external-subject",
          productUserId: "00000000-0000-4000-8000-000000000099",
        },
      },
    });

    expect(mapped.ok).toBe(false);
    if (!mapped.ok && mapped.kind === "language_set_version_conflict") {
      expect(mapped.context).toEqual({
        observedVersion: 1,
        currentVersion: 2,
      });
      expect(mapped).not.toHaveProperty("issuer");
      expect(JSON.stringify(mapped)).not.toMatch(
        /issuer|external-subject|productUserId/i,
      );
    } else {
      expect.unreachable("expected language_set_version_conflict mapping");
    }
  });
});
