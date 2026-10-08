import "@typespec/http";
import "@typespec/openapi";
using TypeSpec.Http;
using TypeSpec.OpenAPI;

@service(#{ title: "Lewo Account Policy" })
@server("https://lewo.app", "Canonical application origin")
@useAuth(BearerAuth)
namespace Lewo.AccountPolicy;

enum AccessState { eligible, consent_required, subscription_required, policy_unavailable }
enum Purpose { terms, privacy, adult, analytics, marketing }
@minLength(1) @maxLength(128) scalar Version extends string;
@pattern("^[a-f0-9]{64}$") scalar Digest extends string;
@format("uuid") scalar OperationId extends string;

model Document {
  purpose: "terms" | "privacy";
  version: Version;
  digest: Digest;
  @minLength(2) @maxLength(35) locale: string;
  @minLength(1) @maxLength(512) source: string;
  required: true;
}
model ExactDocument {
  purpose: "terms" | "privacy";
  version: Version;
  digest: Digest;
}
model PolicyState {
  state: AccessState;
  emailVerified: boolean;
  @maxItems(2) documents: Document[];
  adultConfirmed: boolean;
  analytics: boolean;
  marketing: boolean;
}
model AcceptRequest {
  operationId: OperationId;
  @minItems(2) @maxItems(2) documents: ExactDocument[];
  adultConfirmed: true;
}
model ChoicesRequest {
  operationId: OperationId;
  analytics: boolean;
  marketing: boolean;
}
model WithdrawalRequest {
  operationId: OperationId;
  purpose: Purpose;
}
model ErrorResponse {
  @statusCode statusCode: 400 | 401 | 409 | 429 | 503;
  @body body: { code: "invalid_request" | "authentication_required" | "operation_conflict" | "rate_limit_exceeded" | "policy_unavailable" };
}
@route("/api/v1/account-policy")
interface Policy {
  @get @operationId("readAccountPolicy") read(): PolicyState | ErrorResponse;
  @post @route("/sync") @operationId("syncAccountPolicy") sync(): PolicyState | ErrorResponse;
  @post @route("/accept") @operationId("acceptAccountPolicy") accept(@body request: AcceptRequest): PolicyState | ErrorResponse;
  @post @route("/choices") @operationId("updateAccountChoices") choices(@body request: ChoicesRequest): PolicyState | ErrorResponse;
  @post @route("/withdraw") @operationId("withdrawAccountPolicy") withdraw(@body request: WithdrawalRequest): PolicyState | ErrorResponse;
}
