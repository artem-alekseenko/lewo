import type { ErrorObject } from "ajv";
import {
  contractValidators,
  type ContractReadyCheck,
} from "virtual:contract-validators";
import type {
  AccountAccessUnavailable,
  ClientCapabilities,
  ContractIssue,
  ContractParseResult,
  ExtensionSection,
  LanguageProfileView,
  OnboardingEvent,
  OnboardingEventIngestionResult,
  ProfileMutationRequest,
  ProfileMutationResult,
  ScreenDocument,
} from "./types";
import type { contractSchemaIds } from "./schemaIds";

function toIssues(errors: ErrorObject[] | null | undefined): ContractIssue[] {
  if (!errors?.length) {
    return [{ path: "", message: "Unknown contract validation failure" }];
  }
  return errors.map((error) => ({
    path: error.instancePath || "/",
    message: error.message ?? "Invalid value",
    keyword: error.keyword,
  }));
}

type ContractSchemaKey = keyof typeof contractSchemaIds;

/** Run a build-time ready check (FR-006): no code is compiled in the browser. */
function checkWith<T>(check: ContractReadyCheck, value: unknown): ContractParseResult<T> {
  if (!check(value)) {
    return { ok: false, issues: toIssues(check.errors) };
  }
  return { ok: true, value: value as T };
}

function validateAgainst<T>(schemaKey: ContractSchemaKey, value: unknown): ContractParseResult<T> {
  return checkWith<T>(contractValidators[schemaKey], value);
}

/** Validate any ApiError union member against the generated ApiError schema. */
export function parseApiError(value: unknown): ContractParseResult<Record<string, unknown>> {
  return validateAgainst("apiError", value);
}

/**
 * Narrow parser for account_access_unavailable.
 * Validates the generated leaf schema, not the broader ApiError union.
 */
export function parseAccountAccessUnavailable(
  value: unknown,
): ContractParseResult<AccountAccessUnavailable> {
  return validateAgainst<AccountAccessUnavailable>(
    "accountAccessUnavailableError",
    value,
  );
}

export function parseOnboardingEvent(
  value: unknown,
): ContractParseResult<OnboardingEvent> {
  return validateAgainst<OnboardingEvent>("onboardingEvent", value);
}

export function parseOnboardingEventIngestionResult(
  value: unknown,
): ContractParseResult<OnboardingEventIngestionResult> {
  return validateAgainst<OnboardingEventIngestionResult>(
    "onboardingEventIngestionResult",
    value,
  );
}

export function parseClientCapabilities(
  value: unknown,
): ContractParseResult<ClientCapabilities> {
  return validateAgainst<ClientCapabilities>(
    "clientCapabilities",
    value,
  );
}

export function parseScreenDocument(
  value: unknown,
): ContractParseResult<ScreenDocument> {
  return validateAgainst<ScreenDocument>("screenDocument", value);
}

export function parseLanguageProfileView(
  value: unknown,
): ContractParseResult<LanguageProfileView> {
  return validateAgainst<LanguageProfileView>(
    "languageProfileView",
    value,
  );
}

export function parseProfileMutationRequest(
  value: unknown,
): ContractParseResult<ProfileMutationRequest> {
  return validateAgainst<ProfileMutationRequest>(
    "profileMutationRequest",
    value,
  );
}

export function parseProfileMutationResult(
  value: unknown,
): ContractParseResult<ProfileMutationResult> {
  return validateAgainst<ProfileMutationResult>(
    "profileMutationResult",
    value,
  );
}

export function parseOptionalExtensionSection(
  value: unknown,
): ContractParseResult<ExtensionSection> {
  return validateAgainst<ExtensionSection>(
    "optionalExtensionScreenSection",
    value,
  );
}

export { checkWith, toIssues, validateAgainst };
