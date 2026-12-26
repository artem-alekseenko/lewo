namespace Lewo.Contracts.AccountPolicy.V1;

/** Explicit JSON Schema publication roots. Referenced types are emitted transitively. */
@@TypeSpec.JsonSchema.jsonSchema(PolicyState);
@@TypeSpec.JsonSchema.id(PolicyState, "v1/policy-state.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(AcceptRequest);
@@TypeSpec.JsonSchema.id(AcceptRequest, "v1/accept-request.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(ChoicesRequest);
@@TypeSpec.JsonSchema.id(ChoicesRequest, "v1/choices-request.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(WithdrawalRequest);
@@TypeSpec.JsonSchema.id(WithdrawalRequest, "v1/withdrawal-request.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(PolicyApiError);
@@TypeSpec.JsonSchema.id(PolicyApiError, "v1/policy-api-error.schema.json");
