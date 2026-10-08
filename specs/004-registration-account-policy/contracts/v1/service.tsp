using TypeSpec.Http;
using TypeSpec.OpenAPI;

@service(#{ title: "Lewo Account Policy" })
@server("https://lewo.app", "Canonical application origin")
@useAuth(BearerAuth)
@route("/api/v1/account-policy")
namespace Lewo.Contracts.AccountPolicy.V1;

alias PolicyOperationResult = PolicyOkResponse | PolicyErrorResponse;

@get
@operationId("readAccountPolicy")
op readAccountPolicy(): PolicyOperationResult;

@post
@route("/sync")
@operationId("syncAccountPolicy")
op syncAccountPolicy(): PolicyOperationResult;

@post
@route("/accept")
@operationId("acceptAccountPolicy")
op acceptAccountPolicy(@body request: AcceptRequest): PolicyOperationResult;

@post
@route("/choices")
@operationId("updateAccountChoices")
op updateAccountChoices(@body request: ChoicesRequest): PolicyOperationResult;

@post
@route("/withdraw")
@operationId("withdrawAccountPolicy")
op withdrawAccountPolicy(@body request: WithdrawalRequest): PolicyOperationResult;
