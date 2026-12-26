# Delivery and operation

Prefix `OPS`. This module describes how the product runs: the runtime shape, the security limits, observability, cost, dependencies, the
restore drill, the test stand, CI, the image build, the image checks, the release to lewo.app and the closed preview.
Coverage: [`001.md`](../../specs/031-current-state-baseline/coverage/001.md) (rows with `SEC`, `OBS`, `COST`, `DEPENDENCY` and ADR-0006),
[`006.md`](../../specs/031-current-state-baseline/coverage/006.md), [`009.md`](../../specs/031-current-state-baseline/coverage/009.md),
[`013.md`](../../specs/031-current-state-baseline/coverage/013.md), [`014.md`](../../specs/031-current-state-baseline/coverage/014.md),
[`015.md`](../../specs/031-current-state-baseline/coverage/015.md) and [`016.md`](../../specs/031-current-state-baseline/coverage/016.md).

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
  event envelope is at most 16 KiB and a serialized screen document has the limit of ONB-011; strings and collections have the bounds of
  the contract. A JSON body over these ceilings is refused with HTTP 413 `input_limit_exceeded`, not retryable, before schema validation and
  without any change. A vocabulary request body is further limited to 16 KiB: a larger body up to 64 KiB that passes the checks above, or a larger body sent without a
  JSON content type, is refused with HTTP 400 `invalid_input`. The account policy routes do not use the 64 KiB check: their body is limited
  to 8 KiB, and a larger acceptance, choices or withdrawal body is refused like any other malformed body, with HTTP 400 `invalid_request`
  (POL-016); no route answers 413 there.
- **OPS-009**: The language profile read and mutation, the screen resolution, onboarding events and every vocabulary route are
  rate-limited per product user and minute: 60 reads, 10 mutations and 60 onboarding events. A vocabulary lookup, list or read counts as a
  read; saving or deleting an entry and confirming a sense count as mutations. Each abuse scope may also send 120 requests per minute.
  On these routes this check follows authentication, so a request refused by authentication does not reach it; on the account policy routes
  it comes before authentication. The account policy routes never resolve a product user (POL-024), so they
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

## Test stand

`test.lewo.app` is the non-production stand on which features are checked. Its files are in `deploy/isolated-test/`. Operator procedures
stay in the runbooks: [deployment to the stand](../../deploy/isolated-test/release-runbook.md) and
[preparation of the host](../../deploy/isolated-test/ansible/README.md). The host, DNS, the certificate and the Firebase project `lewo-test`
are configured outside this repository. The document origin of the stand is bound by POL-014.

- **OPS-025**: The stand runs the image of the `production` target of `deploy/Containerfile` built with `VITE_FIREBASE_PROJECT_ID=lewo-test`,
  `VITE_FIREBASE_AUTH_DOMAIN=lewo-test.firebaseapp.com` and `VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT=lewo-test`. The image is published to the
  private package `ghcr.io/artem-alekseenko/lewo-isolated-test-stand` with the commit as tag and as OCI revision label, and the stand runs it
  only by digest.
- **OPS-026**: The Compose project `lewo-isolated-test-stand` of `deploy/isolated-test/compose.yaml` has its own PostgreSQL volume and its own
  bridge network `172.31.206.0/24`, whose gateway `172.31.206.1` is the trusted proxy peer. Its only host publication is `127.0.0.1:18080`;
  PostgreSQL and the collector have no host port. The application sets the context `lewo-test`, the Firebase project `lewo-test` and the
  issuer `https://securetoken.google.com/lewo-test`, and no service sets `LEWO_GUIDED_AUTH_COMPOSITION`.
- **OPS-027**: The database passwords of the stand are operator-owned files of mode `0600` that are not mounted into a container. The four
  HMAC files of 32 bytes are owned by `65532:65532` with mode `0600` and no ACL, in a key directory of mode `0700` that is mounted read-only
  at `/run/lewo/keys` on the application only. Provisioning refuses another directory and never rewrites existing secret bytes.
- **OPS-028**: The nginx site of `test.lewo.app` proxies only `127.0.0.1:18080` and uses the certificate lineage `test.lewo.app`. It
  removes an inbound `X-Forwarded-For` and writes exactly one `Forwarded` element, limits a body to 64 KiB and header buffers to four of
  32 KiB, has finite timeouts and allows 256 connections per server, 32 per client address and 64 to the application.
- **OPS-029**: A push to the branch `test` builds and publishes the image of OPS-025. When the commit is still the tip of `test`, the digest
  and the revision are sent over SSH to a forced command on the host. The command checks that the image has the digest, the revision label,
  user `65532:65532` and no database URL or HMAC path in its environment, then checks the host configuration, starts PostgreSQL, runs
  `migrate`, the login roles and the catalogue import, starts the collector and the application, and requires `/live` and `/ready` on
  `127.0.0.1:18080`; an unhealthy application is stopped. The workflow then requires HTTP 200 from `https://test.lewo.app/`. Deployments run
  one at a time, and the result is sent to Telegram.
- **OPS-030**: A web build with `VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT=lewo-test` and `VITE_FIREBASE_PROJECT_ID=lewo-test` links only legal
  sources under `https://test.lewo.app/legal/`, shows next to each linked document the text that it is a non-production test draft, and
  emits synthetic draft pages under `/legal/`. A production build links only sources under `https://lewo.app/legal/`; any other pair of
  values links no document and emits no draft page.
- **OPS-031**: The legal registry of the stand starts empty: the migrations insert no document. Approved-as-test-only documents with sources
  under `https://test.lewo.app/legal/` are inserted by an operator into the stand database only. They are not production legal approval,
  and a process bound to the production origin never selects them.
- **OPS-032**: The test composition `LEWO_GUIDED_AUTH_COMPOSITION=test` replaces Firebase verification by one exact synthetic bearer and
  starts only on a loopback address. With the context `lewo-test` the process refuses to start when this variable is present, also when it
  is blank.

## CI

CI is `.github/workflows/ci.yml` with the image checks of `.github/workflows/check-image.yml`. When and how to run it is in the
[release runbook](../../deploy/ansible/production-image-release.md).

- **OPS-033**: A pull request runs the commit message check, the dependency checks of OPS-037 and the image checks of OPS-043 to OPS-046,
  unless it changes only `docs/` and Markdown files other than `deploy/SECURITY_SCAN_POLICY.md`. A push to `main` runs the commit message
  check and the release of OPS-053. A tag push runs the dependency and image checks. A push to another branch runs no CI. A newer run for
  the same pull request or branch cancels the older one; a run for `main` is never cancelled.
- **OPS-034**: A manual run with blank `revision`, `source_run` and `source_attempt` runs the full suites on the selected ref: contract
  regeneration with drift and untracked output check, `cargo fmt --check`, Clippy on all targets and features with warnings as errors, the
  architecture tests, the Rust workspace tests with all features, the web typecheck, unit and contract tests, and the quickstart filter
  discovery. The long load and timing tests run only when `load_tests` is set.
- **OPS-035**: `deploy/scripts/verify-quickstart-filters.sh --list` fails when an authoritative filter selects no test, selects a test by a
  substring collision or matches more than one leaf prefix; `--run` runs the filtered suites locally.
- **OPS-036**: The commit message check of OPS-033 also runs `scripts/node-update --check`, which fails when a derived Node.js pin disagrees
  with the exact version in `.nvmrc`.
- **OPS-037**: `deploy/scripts/dependency-advisories.sh` fails on a RustSec advisory, a yanked crate, an unused ignored advisory or a
  disallowed license under `backend/deny.toml`, whose ignore list is empty; on a direct version of `sqlx`, `jsonwebtoken`, `jsonschema` or
  `firebase` that disagrees with its gate record; and on a production advisory or a disallowed license in the web lockfile. The output of
  `cargo audit` and the full web audit with development dependencies are printed for triage and never change a file.

## Build

- **OPS-038**: The root `.nvmrc` holds the one exact Node.js version. The web build stage of `deploy/Containerfile` uses a digest-pinned image
  of that version, CI installs it from `.nvmrc`, and `scripts/contracts/verify-generated.sh` fails when that exact version is not available.
  The web and account-policy contract manifests accept only its major version.
- **OPS-039**: The `production` target compiles the shipped binaries of OPS-001 without the feature `k6-fixture`. The separate target
  `k6-fixture-runtime` adds `provision_k6_identities` built with that feature and is never released.
- **OPS-040**: The Rust dependencies are built in their own `cargo chef` layer with the pinned toolchain, the release profile, the package
  `api_runtime`, the shipped binaries and the features of the final build. A change of web sources only reuses every Rust layer, a change
  of Rust sources reuses the dependency layer, and a change of a manifest, `Cargo.lock` or the toolchain rebuilds it.
- **OPS-041**: Intermediate layers are cached in private GHCR packages apart from the released images. The pull request image check and a
  pull request candidate read `lewo-production-build-cache:main` and never write it. Only a candidate for exact `main` writes it, from a
  job without a checkout after the image has been scanned and published. The test stand build reads and writes
  `lewo-test-build-cache:test`. A failed cache export does not fail a build, and an empty cache builds from scratch.

## Image checks

The procedures and the exceptions are in [`deploy/SECURITY_SCAN_POLICY.md`](../../deploy/SECURITY_SCAN_POLICY.md).

- **OPS-042**: The image check records the immutable local image ID of the image it checks; an image that is not numeric non-root
  `65532:65532` gets no record. The SBOM, the secret scan and the vulnerability scan use that ID or an archive verified against it. A
  retargeted tag, a mismatched archive or a report left by an interrupted run is never attributed to the image.
- **OPS-043**: The vulnerability scan uses a digest-pinned Trivy and fails on a `CRITICAL` or `HIGH` finding that no exception matches. An
  exception names exactly the vulnerability, the package and the installed version, without wildcards, and a reason. `UNKNOWN`, `MEDIUM`,
  `LOW` and `NEGLIGIBLE` findings stay visible and do not fail. A missing tool, image or policy, an unusable report or a missing severity
  fails the scan.
- **OPS-044**: The secret scan covers the repository and the image. Any finding that no path-scoped exception matches fails the scan,
  whatever its severity. The evidence holds rule, path and line only.
- **OPS-045**: The SBOM step writes an image SBOM and a dependency SBOM from `backend/Cargo.lock` and `web/package-lock.json` with a
  digest-pinned Syft. A missing lockfile, invalid output or an SBOM without components fails it.
- **OPS-046**: `deploy/scripts/smoke-local.sh --up` recreates the volume of the local Compose project and starts it without building. It
  requires that the application runs as `65532:65532`, that `migrate` completes before the application, that the catalogue import runs after
  `migrate` and before the application, that the onboarding seed is present, and that `/live` and `/ready` answer.

## Release

The image for lewo.app is prepared before a pull request is merged and promoted by digest. Operator steps, the GitHub settings and the
recovery are in the [release runbook](../../deploy/ansible/production-image-release.md). The receiver that deploys is the workflow
**Deploy lewo.app** of `config-cherryserver`, outside this repository.

- **OPS-047**: For a pull request from a branch of `artem-alekseenko/lewo` into `main`, **Production candidate readiness** runs from trusted
  `main` when the pull request is opened, reopened or updated. It either requests **Prepare production candidate** for the pull request
  number and its current head or publishes that no release is needed. A pull request from a fork gets neither a request nor a status.
- **OPS-048**: The candidate source is the synthetic merge commit of the pull request, with the base and the head as parents in that order,
  and its tree. A closed, foreign or unready pull request, one that changes while it is read, or a stale base is refused. The recovery mode
  takes the live tip of `main`.
- **OPS-049**: The candidate is built for `linux/amd64`, target `production`, Firebase project `lewo-prod` and an empty document origin
  context, by a builder created from the BuildKit version of `LEWO_PROD_BUILDKIT_VERSION` in a job that cannot write packages. After the
  dependency check, the SBOM and both scans of OPS-042 to OPS-045, that exact image is published with the build SHA as OCI revision and
  verified from local image ID to registry digest to ID, user and revision. A tag is never promoted. The job that may write packages checks
  out its scan and publication scripts at the trusted workflow revision of `main` and the candidate source only as data, without persisted
  credentials. The jobs that hold the GitHub App key, the readiness request of OPS-047 and the release of OPS-053 to OPS-056, run only code
  of `main`; no workflow of this repository runs code of a pull request with the package write token, the GitHub App key or SSH
  credentials. Only these jobs may access the private packages: the candidate publication, the exact-main cache publication and the test
  stand image build write them; the candidate build reads the production build cache, the candidate verification of OPS-053 reads the
  published candidate, and the image check reads the build cache of `main` and logs out of the registry before it runs repository scripts.
  Every other job has no package permission. Because the publication, readiness and release workflows run only from `main`, a change of them or of the release policy takes
  effect only after its merge, through a pull request with the same checks as any other change; no separate review of such a change is
  required (see Not built in README.md).
- **OPS-050**: The candidate manifest binds the repository, pull request, head and base, build SHA and tree, workflow and policy revision,
  run and attempt, scan time and an expiry 24 hours later, platform and target, the fingerprint of the public build inputs and builder
  versions, the image ID, the registry digest and the SHA-256 of the SBOM. It holds no secret. A change of a public input or of the release
  policy changes the fingerprint and invalidates the candidate.
- **OPS-051**: The status `production-candidate/readiness` on a head links the completed candidate attempt. A new head gets its own
  status: pending while its candidate is prepared, or that no release is needed. A failed or mismatched candidate, or a completed candidate
  whose base or tree no longer matches the pull request, cannot publish it. A success already posted stays visible on an unchanged head
  after `main` advances or the candidate expires, because readiness does not run on a push to `main`. Before a merge the operator
  compares the head, the base and `expires_at` with `manifest.json`, as the
  [runbook](../../deploy/ansible/production-image-release.md#статус-production-кандидата-для-pr) says, and CI on `main` verifies the
  candidate again (OPS-053).
- **OPS-052**: No release is needed only when the whole diff from the revision in `LEWO_CONFIRMED_PRODUCTION` lies in the allowed paths of
  `deploy/scripts/release_needed.py` and the public inputs match. A rename or deletion counts both paths; unknown, build and release paths,
  missing history and documentation after a failed release need a candidate.
- **OPS-053**: On a push to `main`, CI takes the candidate pointed to by the newest readiness status of the merged pull request and verifies
  through the GitHub API its workflow, attempt, jobs, artifacts, expiry, SBOM hash and registry digest, and that the full tree of the `main`
  commit equals the candidate tree, so merge, squash and rebase are accepted. A push of several pull requests needs a candidate of the final
  tree. Without a valid candidate CI builds one for exact `main` and verifies it; when that fails the result is `missing-candidate`. The
  promotion job builds nothing and cannot write packages.
- **OPS-054**: When the verified revision is still the tip of `main`, CI dispatches the receiver with `protocol_version` 2, `revision`,
  `source_run` and `source_attempt`; a stale tip is never dispatched. The receiver verifies the evidence again, deploys the digest and
  reports `deployed`, `unchanged`, `superseded`, `missing-candidate`, `failed` or `rollback`; a release is confirmed by the digest of the
  running image and HTTP 200 on `/`, `/live` and `/ready`.
- **OPS-055**: CI marks a successful `app-only` release `over-budget` when readiness is confirmed more than 300 seconds after the push event,
  and the release stays successful. Single failed polls of the receiver are skipped; after 20 consecutive failures the result is `unknown`.
- **OPS-056**: After `deployed` or `unchanged` with the expected revision and digest, CI writes `LEWO_CONFIRMED_PRODUCTION` with the revision
  and the input fingerprint, using a separate token. It never overwrites a newer mark, replaces a missing or damaged one, and only warns
  when the write fails.
- **OPS-057**: A manual run on `main` with `revision`, `source_run` and `source_attempt` replays the release of a prepared candidate only for
  the exact current tip of `main`.

## Closed preview

While the site is not open to the public, a page that asks for one shared login and password closes it. The code is in
`backend/crates/api_runtime/src/http/preview_gate.rs`; the settings are passed on by both Compose files and, on the stand, read from
`secrets/preview.env`. Operator procedures stay in the [closed preview runbook](../../deploy/ansible/closed-preview-runbook.md). The
preview gives no identity: people still sign in with Firebase, and the account policy runs without documents while it is on (POL-009).

- **OPS-058**: The closed preview is on when `LEWO_PREVIEW_LOGIN` and `LEWO_PREVIEW_PASSWORD_SHA256` are both set and not empty, and off
  when both are absent or empty. Only one of them, a login longer than 64 characters or a hash that is not 64 lowercase hexadecimal
  characters stops the start. No log, error or debug output contains either value. While the preview is on, a layer around the whole
  router answers a request without a valid preview cookie (OPS-060) before authentication and before any database query: a `GET` or
  `HEAD` of a page path gets HTTP 200 with the preview page of OPS-059; a path under `/api/` gets HTTP 401 with the code `preview_closed`;
  a path under `/assets/`, any other path whose last segment contains a dot and any other method get HTTP 404. These answers
  send `Cache-Control: no-store`. `/live`, `/ready`, the stylesheet `/preview/style.css`, the form target
  `/preview/sign-in` and `/sw.js` stay open: a browser requests a module service worker without cookies.
  While the preview is off, no route or answer changes.
- **OPS-059**: The preview page is in Russian, works without a script, has labelled login and password fields and announces its error
  with `role="alert"`. The page and its stylesheet send `Cache-Control: no-store`, `X-Robots-Tag: noindex` and a Content Security Policy
  without `unsafe-inline` that allows only the stylesheet of the same origin and a form sent to the same origin. The form sends `login`
  and `password` with `POST` as a form body. A match answers HTTP 303 to `/` and sets the cookie of OPS-060; any other login or password
  answers HTTP 401 with the page and the message that the login or the password does not fit, without telling which. Both are compared
  as SHA-256 digests in constant time. A body over 1 KiB answers HTTP 413 with the page. Each abuse scope (OPS-010) may send 10 forms a
  minute; the next one answers HTTP 429 with `Retry-After` and the page, from a key map of at most 10,000 scopes held in the memory of
  the process.
- **OPS-060**: The preview cookie `__Host-lewo_preview` has `Path=/`, `HttpOnly`, `Secure`, `SameSite=Lax` and a lifetime of 30 days. It
  holds only its end time in Unix seconds and an HMAC-SHA-256 of it under a key derived from the operation digest key
  (`LEWO_KEY_OPERATION_DIGEST_HMAC_PATH`), the login and the password hash. The server accepts it only while its clock is before the end
  time and the HMAC matches, so a changed value or end time, and every cookie issued before a change of the login or the password, is
  refused.
- **OPS-061**: An application bound to the Firebase project `lewo-prod` with the closed preview off asks the account policy once, before
  it listens, whether the document registry is valid by POL-012. When it is not valid, or cannot be read, the process does not start;
  its error names the two settings of OPS-058 and, for an invalid registry, the missing approved documents. Another Firebase project, or
  the preview on, skips this check and starts with an empty registry.
