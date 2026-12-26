# Delivery and operation

Prefix `OPS`. This module describes how the product runs: the runtime shape, the security limits, observability, cost, dependencies and the
restore drill.
Coverage: [`001.md`](../../specs/031-current-state-baseline/coverage/001.md) (rows with `SEC`, `OBS`, `COST`, `DEPENDENCY` and ADR-0006).
The part on the test stand, CI, build and release follows with the coverage of 006, 009, 013, 014, 015 and 016.

The runtime is the crate `backend/crates/api_runtime`: the limits in `src/http/rate_limit.rs`, `src/http/trusted_proxy.rs` and
`src/http/decode_limits.rs`, health in `src/http/health.rs`, the stop sequence in `src/composition/lifecycle.rs`, signals and alerts in
`src/observability/` and the workers in `src/workers/`. The image is built by `deploy/Containerfile`; `deploy/compose.yaml` runs it locally
with PostgreSQL and the collector configured by `deploy/otel/otel-collector.yaml`. The host, TLS proxy, secrets, database backups and
telemetry destination of lewo.app are configured outside this repository. Identity rules are in the identity and access module, database
roles and schemas (LPR-021, LPR-022) in the language profile module.

## Runtime

- **OPS-001**: One image carries the backend binary `api_runtime`, the built web assets and the one-shot programs `migrate`,
  `import_catalogue`, `account_policy_admin` and `knowledge_import`. Its final stage is the distroless `cc-debian13:nonroot` image pinned by
  digest and runs as user 65532; the Compose services of the image run it with a read-only filesystem and a temporary `/tmp`. The backend
  serves the API and the web assets from one origin.
- **OPS-002**: PostgreSQL 19.0 and the OpenTelemetry Collector 0.167.0 run in their own containers, pinned by digest. In
  `deploy/compose.yaml` only the application publishes a port, `127.0.0.1:8080`; the collector receives OTLP over HTTP on port 4318 of the
  private network.
- **OPS-003**: Background work runs as Tokio tasks inside the one process: the profile outbox worker, the experiment analysis worker, the
  retention worker and, when the vocabulary is enabled, the learning outbox worker. Their state is in PostgreSQL. There is no broker, cache
  server, scheduler or second deployable.
- **OPS-004**: `/live` answers while the process runs. `/ready` answers ready only when configuration, PostgreSQL, the migration version,
  the Firebase signing certificates, the key material, the language catalogue and the onboarding feature seed are usable; otherwise it
  names one bounded reason, and `shutting_down` while the process stops.
- **OPS-005**: On termination the process reports not ready, refuses new work, stops worker claims, finishes requests in flight up to a
  timeout and flushes telemetry with a bounded timeout; a collector that is down does not delay the stop beyond that bound.
- **OPS-006**: Migrations run only through the separate program `migrate` under the migration role. The application never migrates at
  startup.

## Security

- **OPS-007**: The application reaches PostgreSQL through separate roles whose rights are limited to the schema of their module (LPR-022);
  the settings refuse two capabilities with the same role or the same URL. Every container of the image runs as a non-root user (OPS-001).
- **OPS-008**: Input ceilings: a bearer token of at most 16 KiB (IDA-001) on every protected route. On the language profile, screen
  resolution and onboarding event routes and on the vocabulary routes, a JSON request body is buffered up to at most 64 KiB, an onboarding
  event envelope is at most 16 KiB and a serialized screen document is at most 256 KiB; strings and collections have the bounds of the
  contract. A JSON body over these ceilings is refused with HTTP 413 `input_limit_exceeded`, not retryable, before schema validation and
  without any change. A vocabulary request body is further limited to 16 KiB: a larger body up to 64 KiB, or a larger body sent without a
  JSON content type, is refused with HTTP 400 `invalid_input`. The account policy routes do not use the 64 KiB check: their body is limited
  to 8 KiB, and a larger acceptance, choices or withdrawal body is refused like any other malformed body, with HTTP 400 `invalid_request`
  (POL-016); no route answers 413 there.
- **OPS-009**: The language profile read and mutation, the screen resolution, onboarding events and every vocabulary route are
  rate-limited per product user and minute: 60 reads, 10 mutations and 60 onboarding events. A vocabulary lookup, list or read counts as a
  read; saving or deleting an entry and confirming a sense count as mutations. Before authentication each abuse scope may send 120 requests
  per minute on these routes and on the account policy routes. The account policy routes never resolve a product user (POL-024), so they
  have their own quotas per verified external identity (issuer and subject) and minute: 60 reads and 10 mutations. The read and the
  synchronization (`GET /api/v1/account-policy` and `POST /api/v1/account-policy/sync`) count as reads; acceptance, choices and withdrawal
  count as mutations. Every limiter is a GCRA with a burst equal to the quota, held in the memory of the process, so a restart starts fresh.
  A request over the limit is refused before its handler with HTTP 429 and `Retry-After`, coded `rate_limit_exceeded` (`rate_limited` on
  vocabulary routes; only `{code}` on account policy routes). A key map holds at most 10,000 abuse scopes and 5,000 users or external
  identities per quota class, idle keys leave after 10 minutes, and a new key is refused while its map is full.
- **OPS-010**: The abuse scope is an HMAC, under a key local to the process, of the IPv4 `/32` or IPv6 `/64` prefix of the client; the raw
  address is not stored. `X-Forwarded-For` is never read. A `Forwarded` header is used only from the configured trusted proxy and only with
  exactly one hop; a malformed one from that peer is refused with HTTP 400.
- **OPS-011**: Audit records are written for mapping creation and mapping conflict (identity audit), ownership denial, profile change and
  operation identifier conflict (profile audit), and unsafe screen fallback and experiment safety stop (onboarding audit). Each module
  writes to its own audit table with bounded, allow-listed details.
- **OPS-012**: Logs, traces, metrics, audit details, outbox events and error bodies carry no bearer token, raw external subject, signing or
  key material, database credential or selected language value; debug output of settings, tokens and connections is redacted.
- **OPS-013**: The modules `identity_access`, `language_profile` and `onboarding` each have an owner export contribution. It returns the
  owner's identity mapping metadata, `LanguageSet` history, operation records and tombstones, assignments, exposures, onboarding events and
  audit records, without trust material and without data of any other user; an unknown owner gets an empty, non-enumerating result. No
  route, command or worker calls these contributions.
- **OPS-014**: The same modules each have a deletion contribution. A valid deletion instruction denies identity access and deletes or
  irreversibly de-identifies that owner's data of OPS-013, leaving every other owner unchanged; an unknown owner is answered as already
  applied without enumeration. No route, command or worker calls these contributions, and the deadlines of 30 days for the active store and
  90 days for backups exist only as settings.
- **OPS-015**: No table of `backend/migrations` stores voice recordings, AI prompts, passwords, parent or teacher links, payment or billing
  data. Passwords stay with Firebase.

## Observability

- **OPS-016**: The application writes structured JSON logs to stdout and sends traces and metrics over OTLP HTTP/protobuf to the collector
  at `LEWO_OTEL_OTLP_ENDPOINT` (default `http://127.0.0.1:4318`). The OpenTelemetry log signal is not used. Export runs on a bounded
  background pipeline; a failing or absent collector never fails a request. Request logs carry the request correlation identifier.
- **OPS-017**: The metric instruments are `lewo.http.requests`, `lewo.http.request.duration_seconds`, `lewo.product.outcomes`,
  `lewo.worker.backlog` and `lewo.account_policy.sync.duration_seconds`, plus the vocabulary and knowledge instruments of the knowledge
  module. They use closed operation classes (authentication, identity resolution, language profile read and mutation, screen resolution,
  onboarding event, the outbox, retention and experiment analysis workers, process shutdown, `/live`, `/ready`, account policy
  synchronization, other) and closed result codes, among them mapping conflict, consent required, validation, exact replay, version
  conflict, document and eligibility fallback, assignment, counted and diagnostic exposure, timing validation, explicit exit, completion,
  derived abandonment and synchronization failure.
- **OPS-018**: Metric labels come only from `operation_class`, `result_code`, `platform`, `schema_version`, `experiment_version`, `variant`,
  `fallback`, `timing_validation`, `event_delivery_reason`, `retry_class`, `outcome`, `result` and `source`. User, subject, event, operation,
  session, assignment, correlation and trace identifiers are never labels; they may appear in logs and traces.
- **OPS-019**: Every identity mapping conflict raises a redacted alert (IDA-014). An alert monitor in the process raises an alert after five
  consecutive synchronization failures, and when fallbacks and errors exceed 5 percent of at least 20 attempts within 24 hours; account policy
  synchronization has its own streak and window. An alert is a warning log record `observability.fault_alert` and an outcome counted with
  its result code. The repository delivers no alert to a person, and its collector configuration exports only to the debug output.
- **OPS-020**: The retention worker deletes onboarding analytics and deduplication records after 90 days and security audit records after
  365 days, compacts expired operations (LPR-019) and removes deleted-identity tombstones after 180 days (IDA-015); a rerun changes nothing
  and is counted. The 60 days for logs and 14 days for traces are settings for the external telemetry store and are not enforced by the
  application.

## Cost

- **OPS-021**: The product calls no AI generation, image generation, speech synthesis, speech recognition, pronunciation assessment or other
  paid per-request AI or media service. The only outbound HTTP client of the backend fetches the Firebase signing certificates.
  `deploy/scripts/verify-zero-ai-media.py` fails when a manifest or lockfile names such a package or provider.
- **OPS-022**: `deploy/cost/feature-cost-inputs.yaml` is a projected monthly envelope for about 1,000 first-year users: 54 USD against the
  ceiling of 100 USD, checked by `deploy/scripts/validate-feature-cost.py`. The cost of the running service is not measured in this
  repository.

## Dependencies

- **OPS-023**: The backend uses the Rust toolchain of `rust-toolchain.toml` with edition 2024, Tokio, Axum and Tower for HTTP, SQLx 0.9 for
  PostgreSQL, `tracing` for logs and OpenTelemetry for traces and metrics; exact versions are in `backend/Cargo.lock`. The web client uses
  the Node.js of `.nvmrc`, Vue 3, TypeScript and Vite, without Pinia or a client router. Build and base images are pinned by digest.

## Restore

- **OPS-024**: `deploy/scripts/restore-test.sh` restores an encrypted `pg_dump` into an isolated PostgreSQL 19.0 database, checks the
  checksum, the major version, integrity and owner isolation, and records the hooks for a recovery point of at most 24 hours and a recovery
  time of at most four hours, without printing secrets or dump contents. Backups of the lewo.app database are not configured in this
  repository.
