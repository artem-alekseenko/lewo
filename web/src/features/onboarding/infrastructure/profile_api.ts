/**
 * Profile API client (T209).
 *
 * TypeSpec `getLanguageProfile` / `mutateLanguageProfile`:
 * GET  `/api/v1/language-profile`
 * POST `/api/v1/language-profile/mutations`
 *
 * FR-AUTH-010: ownership is derived from the authenticated ProductUser. This
 * client sends no ProductUserId and no owner query. ADR-0007: ProfileMutationRequest
 * does not carry accountBindingId; the bearer on AuthenticatedApiClient is the
 * only client-supplied trust material.
 *
 * FR-SEC-002: mutation request bodies MUST be at most 64 KiB before fetch.
 *
 * Application-level accepted/unchanged/error mapping is T210
 * (`application/mutation_result_map.ts`). Submit orchestration remains T211.
 * This module does not import Vue, a router, or a global state library.
 */

import type { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import type {
  ContractIssue,
  LanguageProfileView,
  ProfileMutationRequest,
  ProfileMutationResult,
} from "@/shared/contracts/types";
import {
  parseApiError,
  parseLanguageProfileView,
  parseProfileMutationRequest,
  parseProfileMutationResult,
} from "@/shared/contracts/validate";

/** TypeSpec `getLanguageProfile` path (ADR-0003 `/api/v1`). */
export const LANGUAGE_PROFILE_PATH = "/api/v1/language-profile";

/** TypeSpec `mutateLanguageProfile` path (ADR-0003 `/api/v1`). */
export const LANGUAGE_PROFILE_MUTATIONS_PATH = "/api/v1/language-profile/mutations";

/** FR-SEC-002: profile mutation bodies MUST be at most 64 KiB. */
export const MAX_PROFILE_MUTATION_REQUEST_BYTES = 64 * 1024;

/**
 * Client bound for LanguageProfileView and ProfileMutationResult bodies.
 * Same family as the FR-SEC-002 mutation-body ceiling.
 */
export const MAX_PROFILE_RESPONSE_BYTES = 64 * 1024;

const encoder = new TextEncoder();

export const PROFILE_API_FAILURE_REASONS = [
  "invalid_request",
  "oversized_request",
  "oversized_response",
  "invalid_profile",
  "invalid_result",
  "invalid_error",
  "api_error",
] as const;

export type ProfileApiFailureReason = (typeof PROFILE_API_FAILURE_REASONS)[number];

type ProfileApiFailure = {
  readonly ok: false;
  readonly reason: ProfileApiFailureReason;
  readonly status?: number;
  readonly error?: Record<string, unknown>;
  readonly issues?: readonly ContractIssue[];
};

export type GetLanguageProfileResult =
  | { readonly ok: true; readonly profile: LanguageProfileView }
  | ProfileApiFailure;

export type MutateLanguageProfileResult =
  | { readonly ok: true; readonly result: ProfileMutationResult }
  | ProfileApiFailure;

const OWNERSHIP_REQUEST_KEYS = ["productUserId", "accountBindingId"] as const;

function rejected(
  reason: ProfileApiFailureReason,
  extras: Omit<ProfileApiFailure, "ok" | "reason"> = {},
): ProfileApiFailure {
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

async function readBoundedBody(
  response: Response,
): Promise<
  | { kind: "ok"; value: unknown }
  | { kind: "oversized" }
  | { kind: "invalid_json" }
> {
  const buffer = await response.arrayBuffer();
  if (buffer.byteLength > MAX_PROFILE_RESPONSE_BYTES) {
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
): ProfileApiFailure {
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

function requestHasOwnershipFields(value: unknown): boolean {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return false;
  }
  const record = value as Record<string, unknown>;
  return OWNERSHIP_REQUEST_KEYS.some((key) =>
    Object.prototype.hasOwnProperty.call(record, key),
  );
}

function validatedMutationBody(
  request: unknown,
):
  | { ok: true; json: string }
  | { ok: false; failure: ProfileApiFailure } {
  if (requestHasOwnershipFields(request)) {
    return {
      ok: false,
      failure: rejected("invalid_request", {
        issues: [
          {
            path: "",
            message:
              "ProfileMutationRequest must not carry ProductUserId or AccountBindingId",
          },
        ],
      }),
    };
  }

  const serialized = serializeJson(request);
  if (serialized === undefined) {
    return { ok: false, failure: rejected("invalid_request") };
  }
  if (utf8ByteLength(serialized) > MAX_PROFILE_MUTATION_REQUEST_BYTES) {
    return { ok: false, failure: rejected("oversized_request") };
  }

  const parsed = parseProfileMutationRequest(request);
  if (!parsed.ok) {
    return {
      ok: false,
      failure: rejected("invalid_request", { issues: parsed.issues }),
    };
  }

  const json = serializeJson(parsed.value);
  if (json === undefined) {
    return { ok: false, failure: rejected("invalid_request") };
  }
  if (utf8ByteLength(json) > MAX_PROFILE_MUTATION_REQUEST_BYTES) {
    return { ok: false, failure: rejected("oversized_request") };
  }
  return { ok: true, json };
}

/**
 * GET the authenticated owner's LanguageProfileView.
 * Auth/transport failures from AuthenticatedApiClient propagate fail-closed.
 */
export async function getLanguageProfile(
  api: AuthenticatedApiClient,
): Promise<GetLanguageProfileResult> {
  const response = await api.request(LANGUAGE_PROFILE_PATH, {
    method: "GET",
    headers: {
      Accept: "application/json",
    },
  });

  const body = await readBoundedBody(response);
  if (response.status === 200) {
    if (body.kind === "oversized") {
      return rejected("oversized_response", { status: 200 });
    }
    if (body.kind !== "ok") {
      return rejected("invalid_profile", { status: 200 });
    }
    const parsed = parseLanguageProfileView(body.value);
    if (!parsed.ok) {
      return rejected("invalid_profile", {
        status: 200,
        issues: parsed.issues,
      });
    }
    return { ok: true, profile: parsed.value };
  }

  return mapErrorBody(response.status, body);
}

/**
 * POST a TypeSpec ProfileMutationRequest for the authenticated owner.
 * Auth/transport failures from AuthenticatedApiClient propagate fail-closed.
 */
export async function mutateLanguageProfile(
  api: AuthenticatedApiClient,
  request: unknown,
): Promise<MutateLanguageProfileResult> {
  const prepared = validatedMutationBody(request);
  if (!prepared.ok) {
    return prepared.failure;
  }

  const response = await api.request(LANGUAGE_PROFILE_MUTATIONS_PATH, {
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
    const parsed = parseProfileMutationResult(body.value);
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

export type ProfileApiClient = {
  getLanguageProfile(): Promise<GetLanguageProfileResult>;
  mutateLanguageProfile(request: unknown): Promise<MutateLanguageProfileResult>;
};

export function createProfileApiClient(
  api: AuthenticatedApiClient,
): ProfileApiClient {
  return {
    getLanguageProfile() {
      return getLanguageProfile(api);
    },
    mutateLanguageProfile(request) {
      return mutateLanguageProfile(api, request);
    },
  };
}

export type { LanguageProfileView, ProfileMutationRequest, ProfileMutationResult };
