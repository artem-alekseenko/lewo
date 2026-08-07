package authz

import "go.temporal.io/server/common/authorization"

type IdentityKind string

const (
	IdentityWorker   IdentityKind = "worker"
	IdentityOperator IdentityKind = "operator"
	IdentityAdmin    IdentityKind = "admin"
)

const (
	ExtensionIdentityKind = "lewo.identity-kind"
)

var workerIdentities = map[string]struct{}{
	"lewo-orchestration":    {},
	"lewo-workspace":        {},
	"lewo-executor":         {},
	"lewo-validation":       {},
	"lewo-report-validator": {},
	"lewo-reviewer":         {},
	"lewo-commit":           {},
}

func kindForCommonName(commonName string) (IdentityKind, bool) {
	if _, ok := workerIdentities[commonName]; ok {
		return IdentityWorker, true
	}

	switch commonName {
	case "lewo-operator":
		return IdentityOperator, true
	case "lewo-temporal-admin":
		return IdentityAdmin, true
	default:
		return "", false
	}
}

func identityKind(claims *authorization.Claims) (IdentityKind, bool) {
	if claims == nil {
		return "", false
	}
	kind, ok := claims.Extensions.(IdentityKind)
	return kind, ok
}
