import type { ErrorObject, ValidateFunction } from "ajv";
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
import { createContractAjv, toLocalUri } from "./loadSchemas";
import { contractSchemaIds } from "./schemaIds";

const ajv = createContractAjv();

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

function compileValidator(schemaId: string): ValidateFunction {
  const validate =
    ajv.getSchema(schemaId) ?? ajv.getSchema(toLocalUri(schemaId));
  if (!validate) {
    throw new Error(`Contract schema not registered: ${schemaId}`);
  }
  return validate;
}

function validateAgainst<T>(schemaId: string, value: unknown): ContractParseResult<T> {
  const validate = compileValidator(schemaId);
  if (!validate(value)) {
    return { ok: false, issues: toIssues(validate.errors) };
  }
  return { ok: true, value: value as T };
}

/** Validate any ApiError union member against the generated ApiError schema. */
export function parseApiError(value: unknown): ContractParseResult<Record<string, unknown>> {
  return validateAgainst(contractSchemaIds.apiError, value);
}

/**
 * Narrow parser for account_access_unavailable.
 * Validates the generated leaf schema, not the broader ApiError union.
 */
export function parseAccountAccessUnavailable(
  value: unknown,
): ContractParseResult<AccountAccessUnavailable> {
  return validateAgainst<AccountAccessUnavailable>(
    contractSchemaIds.accountAccessUnavailableError,
    value,
  );
}

export function parseOnboardingEvent(
  value: unknown,
): ContractParseResult<OnboardingEvent> {
  return validateAgainst<OnboardingEvent>(contractSchemaIds.onboardingEvent, value);
}

export function parseOnboardingEventIngestionResult(
  value: unknown,
): ContractParseResult<OnboardingEventIngestionResult> {
  return validateAgainst<OnboardingEventIngestionResult>(
    contractSchemaIds.onboardingEventIngestionResult,
    value,
  );
}

export function parseClientCapabilities(
  value: unknown,
): ContractParseResult<ClientCapabilities> {
  return validateAgainst<ClientCapabilities>(
    contractSchemaIds.clientCapabilities,
    value,
  );
}

export function parseScreenDocument(
  value: unknown,
): ContractParseResult<ScreenDocument> {
  return validateAgainst<ScreenDocument>(contractSchemaIds.screenDocument, value);
}

export function parseLanguageProfileView(
  value: unknown,
): ContractParseResult<LanguageProfileView> {
  return validateAgainst<LanguageProfileView>(
    contractSchemaIds.languageProfileView,
    value,
  );
}

export function parseProfileMutationRequest(
  value: unknown,
): ContractParseResult<ProfileMutationRequest> {
  return validateAgainst<ProfileMutationRequest>(
    contractSchemaIds.profileMutationRequest,
    value,
  );
}

export function parseProfileMutationResult(
  value: unknown,
): ContractParseResult<ProfileMutationResult> {
  return validateAgainst<ProfileMutationResult>(
    contractSchemaIds.profileMutationResult,
    value,
  );
}

export function parseOptionalExtensionSection(
  value: unknown,
): ContractParseResult<ExtensionSection> {
  return validateAgainst<ExtensionSection>(
    contractSchemaIds.optionalExtensionScreenSection,
    value,
  );
}

export { ajv as contractAjv, toIssues, validateAgainst };
