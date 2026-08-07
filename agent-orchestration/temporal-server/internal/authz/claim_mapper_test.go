package authz

import (
	"crypto/x509/pkix"
	"errors"
	"testing"

	"go.temporal.io/server/common/authorization"
)

func TestClaimMapperWorkers(t *testing.T) {
	mapper := mustClaimMapper(t)

	for commonName := range workerIdentities {
		t.Run(commonName, func(t *testing.T) {
			claims, err := mapper.GetClaims(authInfo(commonName))
			if err != nil {
				t.Fatalf("GetClaims() error = %v", err)
			}
			if claims.Subject != commonName || claims.AuthType != "mtls" {
				t.Fatalf("unexpected identity claims: %#v", claims)
			}
			if claims.System != authorization.RoleUndefined {
				t.Fatalf("worker system role = %v, want RoleUndefined", claims.System)
			}
			if claims.Namespaces["lewo-agent"] != authorization.RoleWorker {
				t.Fatalf("worker namespace roles = %v, want RoleWorker", claims.Namespaces)
			}
			if kind, ok := identityKind(claims); !ok || kind != IdentityWorker {
				t.Fatalf("identity kind = %q, %t; want worker, true", kind, ok)
			}
		})
	}
}

func TestClaimMapperOperatorAndAdmin(t *testing.T) {
	mapper := mustClaimMapper(t)

	operator, err := mapper.GetClaims(authInfo("lewo-operator"))
	if err != nil {
		t.Fatalf("operator GetClaims() error = %v", err)
	}
	if got, want := operator.Namespaces["lewo-agent"], authorization.RoleReader|authorization.RoleWriter; got != want {
		t.Fatalf("operator namespace roles = %v, want %v", got, want)
	}
	if operator.System != authorization.RoleUndefined {
		t.Fatalf("operator system role = %v, want RoleUndefined", operator.System)
	}

	admin, err := mapper.GetClaims(authInfo("lewo-temporal-admin"))
	if err != nil {
		t.Fatalf("admin GetClaims() error = %v", err)
	}
	if admin.System != authorization.RoleAdmin {
		t.Fatalf("admin system role = %v, want RoleAdmin", admin.System)
	}
}

func TestClaimMapperDeniesMissingOrUnknownIdentity(t *testing.T) {
	mapper := mustClaimMapper(t)

	if _, err := mapper.GetClaims(nil); !errors.Is(err, ErrMissingTLSSubject) {
		t.Fatalf("nil auth info error = %v, want ErrMissingTLSSubject", err)
	}
	if _, err := mapper.GetClaims(&authorization.AuthInfo{}); !errors.Is(err, ErrMissingTLSSubject) {
		t.Fatalf("missing TLS subject error = %v, want ErrMissingTLSSubject", err)
	}
	if _, err := mapper.GetClaims(authInfo("")); !errors.Is(err, ErrMissingCommonName) {
		t.Fatalf("missing common name error = %v, want ErrMissingCommonName", err)
	}
	if _, err := mapper.GetClaims(authInfo("untrusted-client")); !errors.Is(err, ErrUnknownIdentity) {
		t.Fatalf("unknown identity error = %v, want ErrUnknownIdentity", err)
	}
	if !mapper.AuthInfoRequired() {
		t.Fatal("AuthInfoRequired() = false, want true")
	}
}

func mustClaimMapper(t *testing.T) *ClaimMapper {
	t.Helper()
	mapper, err := NewClaimMapper("lewo-agent")
	if err != nil {
		t.Fatalf("NewClaimMapper() error = %v", err)
	}
	return mapper
}

func authInfo(commonName string) *authorization.AuthInfo {
	return &authorization.AuthInfo{
		TLSSubject: &pkix.Name{CommonName: commonName},
	}
}
