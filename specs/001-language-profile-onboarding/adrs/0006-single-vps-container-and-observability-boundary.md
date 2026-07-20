# ADR 0006: Single-VPS Container and Observability Boundary

- **Status**: Accepted
- **Date**: 2026-07-19
- **Decision owners**: Runtime and operations architecture
- **Related requirements**: CL-001, CL-002, FR-OBS-001 through FR-OBS-004,
  FR-COST-001, FR-COST-002, FR-SEC-001 through FR-SEC-007, SC-007, RISK-012
  through RISK-014, Constitution Principles X and XII

## Context and evidence

This feature introduces the first backend and web runtime. It targets a self-managed VPS,
approximately 1,000 first-year users, 25 concurrent onboarding sessions, p95 interactive
screens below two seconds, p99 terminal saves below two seconds, and infrastructure cost
no greater than USD 100 per month. The approved specification requires container-first
delivery, health checks, graceful shutdown, explicit migrations, structured logs,
bounded-cardinality metrics, traces, correlation, alerts, data retention, and backup
restore evidence.

No requirement demonstrates independent scaling or deployment of the Vue assets and Rust
API. Kafka, Redis, Kubernetes, a service mesh, and generalized observability or analytics
platforms would add cost and failure modes without improving the stated workload. Host
provisioning, TLS, secrets, backup credentials, image promotion, and monitoring sinks are
operational concerns and are managed by Ansible outside the application repository.

## Decision

Ship one application deployable image containing the Rust modular-monolith binary and the
compiled, content-hashed Vue assets. A multi-stage build uses pinned Node and Rust builder
images and copies only the binary, static assets, CA certificates, and required runtime
metadata into a minimal production stage. The production process runs as a numeric
non-root user on a read-only filesystem with a writable temporary mount where required.
The Rust process serves same-origin static assets and API routes through Axum/Tower.

Production has three runtime roles on one VPS:

1. the single application container;
2. PostgreSQL 18.4 in its own pinned container with a durable volume and private network;
3. an OpenTelemetry Collector in a pinned container receiving OTLP from the application
   and exporting to the Ansible-configured monitoring destination.

Only the Ansible-managed host reverse proxy is public. It terminates TLS, applies request
body and connection bounds, and forwards to the private application listener. The app
trusts forwarding headers only from that exact configured peer, as defined by ADR 0004.
PostgreSQL and collector ports are never public.

Docker Compose runs the same application, PostgreSQL, and collector images for local
development and integration tests, with local configuration and telemetry sinks. Production
references immutable image digests. The application exposes `/live` for process health and
`/ready` for required trust-key, database, migration-version, and configuration readiness.
It handles termination by refusing new work, completing bounded requests and database
transactions, stopping worker claims, flushing telemetry within a fixed timeout, and
exiting. Migrations run as an explicit one-shot invocation of the same application image
under a migration-owner database role; normal startup never migrates automatically.

### Runtime dependencies

Use Rust 1.97.1 with edition 2024. Pin Tokio 1.51.x LTS for the async runtime, Axum 0.8.9
and Tower 0.5.3 for HTTP composition and middleware, `tower-http` 0.7.0 for bounded HTTP
concerns and static assets, Serde 1.0.228 for adapter serialization, SQLx 0.9.0 for
PostgreSQL, tracing 0.1.44 and `tracing-subscriber` 0.3.23 for structured instrumentation,
OpenTelemetry 0.32.0 and `tracing-opentelemetry` 0.33.0 for traces and metrics. Exact
dependency resolution is captured in `Cargo.lock`.

Build the web application with Node.js 24.18.0 LTS, Vue 3.5.40, TypeScript 6.0.3, Vite
8.1.5, and `@vitejs/plugin-vue` 6.0.8. Vue Composition API and first-party composables are
sufficient for the single onboarding flow; do not add Pinia or a client router without a
measured additional navigation/state requirement. Static asset and TypeSpec build tools
are development dependencies and do not enter the production image.

Tokio supplies the bounded outbox and retention worker loops inside the one process.
PostgreSQL remains their durable state; a process restart resumes unclaimed work. There is
no second worker deployable, broker, cache server, or scheduler. Multiple application
replicas require a new capacity/availability decision because rate limits and ingress
topology would change.

### Observability and retention

The application writes redacted structured JSON logs to stdout and emits traces and
bounded-cardinality metrics via OTLP to the local collector. Tracing spans carry
correlation identifiers in access-controlled data, while user, subject, session, event,
operation, assignment, and trace identifiers never become metric labels. OpenTelemetry
Rust log signal maturity is not relied on; JSON stdout remains the authoritative
application-log transport. Export failure never fails a product request and is itself
measured locally.

Signals cover the operations listed in FR-OBS-002, including authentication classes,
policy decisions, mapping conflict, latency/error rate, fallback, assignment, counted and
diagnostic exposure, timing rejection reason, event delay, explicit exit, completion and
abandonment association, validation, operation replay/reuse/expiry, version conflict,
worker backlog, and synchronization failure. Every mapping conflict alerts immediately.
The monitoring configuration alerts on five consecutive synchronization failures or more
than 5 percent fallback/errors across at least 20 attempts in 24 hours.

Ansible configures storage so application logs expire after 60 days, traces after 14 days,
onboarding analytics/deduplication after 90 days, and security audit records after 365
days. These values come from one central production lifecycle configuration rendered into
application, database-retention worker, backup, and monitoring settings. No selected
language values, bearer tokens, raw external subjects, raw network addresses, or trust
material enter logs, traces, metrics, or error bodies.

### VPS operations, backup, and cost

Ansible outside this repository owns OS hardening, firewall rules, the TLS reverse proxy,
container runtime, immutable image-digest promotion, secrets and key rotation, database
volumes/roles, lifecycle configuration, telemetry destination, backup credentials, restore
automation, and rollback inventory. The application repository owns the `Containerfile`,
Compose topology used for development/integration, runtime configuration schema, and
health/migration behavior—not production host credentials or playbooks.

PostgreSQL receives one encrypted logical full backup every 24 hours. Backups are sent to
off-host object storage under a separate credential and encryption key, retained no more
than 90 days, and verified by checksum. This establishes an RPO of at most 24 hours and a
tested RTO target of at most four hours at the approved data scale. A restore into an
isolated environment is exercised quarterly, validates migration version plus identity,
profile, operation, assignment, and exposure invariants, and records measured recovery
time. Point-in-time WAL archiving is not added until an approved RPO below 24 hours or
measured recovery need justifies its operational cost.

Monthly review records VPS, off-host backup, and telemetry storage/egress cost against the
USD 100 ceiling. The application has no paid per-request AI, media, speech, image, or
analytics API. Capacity tests run the approved 25-session workload and record p95 screen
interactivity and p99 save terminal time before rollout and after material runtime or
database changes.

## Dependency rationale

Tokio, Axum, Tower, Serde, SQLx, tracing, and OpenTelemetry are direct, conventional Rust
building blocks for requirements already present; they avoid a custom framework. Vue 3,
TypeScript, and Vite provide a small typed web build with native accessibility ownership.
The collector decouples stable OTLP application instrumentation from the operator's
retention sink and permits sink replacement without an application release. One combined
application image avoids a separate web server deployment while keeping PostgreSQL and
telemetry state out of the app container.

All base images and dependency locks are pinned and scanned. Secrets are mounted or
injected at runtime by Ansible and are excluded from build arguments, image layers,
Compose defaults, logs, and repository files.

## Alternatives considered

- **Separate API and web containers**: rejected because there is no independent scale or
  release requirement and same-origin serving reduces proxy/CORS/configuration surface.
- **Installing Node or build tools in the production image**: rejected because compiled
  assets are immutable and the extra tools enlarge the attack surface.
- **A standalone worker service**: rejected because bounded polling loops share the same
  deployment and PostgreSQL durability; no independent scaling evidence exists.
- **Kubernetes or a service mesh**: rejected because one VPS and one application replica
  do not need orchestration complexity and must remain within the cost target.
- **Redis, Kafka, or an external job platform**: rejected because PostgreSQL outbox and
  locking satisfy delivery and concurrency requirements at the measured scale.
- **Application-managed TLS and public database ports**: rejected because a single hardened
  ingress and private service network provide clearer least-privilege boundaries.
- **Automatic startup migrations**: rejected because rollback and multi-step compatible
  migrations require a reviewed, explicit deployment action.
- **Only local backups**: rejected because VPS or volume loss would destroy both primary
  and recovery copies.
- **WAL/PITR from day one**: rejected because the approved 24-hour RPO and small data set
  are met by daily off-host backups; the extra continuous archive has no stated need.

## Consequences

- Backend and web release atomically as one digest and share one origin.
- A web-only correction currently requires rebuilding the application image, an acceptable
  tradeoff at the projected scale.
- A single VPS is an acknowledged availability domain; the specification sets no higher
  availability target. Restore evidence, immutable images, and external backups bound
  recovery.
- PostgreSQL and the collector remain separate stateful/support containers, while there is
  only one product application deployable.
- Ansible changes are coordinated outside this repository through documented configuration
  keys and image digests.
- Observability sink replacement is operationally reversible because the application emits
  stable JSON/OTLP rather than vendor-specific SDK calls.

## Risks and mitigations

- **Single-host failure**: daily encrypted off-host backup, quarterly restore tests,
  immutable images, reproducible Ansible provisioning, and the four-hour RTO target.
- **Rollback cannot read new data**: migrations are expand/contract, image compatibility is
  tested, and writes pause before rollback when the prior digest cannot safely interpret
  accepted state.
- **Secrets leak through images or telemetry**: runtime-only injection, non-root/read-only
  execution, secret scanning, redaction tests, and explicit forbidden fields.
- **Telemetry outage harms product traffic**: bounded non-blocking exporters and local
  failure counters; no request waits for a remote observability sink.
- **Unbounded metric cardinality or retention cost**: allowlisted labels, CI/operational
  cardinality checks, central lifecycle values, and monthly cost reporting.
- **Performance misses the two-second thresholds**: production-like container and
  PostgreSQL load tests at 25 sessions, query spans, database lock metrics, compressed
  hashed assets, and a rollout gate on measured p95/p99.
- **Image supply-chain risk**: immutable base/image digests, lockfiles, dependency and
  vulnerability scanning, minimal runtime content, and reviewed upgrades.
- **Proxy trust misconfiguration**: the private app listener, firewall, exact peer
  allowlist, readiness configuration validation, and spoofed-forward-header tests.

## Constitutional compliance

This decision implements Principles V, IX, X, XI, XII, XIII, and XIV. Every backend
process is a non-root multi-stage image with health and graceful-shutdown behavior,
migrations are explicit, production digests are immutable, and structured telemetry and
cost accountability are designed in. The deployment unit, PostgreSQL/collector
infrastructure, external Ansible boundary, backup policy, and production dependencies are
recorded here as required by Principle XIV. It introduces none of the constitution's
prohibited infrastructure without evidence.

## Reversal and migration

Application rollback deploys the previous immutable digest only after its contract and
database compatibility checks pass. Expand/contract migrations keep the old reader valid
during the rollback window; if they do not, writes are disabled while the database is
restored or forward-fixed. Static assets roll back with the same digest, avoiding API/UI
skew.

If measured traffic or availability later requires multiple replicas, first centralize or
prove ingress rate-limit semantics, ensure every worker is safe under concurrent claims,
move mutable state entirely out of containers, and add a separate accepted infrastructure
ADR with cost and failure testing. If independent web deployment becomes necessary, split
the asset stage into its own digest while retaining same-origin ingress and TypeSpec
compatibility fixtures. The combined image remains the rollback target until both new
deployables have passed coordinated deployment and rollback rehearsal.

Changing PostgreSQL major version uses a tested backup/restore or replication migration
with invariant comparison and a retained rollback copy. Changing the monitoring sink
requires only Ansible collector configuration and retention/alert verification; the
application's JSON/OTLP boundary remains unchanged.
