namespace Lewo.Contracts.AuthenticatedLanguageProfileOnboarding.V1;

/** Explicit JSON Schema publication roots. Referenced types are emitted transitively. */
@@TypeSpec.JsonSchema.jsonSchema(ClientCapabilities);
@@TypeSpec.JsonSchema.id(ClientCapabilities, "v1/client-capabilities.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(ScreenDocument);
@@TypeSpec.JsonSchema.id(ScreenDocument, "v1/screen-document.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(LanguageProfileView);
@@TypeSpec.JsonSchema.id(LanguageProfileView, "v1/language-profile-view.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(ProfileMutationRequest);
@@TypeSpec.JsonSchema.id(ProfileMutationRequest, "v1/profile-mutation-request.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(ProfileMutationResult);
@@TypeSpec.JsonSchema.id(ProfileMutationResult, "v1/profile-mutation-result.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(OnboardingEvent);
@@TypeSpec.JsonSchema.id(OnboardingEvent, "v1/onboarding-event.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(OnboardingEventIngestionResult);
@@TypeSpec.JsonSchema.id(OnboardingEventIngestionResult, "v1/onboarding-event-ingestion-result.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(ApiError);
@@TypeSpec.JsonSchema.id(ApiError, "v1/api-error.schema.json");
