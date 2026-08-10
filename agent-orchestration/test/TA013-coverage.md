# TA013 — Production containment + lifecycle coverage

This file distinguishes what is **accepted as repository implementation**
versus what remains **operator-bound** / **live-evidence** after
TA013.1 / TA013.2 / TA013.3.

**TA013.1 / TA013.2 / TA013.3 are accepted as implementation** (human-approved
baseline through HEAD `bb35b1c` / production lifecycle recovery). Live VPS
apply has **not** been performed. Live/operator deployment-readiness evidence
remains separate from implementation acceptance.

**`RTO <= 4h` remains a target** until a real Temporal+mTLS recovery drill
PASSes. PostgreSQL restore-drill PASS alone does not demonstrate that RTO.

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

## Executable in TA013.2 (OS/network enforcement)

| Concern | Status | Evidence |
| --- | --- | --- |
| Ansible roles/playbooks (example inventory) | **executable** | `deploy/ansible/` + `ansible-playbook --syntax-check` |
| Authoritative Ansible/Jinja render (no regex helper) | **executable** | `playbooks/render-production.yml` + fixture drift tests |
| Global capability-root map validation | **executable** | `capability_map_validate.py` + unittest negatives |
| Unix users/groups (locked system identities) | **coded** | `tasks/users.yml` (apply requires operator) |
| Capability DAC access+default ACLs | **executable / privileged** | `tasks/directories.yml` + `test/ta013-2-dac-proof.sh` |
| Idempotency owner-only (negative DAC) | **executable / privileged** | DAC proof + `role_acl.yml` owner-only list |
| Git DAC independent of BindPaths | **coded / privileged** | `tasks/git_dac.yml` + layered OS/app authority |
| Target-ref lexical + Git validation | **executable** | `git_target_ref_validate.py` + proofs |
| Node arch pin selection | **executable** | `resolve_node_pins.yml` |
| systemd units / RestrictNamespaces per role | **executable** | rendered fixtures + `ta013-2-unit.test.ts` |
| Structured TLS manifest (no suffix heuristics) | **executable** | `vars/tls_manifest.yml` + `tasks/tls_material.yml` |
| `lewo_enable_services=false` start/restart gate | **executable** | readiness/handlers `when:` + unit regression |
| Real readiness dependency graph | **executable** | `lewo-temporal-ready.target` Requires/After |
| Network policy persistence oneshot | **executable** | `lewo-agent-network-policy.service` |
| Provider child bubblewrap sandbox | **executable** | `runtime/provider-sandbox.ts` + `ta013-2-unit.test.ts` |
| Model egress Option 1 direct nft (fail closed default) | **executable** | nft template; empty allowlist |
| Custom ClaimMapper + Authorizer | **executable** | `temporal-server/internal/authz` `go test ./...` |
| Core + visibility schema (admin-tools 1.31.2) | **coded** | Compose `schema` service |
| Namespace bootstrap via admin-tools mTLS | **coded** | `namespace-bootstrap.sh` (fail-closed retention) |
| Custom image digest-pinned bases | **executable** | Dockerfile digests + pins.yml |
| Deployment preflight | **coded** | `tasks/preflight.yml` |
| Disposable Docker/mTLS smoke | **optional** | `test/ta013-2-docker-smoke.sh` (PASS or UNEXECUTED) |
| Live VPS apply | **not done** | requires separate explicit operator action |

## TA013.3 (lifecycle / recovery) — accepted as implementation

| Concern | Status | Evidence |
| --- | --- | --- |
| Recovery model + RPO≤24h / RTO≤4h (NON-HA) | **executable** | `src/lifecycle/recovery-model.ts` + `ta013-3-unit.test.ts` |
| Canonical backup manifest + byte verification | **executable** | `backup-manifest.ts` + unit tests |
| Complete recovery-set contract (cap classes + git + dump) | **executable** | `assertCompleteRecoverySet` + unit tests |
| restic pin + arch checksums (no creates: bypass) | **executable** | `tasks/restic_install.yml` + unit test |
| Backup fail-closed without backend secrets | **executable** | `backup.sh --dry-run-config-check` |
| Backup quiesce fail-closed + prior-active restore | **executable** | `quiesce.ts` + `lib.sh` + unit tests |
| Backup RPO schedule bound (≤24h with margin) | **executable** | twice-daily timer + `backupScheduleSatisfiesRpo` |
| Encrypted off-host restic upload + check | **coded / operator-bound** | requires `LEWO_BACKUP_ENABLED` + RESTIC_*_FILE secrets |
| Restore explicit playbook (not convergence) | **coded** | `playbooks/restore.yml` + `restore.sh` |
| PostgreSQL restore drill (real dump → destroy → restore-only) | **executable privileged** | `restore-drill.sh` reports `Postgres recovery drill: PASS\|UNEXECUTED` |
| Temporal+mTLS recovery drill | **UNEXECUTED until disposable Temporal+mTLS stage runs** | separate line from Postgres; monthly RTO incomplete without it; `RTO <= 4h` remains a target until that drill PASSes |
| Production restore ≠ monthly drill evidence | **coded** | separate `restore-evidence/` vs `restore-drill/` |
| Destructive restore authority reapplication sequence | **executable playbook** | `playbooks/restore.yml`: phase-1 `--data-only` → ownership/TLS/secrets/validators/typed compatibility → `authority-reapplication.json` bound to phase-1 digests → phase-2 `--resume-after-authority` (no data restore repeat) under one operator transaction lease |
| Exhaustive Temporal enumeration | **executable** | paginated contract + fail-closed hard-cap when CLI lacks page tokens; incomplete ⇒ replay/retention refuse |
| Commit-needed retention authority | **executable** | derived from TA011/TA012 Event History terminals (not caller `commitAuthorityRequired`) |
| Retention systemd ExecStart | **executable** | `retention.sh --execute --restic-forget` behind `ConditionPathExists=.../retention/enabled` |
| Temporal Prometheus scrape topology | **coded** | container `0.0.0.0:8000`; Compose publishes `127.0.0.1:8000:8000` only |
| Git non-bare restore path correctness | **executable** | repository-meta + restore/drill proofs |
| Temporal namespace retention 30d fail-closed | **coded** | `namespace-bootstrap.sh.j2` (no `\|\| true`) |
| ExecutionScopeKey mapping from Temporal history input | **executable** | Workflow-type-aware: RunTask→own scope; CommitTask→SOURCE RunTask scope (`scope-mapping.ts`) |
| Authoritative Temporal `closedAtUtc` for closed scopes | **executable** | list/describe close time; missing/malformed fail closed; never invent placeholder dates |
| Local closed-scope retention 37d + derived deletes | **executable** | `retention.ts` execute path + unit tests |
| Durable ScopeRetentionAuthorityLedger (30d→37d bridge) | **executable** | ledger survives Temporal expiry; ReadyForCommit hold; terminal prune after successful retention; SnapshotObject GC; backup member |
| Commit authority evidence (asymmetric history expiry) | **executable** | discriminated evidence; CommitTask sourceFirstExecutionRunId; commit-only may clear durable hold |
| Atomic shared maintenance ownership | **executable** | single `maintenance.lock` O_EXCL; `holderKind=process\|operator_transaction`; renew vs stale-clear TOCTOU |
| PostgreSQL fail-fast + Model B DB dumps | **executable** | `ON_ERROR_STOP=1`; fresh `DROP`+`CREATE` reconstruction; no global roles; exact cap/git atomic swap; stale_restore_test negative |
| Nonempty namespaces without mapping ⇒ retain-all fail-closed | **coded** | fail-closed retain-all when mapping/close-time ambiguous |
| SnapshotObject GC from canonical storage (not JSON authority) | **executable** | `enumerateCanonicalSnapshot*` + unit tests |
| restic forget keep 7/5/12 after integrity gate | **executable** | `mayResticForgetPrune` + retention.sh |
| Maintenance lock (boot_id + pid + TOCTOU) | **executable** | unified `maintenance.lock` (no `.transaction` sidecar) + unit tests |
| Production lock fallback forbidden | **executable** | `mayUseLockFallback` + `lib.sh` |
| Fresh operation-scoped replay gate (never SHA attestation cache) | **executable** | `deploy-gate/attempts/<operationId>/` + canonical `deploy-gate/last-attempt.json` |
| Switch binds independently derived corpus digest/count | **executable** | `expected-corpus.json` from actual replay dir; never read expected from attestation |
| Temporary live/combined histories deleted after gate | **executable** | PASS/FAIL cleanup; attestation metadata retained only |
| Live Temporal corpus acquisition + bound replay | **executable** | `temporal-corpus.ts` + `replay-gate.sh` + unit tests |
| Real pinned admin-tools CLI adapter smoke | **executable privileged (separated)** | flag surface / fake-runner parser / live adapter reported separately |
| Typed attestation validation (no grep pass) | **executable** | `validateDeployGateAttestation` |
| Immutable release identity + content digests | **executable** | Option B: always `npm ci --omit=dev` before check/replay; `node_modules` excluded from digest |
| Release prune by chronology (not SHA lexical) | **executable** | `listReleaseCandidatesForPrune` + chronology |
| Transactional deploy via one helper | **coded** | `app_release.yml` → `deploy-release.sh` |
| Post-switch Temporal + 7 structured poller health before SUCCESS | **coded** | shared `parse-poller-presence` for deploy/rollback/probe |
| Explicit rollback with fresh live corpus | **coded** | `rollback-release.sh` |
| Compose runtime-images.env via `--env-file` wrapper | **executable** | `lewo-compose.sh` / `lewo_compose` + compose env test |
| Controlled Temporal upgrade (one patch/minor hop per invocation) | **executable** | multi-hop `--steps` removed; `1.31→1.33` rejected |
| Poller evidence producer + freshness (boot/generation) | **coded** | synchronous Temporal query each metrics collection; bootId/generation invalidate stale evidence |
| Dead-man metrics match alerts | **executable** | timestamp + age metrics; alerts.yml aligned |
| Lifecycle systemd timers hardened | **executable** | rendered fixtures under `deploy/production/systemd/` |
| `lewo_enable_services=false` preserved | **executable** | lifecycle timer starts gated; handlers unchanged |
| Off-host production backup backend | **operator-bound** | not configured by this pass |
| Live VPS apply | **not done** | no real host mutation in this pass |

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

Pinned restic: `0.18.1` with architecture-specific sha256 (no self-update).

## Notes

- Single VPS topology is explicitly **non-HA**. Backup is restore durability
  under host loss — **not** HA/failover.
- Worker/process restart recovery remains Temporal's normal path.
- Complete VPS loss requires encrypted off-host restore (RPO/RTO apply).
- Host-loss alerting requires the **off-host** dead-man observer.
- Workers run as independent systemd Unix identities; Temporal + dedicated
  Temporal PostgreSQL remain containerized infrastructure.
- Production namespace is an Ansible variable (not `lewo-agent-dev`).
- Model provider egress defaults to fail-closed until approved
  `lewo_model_egress_ipv4` / `lewo_model_egress_ports` are supplied.
- No TA001–TA012 durable Workflow / Event History contracts were changed.
- Restore, rollback, and Temporal upgrade are **explicit operator playbooks**,
  never ordinary Ansible convergence.
- Do not mark lifecycle items **executable** if only a pure planner or
  synthetic archive smoke exists without operational boundary tests.
- Do **not** call production retention executable when Temporal enumeration is
  ambiguous or `closedAtUtc` / Workflow-type mapping fails — those paths remain
  fail-closed retain-all (zero mutations).
- With Workflow-type-aware mapping + Temporal close-time authority, ordinary
  nonempty namespaces containing retained closed RunTask/CommitTask executions
  can produce authoritative protected scopes (not unconditional retain-all).
- PostgreSQL restore drill PASS does **not** imply Temporal+mTLS recovery PASS.
  Until Temporal+mTLS recovery is PASS, `RTO <= 4h` is a target, not empirically
  demonstrated RTO evidence.
- **TA013 implementation is accepted.** Live VPS apply and empirical RTO
  demonstration remain separate operator evidence, not blockers for the
  post-TA013 design baseline.
