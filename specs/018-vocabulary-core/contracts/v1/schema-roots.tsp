namespace Lewo.Contracts.Vocabulary.V1;

/** Explicit JSON Schema publication roots. Referenced types are emitted transitively. */
@@TypeSpec.JsonSchema.jsonSchema(LookupRequest);
@@TypeSpec.JsonSchema.id(LookupRequest, "v1/lookup-request.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(LookupResult);
@@TypeSpec.JsonSchema.id(LookupResult, "v1/lookup-result.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(CreateVocabularyEntryRequest);
@@TypeSpec.JsonSchema.id(
  CreateVocabularyEntryRequest,
  "v1/create-vocabulary-entry-request.schema.json"
);

@@TypeSpec.JsonSchema.jsonSchema(VocabularyEntry);
@@TypeSpec.JsonSchema.id(VocabularyEntry, "v1/vocabulary-entry.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(VocabularyEntryDetail);
@@TypeSpec.JsonSchema.id(VocabularyEntryDetail, "v1/vocabulary-entry-detail.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(VocabularyEntryList);
@@TypeSpec.JsonSchema.id(VocabularyEntryList, "v1/vocabulary-entry-list.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(ConfirmVocabularySenseRequest);
@@TypeSpec.JsonSchema.id(
  ConfirmVocabularySenseRequest,
  "v1/confirm-vocabulary-sense-request.schema.json"
);

@@TypeSpec.JsonSchema.jsonSchema(DataSourceList);
@@TypeSpec.JsonSchema.id(DataSourceList, "v1/data-source-list.schema.json");

@@TypeSpec.JsonSchema.jsonSchema(VocabularyApiError);
@@TypeSpec.JsonSchema.id(VocabularyApiError, "v1/vocabulary-api-error.schema.json");
