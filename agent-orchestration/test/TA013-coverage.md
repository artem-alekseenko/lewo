# TA013.1 / TA013.2 — Production containment coverage

This file distinguishes what is **executable** versus what remains
**deliberately deferred** inside the TA013 roadmap phase (TA013.3).

TA013 remains one roadmap phase. This pass does **not** mark TA013 complete.

## Executable in TA013.1 (substrate)

| Concern | Status | Evidence |
| --- | --- | --- |
| Production runtime mode (`LEWO_RUNTIME_MODE`) | **executable** | `ta013-unit.test.ts` |
| Production capability-root validation (per Worker) | **executable** | `ta013-unit.test.ts`, `runtime/capability-roots.ts` |
| Role capability config isolation | **executable** | role `*RuntimeConfig` types + `ta013-unit.test.ts` |
| Artifact multi-root read/write authority | **executable** | `FilesystemArtifactStore` + `ta013-unit.test.ts` |
| Multi-root missing-vs-corrupt (fail closed) | **executable** | `ta013-unit.test.ts` |
| Private Git object DB TreeRevision measurement | **executable** | `git-workspace.ts` + `ta013-unit.test.ts` |
| Snapshot without common-object persistence | **executable** | `measureAndArchiveWorktreeTree` + `ta013-unit.test.ts` |
| Worktree add/remove metadata mutation inventory | **executable** | `ta013-unit.test.ts` |
| mTLS config/factory + exact key modes | **executable** | `runtime/temporal-connection.ts` + `ta013-unit.test.ts` |
| Shared connection bypass regression | **executable** | `ta013-unit.test.ts` |
| Fail-closed startup config | **executable** | loaders fail before `Worker.create` / client connect |
| Preserved TA001–TA012 behavior | **executable** | existing unit/integration/replay suites |

## Executable in TA013.2 (OS/network enforcement — correction pass)

| Concern | Status | Evidence |
| --- | --- | --- |
| Ansible roles/playbooks (example inventory) | **executable** | `deploy/ansible/` + `ansible-playbook --syntax-check` |
| Authoritative Ansible/Jinja render (no regex helper) | **executable** | `playbooks/render-production.yml` + fixture drift tests |
| Global capability-root map validation | **executable** | `capability_map_validate.py` + unittest negatives |
| Unix users/groups (locked system identities) | **coded** | `tasks/users.yml` (apply requires operator) |
| Capability DAC access+default ACLs | **executable / privileged** | `tasks/directories.yml` + `test/ta013-2-dac-proof.sh` |
| Idempotency owner-only (negative DAC) | **executable / privileged** | DAC proof + `role_acl.yml` owner-only list |
| Git DAC independent of BindPaths | **coded / privileged** | `tasks/git_dac.yml` + layered OS/app authority (not OS target-ref-only) |
| Target-ref lexical + Git validation | **executable** | `git_target_ref_validate.py` + `test_git_target_ref_validate.py` + `ta013-2-git-ref-safety.sh` (preflight via `ansible.builtin.script`) |
| Ancestor symlink fail-closed | **executable** | packed-only + `.git/refs`/`logs` symlink + missing descendants; nested `release/` parent symlink |
| No empty loose target invent | **executable** | packed-only accepted; missing/symlink/corrupt fail closed |
| Node arch pin selection | **executable** | `resolve_node_pins.yml` → `node_effective_*`; x86_64 + arm64 coverage |
| systemd units / RestrictNamespaces per role | **executable** | rendered fixtures + `ta013-2-unit.test.ts` |
| Structured TLS manifest (no suffix heuristics) | **executable** | `vars/tls_manifest.yml` + `tasks/tls_material.yml` |
| `lewo_enable_services=false` start/restart gate | **executable** | readiness/handlers `when:` + unit regression |
| Real readiness dependency graph | **executable** | `lewo-temporal-ready.target` Requires/After |
| Network policy persistence oneshot | **executable** | `lewo-agent-network-policy.service` |
| Provider child bubblewrap sandbox | **executable** | `runtime/provider-sandbox.ts` + `ta013-2-unit.test.ts` |
| Model egress Option 1 direct nft (fail closed default) | **executable** | nft template; empty allowlist; no pretend proxy |
| Custom ClaimMapper + Authorizer | **executable** | `temporal-server/internal/authz` `go test ./...` |
| Namespace-less GetSystemInfo classification | **executable** | authorizer tests (stricter than stock health-check) |
| Temporal config.Load + Validate | **executable** | `internal/configload` against rendered config |
| passwordCommand + `lewo-read-secret` (no env password) | **executable** | server-config + distroless helper binary |
| internal-frontend + internode TLS topology | **executable** | server-config + wrapper starts IFE service |
| Core + visibility schema (admin-tools 1.31.2) | **coded** | Compose `schema` service |
| Namespace bootstrap via admin-tools mTLS | **coded** | `namespace-bootstrap.sh` (not distroless exec) |
| Custom image digest-pinned bases | **executable** | Dockerfile digests + pins.yml |
| Deployment preflight | **coded** | `tasks/preflight.yml` |
| Disposable Docker/mTLS smoke | **optional** | `test/ta013-2-docker-smoke.sh` (PASS or UNEXECUTED) |
| Live VPS apply | **not done** | requires separate explicit operator action |

## Deliberately deferred to TA013.3

| Concern | Deferred to |
| --- | --- |
| backup/restore | TA013.3 |
| retention timers | TA013.3 |
| metrics/log shipping | TA013.3 |
| alerting integration | TA013.3 |
| Temporal upgrade automation | TA013.3 |
| application release rollback automation | TA013.3 |
| replay-gated automatic production deployment | TA013.3 |
| RPO/RTO operational validation | TA013.3 |

## Security model (Temporal)

```text
mTLS authenticates transport / client certificate
+
ClaimMapper derives trusted identity / claims from certificate DN
+
Authorizer restricts API calls (Worker / Operator / Admin allowlists)
```

Distinct mTLS certificates alone do **not** provide Temporal authorization.
Stock upstream `noopAuthorizer` is **forbidden** in LEWO production.

Pinned Temporal Server package: `go.temporal.io/server@v1.31.2` via
`agent-orchestration/temporal-server` wrapper image `lewo-temporal-server:1.31.2`
built from digest-pinned golang + distroless bases (UID/GID 65532).

## Notes

- Single VPS topology is explicitly **non-HA**.
- Workers run as independent systemd Unix identities; Temporal + dedicated
  Temporal PostgreSQL remain containerized infrastructure.
- Production namespace is an Ansible variable (not `lewo-agent-dev`).
- Model provider egress defaults to fail-closed until approved
  `lewo_model_egress_ipv4` / `lewo_model_egress_ports` are supplied.
- No TA001–TA012 durable Workflow / Event History contracts were changed.
