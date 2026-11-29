# LEWO Temporal Server

`github.com/artem-alekseenko/lewo/agent-orchestration/temporal-server` is a
small wrapper around the exact Temporal Server module
`go.temporal.io/server@v1.32.2`. It does not fork or patch Temporal.

The frontend requires mTLS. The ClaimMapper derives a LEWO identity from the
client certificate CommonName, and the Authorizer applies a minimal API
allowlist for that identity and `LEWO_TEMPORAL_NAMESPACE`.

With ClaimMapper + Authorizer enabled, production config starts
`internal-frontend` and uses internode TLS so history/matching/system-worker
traffic does not hit the external frontend ClaimMapper path
(Temporal v1.32.2 recommended topology).

| Certificate CN | Permission |
| --- | --- |
| `lewo-orchestration`, `lewo-workspace`, `lewo-executor`, `lewo-validation`, `lewo-report-validator`, `lewo-reviewer`, `lewo-commit` | Worker task-polling and response APIs only; `GetSystemInfo` with empty namespace |
| `lewo-operator` | Trusted workflow start, signal, query, history, cancel, and list APIs; `GetSystemInfo` with empty namespace |
| `lewo-temporal-admin` | Temporal system administrator |

Unknown, missing, and non-mTLS identities are rejected. Worker and operator
identities are constrained to the configured namespace for namespace-scoped APIs.
Only the gRPC Health/Check API remains available without claims. LEWO does
**not** treat `GetSystemInfo` as an anonymous health check (stricter than stock
Temporal `IsHealthCheckAPI`).

## Run

Provide a Temporal configuration file and set the namespace explicitly:

```sh
export LEWO_TEMPORAL_NAMESPACE=lewo-agent-production
export TEMPORAL_SERVER_CONFIG_FILE_PATH=/etc/temporal/config/production.yaml
# or: --config-file=/etc/temporal/config/production.yaml
go run ./cmd/lewo-temporal-server
```

The canonical config env key for `go.temporal.io/server@v1.32.2` is
`TEMPORAL_SERVER_CONFIG_FILE_PATH` (`config.EnvKeyConfigFile`). Do not use
`TEMPORAL_CONFIG_FILE` / `TEMPORAL_CONFIG_PATH`.

SQL passwords are loaded via `passwordCommand` invoking
`/usr/local/bin/lewo-read-secret` against a mounted secret file. The password
must not appear in the config file or the Temporal process environment.

## Container images

Build from digest-pinned bases (golang 1.26.4 + distroless nonroot UID/GID
**65532**):

```sh
docker build -t lewo-temporal-server:1.32.2 .
```

Production Compose must use this custom `lewo-temporal-server` image (ideally
digest-pinned after controlled build). It must not run stock
`temporalio/server` (noopAuthorizer).

- Wrapper dependency: `go.temporal.io/server@v1.32.2`
- Admin tools: `temporalio/admin-tools:1.32.2@sha256:4a95866efba29d7e17ab012df5232795e8b0ad0f7d5f9d1ec4df321f7792a754`
- Runtime identity: `65532:65532` (distroless nonroot)

## Verification

```sh
GOTOOLCHAIN=go1.26.4 go test ./...
GOTOOLCHAIN=go1.26.4 go vet ./...
```

Includes Authorizer matrix tests and `config.Load` + `Validate` against the
Ansible-rendered production config (no password literals).

This module supplies authorization only. PostgreSQL provisioning, certificate
issuance/rotation, firewalling, backups, and the single-VPS/non-HA decision
remain deployment concerns.
