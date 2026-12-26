using TypeSpec.Http;
using TypeSpec.OpenAPI;

@service(#{ title: "Lewo Vocabulary" })
@server("https://lewo.app", "Canonical application origin")
@useAuth(BearerAuth)
@route("/api/v1/vocabulary")
namespace Lewo.Contracts.Vocabulary.V1;

model OkResponse<T> {
  @statusCode statusCode: 200;
  @header("Cache-Control") cacheControl: NoStore;
  @body body: T;
}

model CreatedResponse<T> {
  @statusCode statusCode: 201;
  @header("Cache-Control") cacheControl: NoStore;
  @body body: T;
}

model DeletedResponse {
  @statusCode statusCode: 204;
  @header("Cache-Control") cacheControl: NoStore;
}

@post
@route("/lookups")
@operationId("lookupVocabulary")
op lookupVocabulary(@body request: LookupRequest):
  | OkResponse<LookupResult>
  | BadRequestErrorResponse
  | NotFoundErrorResponse
  | ConflictErrorResponse
  | UnprocessableErrorResponse
  | TooManyRequestsErrorResponse
  | ServiceUnavailableErrorResponse;

/** 201 on creation; a replay of the same operation returns 200 with the same body. */
@post
@route("/entries")
@operationId("createVocabularyEntry")
op createVocabularyEntry(@body request: CreateVocabularyEntryRequest):
  | CreatedResponse<VocabularyEntry>
  | OkResponse<VocabularyEntry>
  | BadRequestErrorResponse
  | NotFoundErrorResponse
  | ConflictErrorResponse
  | UnprocessableErrorResponse
  | TooManyRequestsErrorResponse;

@get
@route("/entries")
@operationId("listVocabularyEntries")
op listVocabularyEntries(
  @query cursor?: Cursor,
  @query @minValue(1) @maxValue(50) limit?: uint32,
): OkResponse<VocabularyEntryList> | BadRequestErrorResponse | NotFoundErrorResponse;

@get
@route("/entries/{entryId}")
@operationId("getVocabularyEntry")
op getVocabularyEntry(@path entryId: EntryId):
  | OkResponse<VocabularyEntryDetail>
  | NotFoundErrorResponse;

@post
@route("/entries/{entryId}/selections")
@operationId("confirmVocabularySense")
op confirmVocabularySense(
  @path entryId: EntryId,
  @body request: ConfirmVocabularySenseRequest,
):
  | OkResponse<VocabularyEntry>
  | NotFoundErrorResponse
  | ConflictErrorResponse
  | UnprocessableErrorResponse;

/** 204 also for a repeat or an already deleted entry. */
@delete
@route("/entries/{entryId}")
@operationId("deleteVocabularyEntry")
op deleteVocabularyEntry(
  @path entryId: EntryId,
  @header("Lewo-Operation-Id") operationId: OperationId,
): DeletedResponse | NotFoundErrorResponse | ConflictErrorResponse;

@get
@route("/data-sources")
@operationId("listDataSources")
op listDataSources(): OkResponse<DataSourceList> | NotFoundErrorResponse;
