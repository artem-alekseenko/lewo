/** Public shared contract boundary for generated OpenAPI/JSON Schema consumption. */
export { contractSchemaIds } from "./schemaIds";
export type { ContractSchemaId } from "./schemaIds";
export { createContractAjv, registerGeneratedSchemas, collectSchemaRegistrations } from "./loadSchemas";
export {
  parseAccountAccessUnavailable,
  parseApiError,
  parseLanguageProfileView,
  parseOnboardingEvent,
  parseOptionalExtensionSection,
  parseProfileMutationResult,
  parseScreenDocument,
} from "./validate";
export { classifyExtensionSection } from "./extensions";
export type {
  AccountAccessUnavailable,
  ContractIssue,
  ContractParseResult,
  ExtensionCapabilitySupport,
  ExtensionClassification,
  ExtensionSection,
  LanguageProfileView,
  OnboardingEvent,
  ProfileMutationResult,
  ScreenDocument,
} from "./types";
