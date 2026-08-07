package authz

import (
	"context"
	"errors"
	"strings"

	"go.temporal.io/server/common/authorization"
	healthpb "google.golang.org/grpc/health/grpc_health_v1"
)

var (
	allowResult = authorization.Result{Decision: authorization.DecisionAllow}
	denyResult  = authorization.Result{Decision: authorization.DecisionDeny}
)

type Authorizer struct {
	namespace string
}

var _ authorization.Authorizer = (*Authorizer)(nil)

func NewAuthorizer(namespace string) (*Authorizer, error) {
	if strings.TrimSpace(namespace) == "" {
		return nil, errors.New("Temporal namespace is required")
	}
	return &Authorizer{namespace: namespace}, nil
}

func (a *Authorizer) Authorize(
	_ context.Context,
	claims *authorization.Claims,
	target *authorization.CallTarget,
) (authorization.Result, error) {
	if target == nil {
		return denyResult, nil
	}

	// 1. gRPC health checks only. Temporal's IsHealthCheckAPI also includes
	// GetSystemInfo; LEWO classifies GetSystemInfo separately so unknown /
	// missing identities cannot negotiate as trusted clients.
	if target.APIName == healthpb.Health_Check_FullMethodName {
		return allowResult, nil
	}

	if claims == nil {
		return denyResult, nil
	}

	// Admin identity retains full Temporal administration authority.
	if claims.System&authorization.RoleAdmin != 0 {
		return allowResult, nil
	}

	kind, ok := identityKind(claims)
	if !ok {
		return denyResult, nil
	}

	switch classifyAPI(target.APIName) {
	case apiClassTrustedNamespaceLess:
		// 2. Trusted namespace-less APIs (GetSystemInfo during SDK negotiation).
		// Allowed only for authenticated Worker/Operator; empty namespace required.
		if target.Namespace != "" {
			return denyResult, nil
		}
		if kind == IdentityWorker || kind == IdentityOperator {
			return allowResult, nil
		}
		return denyResult, nil

	case apiClassNamespaceScoped:
		// 3. Namespace-scoped APIs require exact configured namespace equality.
		if target.Namespace != a.namespace {
			return denyResult, nil
		}
		switch kind {
		case IdentityWorker:
			if _, allowed := workerAPIs[target.APIName]; allowed {
				return allowResult, nil
			}
		case IdentityOperator:
			if _, allowed := operatorAPIs[target.APIName]; allowed {
				return allowResult, nil
			}
		}
		return denyResult, nil

	default:
		// 4. Everything else — deny.
		return denyResult, nil
	}
}

type apiClass int

const (
	apiClassUnknown apiClass = iota
	apiClassTrustedNamespaceLess
	apiClassNamespaceScoped
)

const workflowServicePrefix = "/temporal.api.workflowservice.v1.WorkflowService/"

// trustedNamespaceLessAPIs are WorkflowService methods that legitimately omit a
// namespace during client/SDK connection negotiation.
var trustedNamespaceLessAPIs = apiSet("GetSystemInfo")

var workerAPIs = apiSet(
	"PollWorkflowTaskQueue",
	"RespondWorkflowTaskCompleted",
	"RespondWorkflowTaskFailed",
	"PollActivityTaskQueue",
	"RecordActivityTaskHeartbeat",
	"RecordActivityTaskHeartbeatById",
	"RespondActivityTaskCompleted",
	"RespondActivityTaskCompletedById",
	"RespondActivityTaskFailed",
	"RespondActivityTaskFailedById",
	"RespondActivityTaskCanceled",
	"RespondActivityTaskCanceledById",
	"RespondQueryTaskCompleted",
	"ResetStickyTaskQueue",
	"ShutdownWorker",
	"DescribeTaskQueue",
)

var operatorAPIs = apiSet(
	"StartWorkflowExecution",
	"SignalWorkflowExecution",
	"SignalWithStartWorkflowExecution",
	"QueryWorkflow",
	"DescribeWorkflowExecution",
	"GetWorkflowExecutionHistory",
	"GetWorkflowExecutionHistoryReverse",
	"RequestCancelWorkflowExecution",
	"ListWorkflowExecutions",
	"ListOpenWorkflowExecutions",
	"ListClosedWorkflowExecutions",
	"CountWorkflowExecutions",
	"DescribeTaskQueue",
)

func classifyAPI(apiName string) apiClass {
	if _, ok := trustedNamespaceLessAPIs[apiName]; ok {
		return apiClassTrustedNamespaceLess
	}
	if _, ok := workerAPIs[apiName]; ok {
		return apiClassNamespaceScoped
	}
	if _, ok := operatorAPIs[apiName]; ok {
		return apiClassNamespaceScoped
	}
	return apiClassUnknown
}

func apiSet(methods ...string) map[string]struct{} {
	apis := make(map[string]struct{}, len(methods))
	for _, method := range methods {
		apis[workflowServicePrefix+method] = struct{}{}
	}
	return apis
}
