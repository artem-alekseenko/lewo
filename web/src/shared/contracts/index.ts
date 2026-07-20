/** Public shared contract boundary for generated OpenAPI/JSON Schema consumption. */
export { contractSchemaIds } from "./schemaIds";
export type { ContractSchemaId } from "./schemaIds";
export { createContractAjv, registerGeneratedSchemas, collectSchemaRegistrations } from "./loadSchemas";
export {
  parseAccountAccessUnavailable,
  parseApiError,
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
  OnboardingEvent,
  ProfileMutationResult,
  ScreenDocument,
} from "./types";
