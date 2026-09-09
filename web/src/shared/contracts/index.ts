/** Public shared contract boundary for generated OpenAPI/JSON Schema consumption. */
export { contractSchemaIds } from "./schemaIds";
export type { ContractSchemaId } from "./schemaIds";
export { createContractAjv, registerGeneratedSchemas, collectSchemaRegistrations } from "./loadSchemas";
export {
  parseAccountAccessUnavailable,
  parseApiError,
  parseClientCapabilities,
  parseLanguageProfileView,
  parseOnboardingEvent,
  parseOnboardingEventIngestionResult,
  parseOptionalExtensionSection,
  parseProfileMutationRequest,
  parseProfileMutationResult,
  parseScreenDocument,
} from "./validate";
export { classifyExtensionSection } from "./extensions";
export type {
  AccountAccessUnavailable,
  ClientCapabilities,
  ContractIssue,
  ContractParseResult,
  ExtensionCapabilitySupport,
  ExtensionClassification,
  ExtensionSection,
  LanguageProfileView,
  OnboardingEvent,
  OnboardingEventIngestionResult,
  ProfileMutationRequest,
  ProfileMutationResult,
  ScreenDocument,
} from "./types";
