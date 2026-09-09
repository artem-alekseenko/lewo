/**
 * Mutation result/error mapping (T210).
 *
 * Maps a T209 `MutateLanguageProfileResult` (wire `accepted` / `unchanged` or a
 * typed `ApiError`) onto application outcomes. Submit orchestration remains T211.
 * This module does not call HTTP, mint OperationIds, merge LanguageSets, or
 * import Vue, a router, or a global state library.
 *
 * FR-OFF-003: before expiry, a changed canonical payload is
 * `operation_identifier_reused` (not `unchanged`). At or after expiry every use
 * is `operation_expired` and MUST NOT be treated as create, change, or replay.
 * FR-OFF-005: `language_set_version_conflict` MUST NOT silently merge or use
 * last-write-wins. RV-SEC-012: mapped context is allowlisted TypeSpec
 * `ApiErrorContext` fields only.
 */

import {
  LANGUAGE_PROFILE_VALIDATION_ISSUE_CODES,
  type LanguageProfileValidationIssueCode,
} from "../domain/language_profile_validation";
import type {
  MutateLanguageProfileResult,
  ProfileApiFailureReason,
  ProfileMutationResult,
} from "../infrastructure/profile_api";
import type { ContractIssue } from "@/shared/contracts/types";

/** TypeSpec `ApiErrorContext` keys that MAY appear on a mapped error. */
const MAPPED_ERROR_CONTEXT_KEYS = [
  "field",
  "maxAllowed",
  "observedVersion",
  "currentVersion",
  "operationId",
  "eventId",
  "retryable",
] as const;

type MappedErrorContextKey = (typeof MAPPED_ERROR_CONTEXT_KEYS)[number];

export type MappedApiErrorContext = {
  readonly field?: string;
  readonly maxAllowed?: number;
  readonly observedVersion?: number;
  readonly currentVersion?: number;
  readonly operationId?: string;
  readonly eventId?: string;
  readonly retryable?: boolean;
};

type MappedErrorEnvelope = {
  readonly status?: number;
  readonly messageId?: string;
  readonly correlationId?: string;
  readonly context?: MappedApiErrorContext;
};

export type MappedMutationAccepted = {
  readonly ok: true;
  readonly kind: "accepted";
  readonly result: ProfileMutationResult;
};

export type MappedMutationUnchanged = {
  readonly ok: true;
  readonly kind: "unchanged";
  readonly result: ProfileMutationResult;
};

export type MappedOperationIdentifierReused = MappedErrorEnvelope & {
  readonly ok: false;
  readonly kind: "operation_identifier_reused";
  readonly code: "operation_identifier_reused";
  readonly profileChanged: false;
};

export type MappedLanguageSetVersionConflict = MappedErrorEnvelope & {
  readonly ok: false;
  readonly kind: "language_set_version_conflict";
  readonly code: "language_set_version_conflict";
  readonly profileChanged: false;
  readonly merge: "forbidden";
  readonly observedVersion?: number;
  readonly currentVersion?: number;
};

export type MappedOperationExpired = MappedErrorEnvelope & {
  readonly ok: false;
  readonly kind: "operation_expired";
  readonly code: "operation_expired";
  readonly profileChanged: false;
  readonly replayed: false;
};

export type MappedValidationError = MappedErrorEnvelope & {
  readonly ok: false;
  readonly kind: "validation";
  readonly code: LanguageProfileValidationIssueCode;
};

export type MappedTypedApiError = MappedErrorEnvelope & {
  readonly ok: false;
  readonly kind: "api_error";
  readonly code: string;
};

export type MappedClientFailure = {
  readonly ok: false;
  readonly kind: "client_failure";
  readonly reason: ProfileApiFailureReason;
  readonly status?: number;
  readonly issues?: readonly ContractIssue[];
};

export type MappedMutationResult =
  | MappedMutationAccepted
  | MappedMutationUnchanged
  | MappedOperationIdentifierReused
  | MappedLanguageSetVersionConflict
  | MappedOperationExpired
  | MappedValidationError
  | MappedTypedApiError
  | MappedClientFailure;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function readNonEmptyString(value: unknown): string | undefined {
  return typeof value === "string" && value.length > 0 ? value : undefined;
}

function readUint32(value: unknown): number | undefined {
  return typeof value === "number" &&
    Number.isInteger(value) &&
    value >= 0 &&
    value <= 4294967295
    ? value
    : undefined;
}

function readBoolean(value: unknown): boolean | undefined {
  return typeof value === "boolean" ? value : undefined;
}

function mapContext(value: unknown): MappedApiErrorContext | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  const mapped: {
    -readonly [Key in MappedErrorContextKey]?: MappedApiErrorContext[Key];
  } = {};
  const field = readNonEmptyString(value.field);
  if (field !== undefined) {
    mapped.field = field;
  }
  const maxAllowed = readUint32(value.maxAllowed);
  if (maxAllowed !== undefined) {
    mapped.maxAllowed = maxAllowed;
  }
  const observedVersion = readUint32(value.observedVersion);
  if (observedVersion !== undefined) {
    mapped.observedVersion = observedVersion;
  }
  const currentVersion = readUint32(value.currentVersion);
  if (currentVersion !== undefined) {
    mapped.currentVersion = currentVersion;
  }
  const operationId = readNonEmptyString(value.operationId);
  if (operationId !== undefined) {
    mapped.operationId = operationId;
  }
  const eventId = readNonEmptyString(value.eventId);
  if (eventId !== undefined) {
    mapped.eventId = eventId;
  }
  const retryable = readBoolean(value.retryable);
  if (retryable !== undefined) {
    mapped.retryable = retryable;
  }
  return Object.keys(mapped).length === 0 ? undefined : mapped;
}

function envelope(
  error: Record<string, unknown>,
  status: number | undefined,
): MappedErrorEnvelope {
  const mapped: {
    -readonly [Key in keyof MappedErrorEnvelope]?: MappedErrorEnvelope[Key];
  } = {};
  if (status !== undefined) {
    mapped.status = status;
  }
  const messageId = readNonEmptyString(error.messageId);
  if (messageId !== undefined) {
    mapped.messageId = messageId;
  }
  const correlationId = readNonEmptyString(error.correlationId);
  if (correlationId !== undefined) {
    mapped.correlationId = correlationId;
  }
  const context = mapContext(error.context);
  if (context !== undefined) {
    mapped.context = context;
  }
  return mapped;
}

function isValidationCode(
  code: string,
): code is LanguageProfileValidationIssueCode {
  return (LANGUAGE_PROFILE_VALIDATION_ISSUE_CODES as readonly string[]).includes(
    code,
  );
}

function clientFailure(
  reason: ProfileApiFailureReason,
  extras: Omit<MappedClientFailure, "ok" | "kind" | "reason"> = {},
): MappedClientFailure {
  return { ok: false, kind: "client_failure", reason, ...extras };
}

function mapTypedApiError(
  error: Record<string, unknown>,
  status: number | undefined,
): Exclude<MappedMutationResult, MappedMutationAccepted | MappedMutationUnchanged> {
  const code = readNonEmptyString(error.code);
  if (code === undefined) {
    return clientFailure("invalid_error", status === undefined ? {} : { status });
  }
  const fields = envelope(error, status);

  if (code === "operation_identifier_reused") {
    return {
      ok: false,
      kind: "operation_identifier_reused",
      code,
      profileChanged: false,
      ...fields,
    };
  }
  if (code === "language_set_version_conflict") {
    return {
      ok: false,
      kind: "language_set_version_conflict",
      code,
      profileChanged: false,
      merge: "forbidden",
      ...(fields.context?.observedVersion !== undefined
        ? { observedVersion: fields.context.observedVersion }
        : {}),
      ...(fields.context?.currentVersion !== undefined
        ? { currentVersion: fields.context.currentVersion }
        : {}),
      ...fields,
    };
  }
  if (code === "operation_expired") {
    return {
      ok: false,
      kind: "operation_expired",
      code,
      profileChanged: false,
      replayed: false,
      ...fields,
    };
  }
  if (isValidationCode(code)) {
    return {
      ok: false,
      kind: "validation",
      code,
      ...fields,
    };
  }
  return {
    ok: false,
    kind: "api_error",
    code,
    ...fields,
  };
}

/**
 * Map a T209 mutate result to an application outcome.
 *
 * `unchanged` is exact-payload replay (FR-OFF-002) and is success.
 * `operation_identifier_reused` is changed-payload reuse (FR-OFF-003).
 * `language_set_version_conflict` never yields a merged `accepted` result.
 */
export function mapMutationResult(
  input: MutateLanguageProfileResult,
): MappedMutationResult {
  if (input.ok) {
    const kind = input.result.kind;
    const changed = input.result.changed;
    if (kind === "accepted" && changed === true) {
      return { ok: true, kind: "accepted", result: input.result };
    }
    if (kind === "unchanged" && changed === false) {
      return { ok: true, kind: "unchanged", result: input.result };
    }
    return clientFailure("invalid_result");
  }

  if (input.reason !== "api_error") {
    return clientFailure(input.reason, {
      ...(input.status !== undefined ? { status: input.status } : {}),
      ...(input.issues !== undefined ? { issues: input.issues } : {}),
    });
  }

  if (!isRecord(input.error)) {
    return clientFailure(
      "invalid_error",
      input.status === undefined ? {} : { status: input.status },
    );
  }

  return mapTypedApiError(input.error, input.status);
}
