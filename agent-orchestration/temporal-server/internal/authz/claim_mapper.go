package authz

import (
	"errors"
	"fmt"
	"strings"

	"go.temporal.io/server/common/authorization"
)

var (
	ErrMissingTLSSubject = errors.New("mTLS client certificate subject is required")
	ErrMissingCommonName = errors.New("mTLS client certificate common name is required")
	ErrUnknownIdentity   = errors.New("unrecognized mTLS client identity")
)

type ClaimMapper struct {
	namespace string
}

var _ authorization.ClaimMapper = (*ClaimMapper)(nil)
var _ authorization.ClaimMapperWithAuthInfoRequired = (*ClaimMapper)(nil)

func NewClaimMapper(namespace string) (*ClaimMapper, error) {
	if strings.TrimSpace(namespace) == "" {
		return nil, errors.New("Temporal namespace is required")
	}
	return &ClaimMapper{namespace: namespace}, nil
}

func (*ClaimMapper) AuthInfoRequired() bool {
	return true
}

func (m *ClaimMapper) GetClaims(authInfo *authorization.AuthInfo) (*authorization.Claims, error) {
	if authInfo == nil || authInfo.TLSSubject == nil {
		return nil, ErrMissingTLSSubject
	}

	commonName := strings.TrimSpace(authInfo.TLSSubject.CommonName)
	if commonName == "" {
		return nil, ErrMissingCommonName
	}

	kind, ok := kindForCommonName(commonName)
	if !ok {
		return nil, fmt.Errorf("%w: %q", ErrUnknownIdentity, commonName)
	}

	claims := &authorization.Claims{
		Subject:    commonName,
		AuthType:   "mtls",
		System:     authorization.RoleUndefined,
		Namespaces: map[string]authorization.Role{},
		Extensions: kind,
	}

	switch kind {
	case IdentityWorker:
		claims.Namespaces[m.namespace] = authorization.RoleWorker
	case IdentityOperator:
		claims.Namespaces[m.namespace] = authorization.RoleReader | authorization.RoleWriter
	case IdentityAdmin:
		claims.System = authorization.RoleAdmin
	}

	return claims, nil
}
