/**
 * Profile submit orchestration (T211).
 *
 * Composes the provider-neutral AuthenticatedApiClient (T189), T207 OperationId
 * lifecycle, T208 screen-resolve result, T206 local LanguageSet validation, T209
 * profile mutation client, and T210 result/error mapping.
 *
 * FR-OFF-002: submit reuses the OperationId created before document resolve; it
 * MUST NOT mint a new ID. FR-LS-002 / AC-US1-003: a first valid save omits
 * `observedVersion` so the server can create active version `1`.
 * ADR-0007: the mutation body never carries AccountBindingId or ProductUserId.
 *
 * Controller states (T214), IndexedDB persistence (T225), and Vue composition
 * remain out of scope. This module does not import Vue, a router, or a global
 * state library.
 */

import {
  isOperationIdLifecycleError,
  type OperationId,
  type OperationIdLifecycle,
} from "./operation_id";
import {
  mapMutationResult,
  type MappedMutationResult,
} from "./mutation_result_map";
import type {
  ResolveScreenFailureReason,
  ResolveScreenResult,
} from "./resolve_screen";
import {
  createProfileApiClient,
  type ProfileApiClient,
} from "../infrastructure/profile_api";
import {
  LANGUAGE_PROFILE_FORM_ROLES,
  isLanguageOptionId,
  type LanguageProfileFormRole,
  type LanguageProfileFormSnapshot,
} from "../domain/language_profile_form";
import {
  validateLanguageProfileDraft,
  type LanguageProfileCatalogueOption,
  type LanguageProfileValidationIssue,
} from "../domain/language_profile_validation";
import type { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import type { ScreenDocument } from "@/shared/contracts/types";
import { parseScreenDocument } from "@/shared/contracts/validate";

export type SubmitLocalValidationFailure = {
  readonly ok: false;
  readonly kind: "local_validation";
  readonly issues: readonly LanguageProfileValidationIssue[];
};

export type SubmitScreenResolveFailure = {
  readonly ok: false;
  readonly kind: "screen_resolve_failed";
  readonly reason: ResolveScreenFailureReason;
  readonly status?: number;
};

export type SubmitOrchestrationFailure = {
  readonly ok: false;
  readonly kind:
    | "operation_id_not_created"
    | "operation_id_unavailable"
    | "operation_id_mismatch"
    | "invalid_screen_document"
    | "invalid_catalogue";
};

export type SubmitProfileMutationResult =
  | MappedMutationResult
  | SubmitLocalValidationFailure
  | SubmitScreenResolveFailure
  | SubmitOrchestrationFailure;

export type SubmitProfileMutationCommand = {
  readonly operationIds: OperationIdLifecycle;
  readonly profile: Pick<ProfileApiClient, "mutateLanguageProfile">;
  readonly form: LanguageProfileFormSnapshot;
  readonly resolved: ResolveScreenResult;
};

export type SubmitProfileMutation = {
  submit(
    input: Pick<SubmitProfileMutationCommand, "form" | "resolved">,
  ): Promise<SubmitProfileMutationResult>;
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

function readSupportedRoles(
  value: unknown,
): readonly LanguageProfileFormRole[] | undefined {
  if (!Array.isArray(value) || value.length < 1) {
    return undefined;
  }
  const roles: LanguageProfileFormRole[] = [];
  for (const item of value) {
    if (!isFormRole(item) || roles.includes(item)) {
      return undefined;
    }
    roles.push(item);
  }
  return roles;
}

function readCatalogueOption(
  value: unknown,
): LanguageProfileCatalogueOption | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  if (!isLanguageOptionId(value.optionId)) {
    return undefined;
  }
  const supportedRoles = readSupportedRoles(value.supportedRoles);
  if (supportedRoles === undefined) {
    return undefined;
  }
  if (
    value.supportStatus !== "supported" &&
    value.supportStatus !== "unsupported_for_new_selection"
  ) {
    return undefined;
  }
  if (typeof value.requiresExplicitScript !== "boolean") {
    return undefined;
  }
  return {
    optionId: value.optionId,
    supportedRoles,
    supportStatus: value.supportStatus,
    requiresExplicitScript: value.requiresExplicitScript,
  };
}

function catalogueFromDocument(
  document: ScreenDocument,
): LanguageProfileCatalogueOption[] | undefined {
  if (!isRecord(document.catalog)) {
    return undefined;
  }
  const languages = document.catalog.languages;
  if (!Array.isArray(languages) || languages.length < 1) {
    return undefined;
  }
  const options: LanguageProfileCatalogueOption[] = [];
  const seen = new Set<string>();
  for (const item of languages) {
    const option = readCatalogueOption(item);
    if (option === undefined || seen.has(option.optionId)) {
      continue;
    }
    seen.add(option.optionId);
    options.push(option);
  }
  return options.length === 0 ? undefined : options;
}

function readDocumentId(value: unknown): string | undefined {
  return typeof value === "string" && value.length > 0 ? value : undefined;
}

function requireOperationId(
  operationIds: OperationIdLifecycle,
): OperationId | SubmitOrchestrationFailure {
  try {
    return operationIds.requireForDocumentResolve();
  } catch (error) {
    if (isOperationIdLifecycleError(error)) {
      return { ok: false, kind: error.code };
    }
    return { ok: false, kind: "operation_id_unavailable" };
  }
}

function screenResolveFailure(
  resolved: Extract<ResolveScreenResult, { ok: false }>,
): SubmitScreenResolveFailure {
  return {
    ok: false,
    kind: "screen_resolve_failed",
    reason: resolved.reason,
    ...(resolved.status === undefined ? {} : { status: resolved.status }),
  };
}

function buildMutationRequest(
  operationId: OperationId,
  document: ScreenDocument,
  form: LanguageProfileFormSnapshot,
  selection: {
    readonly nativeLanguageOptionId: string;
    readonly learningLanguageOptionId: string;
    readonly targetLanguageOptionIds: readonly string[];
  },
):
  | { readonly ok: true; readonly request: Record<string, unknown> }
  | SubmitOrchestrationFailure {
  const screenDocumentId = readDocumentId(document.screenDocumentId);
  const onboardingSessionId = readDocumentId(document.onboardingSessionId);
  const correlationId = readDocumentId(document.correlationId);
  if (
    screenDocumentId === undefined ||
    onboardingSessionId === undefined ||
    correlationId === undefined
  ) {
    return { ok: false, kind: "invalid_screen_document" };
  }

  const request: Record<string, unknown> = {
    operationId,
    screenDocumentId,
    onboardingSessionId,
    correlationId,
    nativeLanguageOptionId: selection.nativeLanguageOptionId,
    learningLanguageOptionId: selection.learningLanguageOptionId,
    targetLanguageOptionIds: [...selection.targetLanguageOptionIds],
  };
  if (form.observedVersion !== undefined) {
    request.observedVersion = form.observedVersion;
  }
  return { ok: true, request };
}

/**
 * Validate the T205 draft, bind the T207 OperationId and T208 document, POST
 * through T209, and map the T210 application outcome.
 */
export async function submitProfileMutation(
  command: SubmitProfileMutationCommand,
): Promise<SubmitProfileMutationResult> {
  if (!command.resolved.ok) {
    return screenResolveFailure(command.resolved);
  }

  const operationId = requireOperationId(command.operationIds);
  if (typeof operationId !== "string") {
    return operationId;
  }

  const parsedDocument = parseScreenDocument(command.resolved.document);
  if (!parsedDocument.ok) {
    return { ok: false, kind: "invalid_screen_document" };
  }

  const document = parsedDocument.value;
  if (document.operationId !== operationId) {
    return { ok: false, kind: "operation_id_mismatch" };
  }

  const catalogue = catalogueFromDocument(document);
  if (catalogue === undefined) {
    return { ok: false, kind: "invalid_catalogue" };
  }

  const validation = validateLanguageProfileDraft(command.form, catalogue);
  if (!validation.ok) {
    return {
      ok: false,
      kind: "local_validation",
      issues: validation.issues,
    };
  }

  const request = buildMutationRequest(
    operationId,
    document,
    command.form,
    validation.selection,
  );
  if (!request.ok) {
    return request;
  }

  const mutated = await command.profile.mutateLanguageProfile(request.request);
  return mapMutationResult(mutated);
}

/**
 * Wire the provider-neutral AuthenticatedApiClient and T207 lifecycle onto T209.
 * `resolved` is the T208 screen-resolve result; submit never mints an OperationId
 * and never re-resolves the document.
 */
export function createSubmitProfileMutation(
  api: AuthenticatedApiClient,
  operationIds: OperationIdLifecycle,
): SubmitProfileMutation {
  const profile = createProfileApiClient(api);
  return {
    submit(input) {
      return submitProfileMutation({
        operationIds,
        profile,
        form: input.form,
        resolved: input.resolved,
      });
    },
  };
}
