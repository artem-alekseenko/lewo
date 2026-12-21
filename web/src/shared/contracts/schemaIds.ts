import accountAccessUnavailableErrorSchema from "../../../../specs/001-language-profile-onboarding/contracts/generated/json-schema/AccountAccessUnavailableError.json";
import apiErrorSchema from "../../../../specs/001-language-profile-onboarding/contracts/generated/json-schema/ApiError.json";
import clientCapabilitiesSchema from "../../../../specs/001-language-profile-onboarding/contracts/generated/json-schema/ClientCapabilities.json";
import languageProfileViewSchema from "../../../../specs/001-language-profile-onboarding/contracts/generated/json-schema/LanguageProfileView.json";
import onboardingEventSchema from "../../../../specs/001-language-profile-onboarding/contracts/generated/json-schema/OnboardingEvent.json";
import onboardingEventIngestionResultSchema from "../../../../specs/001-language-profile-onboarding/contracts/generated/json-schema/OnboardingEventIngestionResult.json";
import optionalExtensionScreenSectionSchema from "../../../../specs/001-language-profile-onboarding/contracts/generated/json-schema/OptionalExtensionScreenSection.json";
import profileMutationRequestSchema from "../../../../specs/001-language-profile-onboarding/contracts/generated/json-schema/ProfileMutationRequest.json";
import profileMutationResultSchema from "../../../../specs/001-language-profile-onboarding/contracts/generated/json-schema/ProfileMutationResult.json";
import screenDocumentSchema from "../../../../specs/001-language-profile-onboarding/contracts/generated/json-schema/ScreenDocument.json";
import confirmVocabularySenseRequestSchema from "../../../../specs/018-vocabulary-core/contracts/generated/json-schema/ConfirmVocabularySenseRequest.json";
import createVocabularyEntryRequestSchema from "../../../../specs/018-vocabulary-core/contracts/generated/json-schema/CreateVocabularyEntryRequest.json";
import dataSourceListSchema from "../../../../specs/018-vocabulary-core/contracts/generated/json-schema/DataSourceList.json";
import lookupRequestSchema from "../../../../specs/018-vocabulary-core/contracts/generated/json-schema/LookupRequest.json";
import lookupResultSchema from "../../../../specs/018-vocabulary-core/contracts/generated/json-schema/LookupResult.json";
import vocabularyApiErrorSchema from "../../../../specs/018-vocabulary-core/contracts/generated/json-schema/VocabularyApiError.json";
import vocabularyEntrySchema from "../../../../specs/018-vocabulary-core/contracts/generated/json-schema/VocabularyEntry.json";
import vocabularyEntryDetailSchema from "../../../../specs/018-vocabulary-core/contracts/generated/json-schema/VocabularyEntryDetail.json";
import vocabularyEntryListSchema from "../../../../specs/018-vocabulary-core/contracts/generated/json-schema/VocabularyEntryList.json";

type SchemaDocument = { readonly $id?: string };

function requireGeneratedId(schema: SchemaDocument, label: string): string {
  const id = schema.$id;
  if (typeof id !== "string" || id.trim() === "") {
    throw new Error(`generated contract schema missing required $id: ${label}`);
  }
  return id;
}

/** Publication root schema identifiers from generated TypeSpec JSON Schema `$id` values. */
export const contractSchemaIds = {
  accountAccessUnavailableError: requireGeneratedId(
    accountAccessUnavailableErrorSchema,
    "AccountAccessUnavailableError.json",
  ),
  apiError: requireGeneratedId(apiErrorSchema, "ApiError.json"),
  clientCapabilities: requireGeneratedId(clientCapabilitiesSchema, "ClientCapabilities.json"),
  languageProfileView: requireGeneratedId(languageProfileViewSchema, "LanguageProfileView.json"),
  profileMutationRequest: requireGeneratedId(
    profileMutationRequestSchema,
    "ProfileMutationRequest.json",
  ),
  profileMutationResult: requireGeneratedId(
    profileMutationResultSchema,
    "ProfileMutationResult.json",
  ),
  onboardingEvent: requireGeneratedId(onboardingEventSchema, "OnboardingEvent.json"),
  onboardingEventIngestionResult: requireGeneratedId(
    onboardingEventIngestionResultSchema,
    "OnboardingEventIngestionResult.json",
  ),
  optionalExtensionScreenSection: requireGeneratedId(
    optionalExtensionScreenSectionSchema,
    "OptionalExtensionScreenSection.json",
  ),
  screenDocument: requireGeneratedId(screenDocumentSchema, "ScreenDocument.json"),
} as const;

export type ContractSchemaId =
  (typeof contractSchemaIds)[keyof typeof contractSchemaIds];

/**
 * 018 vocabulary root schema identifiers. Resolve them only in the vocabulary
 * AJV instance built from `vocabularySchemaModules` (separate `$id` namespace).
 */
export const vocabularyContractSchemaIds = {
  confirmVocabularySenseRequest: requireGeneratedId(
    confirmVocabularySenseRequestSchema,
    "ConfirmVocabularySenseRequest.json",
  ),
  createVocabularyEntryRequest: requireGeneratedId(
    createVocabularyEntryRequestSchema,
    "CreateVocabularyEntryRequest.json",
  ),
  dataSourceList: requireGeneratedId(dataSourceListSchema, "DataSourceList.json"),
  lookupRequest: requireGeneratedId(lookupRequestSchema, "LookupRequest.json"),
  lookupResult: requireGeneratedId(lookupResultSchema, "LookupResult.json"),
  vocabularyApiError: requireGeneratedId(
    vocabularyApiErrorSchema,
    "VocabularyApiError.json",
  ),
  vocabularyEntry: requireGeneratedId(vocabularyEntrySchema, "VocabularyEntry.json"),
  vocabularyEntryDetail: requireGeneratedId(
    vocabularyEntryDetailSchema,
    "VocabularyEntryDetail.json",
  ),
  vocabularyEntryList: requireGeneratedId(
    vocabularyEntryListSchema,
    "VocabularyEntryList.json",
  ),
} as const;

export type VocabularyContractSchemaId =
  (typeof vocabularyContractSchemaIds)[keyof typeof vocabularyContractSchemaIds];
