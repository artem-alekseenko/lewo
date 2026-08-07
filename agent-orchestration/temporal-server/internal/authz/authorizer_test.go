package authz

import (
	"context"
	"testing"

	"go.temporal.io/server/common/authorization"
)

func TestAuthorizerGetSystemInfoNamespaceLess(t *testing.T) {
	authorizer := mustAuthorizer(t)
	getSystemInfo := workflowServicePrefix + "GetSystemInfo"

	for commonName := range workerIdentities {
		claims := claimsFor(t, commonName)
		assertDecision(t, authorizer, claims, getSystemInfo, "", authorization.DecisionAllow)
		assertDecision(t, authorizer, claims, getSystemInfo, "lewo-agent", authorization.DecisionDeny)
		assertDecision(t, authorizer, claims, getSystemInfo, "another-namespace", authorization.DecisionDeny)
	}

	operator := claimsFor(t, "lewo-operator")
	assertDecision(t, authorizer, operator, getSystemInfo, "", authorization.DecisionAllow)
	assertDecision(t, authorizer, operator, getSystemInfo, "lewo-agent", authorization.DecisionDeny)

	admin := claimsFor(t, "lewo-temporal-admin")
	assertDecision(t, authorizer, admin, getSystemInfo, "", authorization.DecisionAllow)
	assertDecision(t, authorizer, admin, getSystemInfo, "lewo-agent", authorization.DecisionAllow)

	assertDecision(t, authorizer, nil, getSystemInfo, "", authorization.DecisionDeny)
	assertDecision(t, authorizer, &authorization.Claims{
		Subject:    "unknown",
		AuthType:   "mtls",
		Namespaces: map[string]authorization.Role{"lewo-agent": authorization.RoleWriter},
		Extensions: IdentityKind("unknown"),
	}, getSystemInfo, "", authorization.DecisionDeny)
}

func TestAuthorizerWorkersAllowOnlyWorkerAPIs(t *testing.T) {
	authorizer := mustAuthorizer(t)
	for commonName := range workerIdentities {
		t.Run(commonName, func(t *testing.T) {
			claims := claimsFor(t, commonName)
			for api := range workerAPIs {
				assertDecision(t, authorizer, claims, api, "lewo-agent", authorization.DecisionAllow)
				assertDecision(t, authorizer, claims, api, "", authorization.DecisionDeny)
				assertDecision(t, authorizer, claims, api, "another-namespace", authorization.DecisionDeny)
			}
			if claims.System&authorization.RoleAdmin != 0 {
				t.Fatalf("worker has System RoleAdmin: %v", claims.System)
			}
		})
	}

	claims := claimsFor(t, "lewo-orchestration")
	assertDecision(t, authorizer, claims, workflowServicePrefix+"StartWorkflowExecution", "lewo-agent", authorization.DecisionDeny)
	assertDecision(t, authorizer, claims, workflowServicePrefix+"RegisterNamespace", "", authorization.DecisionDeny)
	assertDecision(t, authorizer, claims, "/temporal.server.api.operatorservice.v1.OperatorService/AddSearchAttributes", "", authorization.DecisionDeny)
	assertDecision(t, authorizer, claims, "/temporal.server.api.adminservice.v1.AdminService/DescribeCluster", "", authorization.DecisionDeny)
}

func TestAuthorizerOperatorAllowsTrustedCommands(t *testing.T) {
	authorizer := mustAuthorizer(t)
	claims := claimsFor(t, "lewo-operator")

	for api := range operatorAPIs {
		assertDecision(t, authorizer, claims, api, "lewo-agent", authorization.DecisionAllow)
		assertDecision(t, authorizer, claims, api, "", authorization.DecisionDeny)
		assertDecision(t, authorizer, claims, api, "another-namespace", authorization.DecisionDeny)
	}
	assertDecision(t, authorizer, claims, workflowServicePrefix+"RegisterNamespace", "", authorization.DecisionDeny)
	assertDecision(t, authorizer, claims, "/temporal.server.api.operatorservice.v1.OperatorService/AddSearchAttributes", "", authorization.DecisionDeny)
	assertDecision(t, authorizer, claims, "/temporal.server.api.adminservice.v1.AdminService/DescribeCluster", "", authorization.DecisionDeny)
	assertDecision(t, authorizer, claims, workflowServicePrefix+"TerminateWorkflowExecution", "lewo-agent", authorization.DecisionDeny)
	assertDecision(t, authorizer, claims, workflowServicePrefix+"StartWorkflowExecution", "another-namespace", authorization.DecisionDeny)
}

func TestAuthorizerAdminAndHealthCheck(t *testing.T) {
	authorizer := mustAuthorizer(t)
	admin := claimsFor(t, "lewo-temporal-admin")

	assertDecision(t, authorizer, admin, workflowServicePrefix+"RegisterNamespace", "", authorization.DecisionAllow)
	assertDecision(t, authorizer, admin, "/temporal.server.api.adminservice.v1.AdminService/DescribeCluster", "", authorization.DecisionAllow)
	assertDecision(t, authorizer, nil, "/grpc.health.v1.Health/Check", "", authorization.DecisionAllow)
}

func TestAuthorizerDeniesMissingClaimsAndUnknownKind(t *testing.T) {
	authorizer := mustAuthorizer(t)

	assertDecision(t, authorizer, nil, workflowServicePrefix+"StartWorkflowExecution", "lewo-agent", authorization.DecisionDeny)
	assertDecision(t, authorizer, &authorization.Claims{
		Subject:    "unknown",
		AuthType:   "mtls",
		Namespaces: map[string]authorization.Role{"lewo-agent": authorization.RoleWriter},
		Extensions: IdentityKind("unknown"),
	}, workflowServicePrefix+"StartWorkflowExecution", "lewo-agent", authorization.DecisionDeny)
}

func mustAuthorizer(t *testing.T) *Authorizer {
	t.Helper()
	authorizer, err := NewAuthorizer("lewo-agent")
	if err != nil {
		t.Fatalf("NewAuthorizer() error = %v", err)
	}
	return authorizer
}

func claimsFor(t *testing.T, commonName string) *authorization.Claims {
	t.Helper()
	claims, err := mustClaimMapper(t).GetClaims(authInfo(commonName))
	if err != nil {
		t.Fatalf("GetClaims(%q) error = %v", commonName, err)
	}
	return claims
}

func assertDecision(
	t *testing.T,
	authorizer *Authorizer,
	claims *authorization.Claims,
	apiName string,
	namespace string,
	want authorization.Decision,
) {
	t.Helper()
	result, err := authorizer.Authorize(context.Background(), claims, &authorization.CallTarget{
		APIName:   apiName,
		Namespace: namespace,
	})
	if err != nil {
		t.Fatalf("Authorize(%q) error = %v", apiName, err)
	}
	if result.Decision != want {
		t.Errorf("Authorize(%q, %q) = %v, want %v", apiName, namespace, result.Decision, want)
	}
}
