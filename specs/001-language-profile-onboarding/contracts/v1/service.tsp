using TypeSpec.Http;
using TypeSpec.OpenAPI;

@service(#{ title: "Lewo authenticated language profile onboarding API" })
@route("/api/v1")
@useAuth(BearerAuth)
namespace Lewo.Contracts.AuthenticatedLanguageProfileOnboarding.V1;

model JsonOkResponse<Body> {
  @statusCode statusCode: 200;
  @body body: Body;
}

@route("/onboarding/screen-documents:resolve")
@post
@operationId("resolveOnboardingScreenDocument")
op resolveOnboardingScreenDocument(
  @body request: ResolveScreenDocumentRequest,
):
  | JsonOkResponse<ScreenDocument>
  | UnauthorizedErrorResponse
  | ForbiddenErrorResponse
  | NotFoundErrorResponse
  | NotAcceptableErrorResponse
  | ScreenResolutionConflictErrorResponse
  | PayloadTooLargeErrorResponse
  | TooManyRequestsErrorResponse
  | ServiceUnavailableErrorResponse;

@route("/language-profile")
@get
@operationId("getLanguageProfile")
op getLanguageProfile():
  | JsonOkResponse<LanguageProfileView>
  | UnauthorizedErrorResponse
  | ForbiddenErrorResponse
  | NotFoundErrorResponse
  | ProfileReadConflictErrorResponse
  | PayloadTooLargeErrorResponse
  | TooManyRequestsErrorResponse
  | ServiceUnavailableErrorResponse;

@route("/language-profile/mutations")
@post
@operationId("mutateLanguageProfile")
op mutateLanguageProfile(
  @body request: ProfileMutationRequest,
):
  | JsonOkResponse<ProfileMutationResult>
  | UnauthorizedErrorResponse
  | ForbiddenErrorResponse
  | NotFoundErrorResponse
  | ProfileMutationConflictErrorResponse
  | GoneErrorResponse
  | PayloadTooLargeErrorResponse
  | ProfileUnprocessableEntityErrorResponse
  | TooManyRequestsErrorResponse
  | ServiceUnavailableErrorResponse;

@route("/onboarding/events")
@post
@operationId("ingestOnboardingEvent")
op ingestOnboardingEvent(
  @body event: OnboardingEvent,
):
  | JsonOkResponse<OnboardingEventIngestionResult>
  | UnauthorizedErrorResponse
  | ForbiddenErrorResponse
  | EventConflictErrorResponse
  | PayloadTooLargeErrorResponse
  | EventUnprocessableEntityErrorResponse
  | TooManyRequestsErrorResponse
  | ServiceUnavailableErrorResponse;
