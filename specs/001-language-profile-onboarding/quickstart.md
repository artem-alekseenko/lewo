# Validation Guide: Authenticated Language Profile Onboarding

**Feature**: `001-language-profile-onboarding`

**Purpose**: repeatable after-implementation acceptance, not an implementation task list

This guide describes the expected validation entry points and pass evidence for the
approved plan. It assumes the implementation, reviewed migrations, containers, and test
fixtures exist. Never use production Firebase credentials, signing keys, identity data,
or backups while running it.

## Prerequisites

- Rust 1.97.1 with edition 2024 support; the repository lockfile is authoritative.
- Node.js 24.18.0 LTS and npm; contract and web package lockfiles are authoritative.
- TypeSpec 1.14.0 packages pinned exactly by the contract lockfile.
- Docker Engine with Docker Compose v2.
- PostgreSQL 18.4 through the repository's pinned container digest.
- A POSIX shell, Git, and enough local capacity for 25 concurrent browser/API sessions.
- For the complete web gate: the latest two stable major releases of Chrome, Edge,
  Firefox, and Safari, plus the approved keyboard and screen-reader environments.
- **Policy Principal Provisioning Boundary** fixtures or staging producer: exact verified
  issuer-subject policy rows with reliable product-access and required-consent evidence
  must exist before a principal can onboard. Local, contract, integration, and staging
  tests use bounded synthetic fixtures that call the provider-neutral `identity_access`
  application port. Missing, stale, ambiguous, or unreliable provisioning continues to
  fail closed. No valid Firebase token alone creates allowed access or satisfied consent.
  Production guided onboarding remains blocked until the real registration/account-policy
  producer and its access/consent evidence are operational. This feature must not silently
  implement registration, consent collection, age collection, or policy administration.

The Firebase unit/contract matrix uses repository test keys and a local fixed X.509
certificate-set HTTP fixture. A separate staging smoke test uses a dedicated Firebase
project and real ID tokens. Firebase Authentication Emulator custom/emulator tokens are
never accepted as evidence that the production verifier is correct.

## 1. Contract Reproducibility and Compatibility

From the repository root, Phase 4 validation uses three entry points:

```bash
bash scripts/contracts/verify-generated.sh

cd backend
cargo test --locked --workspace contract_
cd ..

npm run test:contract --prefix web
```

The authoritative executable regeneration gate is
`bash scripts/contracts/verify-generated.sh`. It is the only canonical executable
implementation of the complete procedure. CI MUST run it and fail on unexplained
drift or nondeterminism. With release protocol v2, run **CI** manually on the
desired ref with all recovery inputs blank to run `contracts-rust-web` and
`quickstart-filter-discovery`. The default and v1 protocols also run both jobs
automatically on pull requests and pushes covered by CI.

The script verifies lockfile installation, compiler-only `npm run check` before
both generations, clean regeneration, required OpenAPI and JSON Schema outputs,
unstaged and staged generated drift, unexpected untracked generated files, a second
clean temporary project copy, and comparison of the **complete** generated tree by
relative paths and SHA-256 hashes. That tree includes `generated/openapi/`,
`generated/json-schema/`, and any other reviewed generated output.

Both the repository project and the clean temporary copy run:

```bash
npm ci
npm run check
npm run generate
```

`check` performs compiler-only validation with warnings treated as errors; `generate`
emits OpenAPI 3.1 under `generated/openapi/` and JSON Schema under
`generated/json-schema/`. Those trees are committed tracked artifacts and are not
Git-ignored. The contract fixture suite validates canonical examples against those
schemas, including `account_access_unavailable` and
`learning_language_selector_fallback`. Generated OpenAPI, schemas, SDK inputs, and
documentation must not be edited to make this check pass.

`npm run test:contract --prefix web` also executes the retained Phase 2 regression
`web/tests/contract/firebase_token_probe.test.ts`; Phase 4 web contract coverage is
provided by `fixture_validation.test.ts`, `schema_registration.test.ts`, and
`extension_classification.test.ts`.

Expected evidence:

- profile read/mutation, capabilities, semantic screen, all seven events, exposure
  results, operation expiry, and every typed error validate against v1, including
  HTTP 409 `account_access_unavailable` on every protected operation and as a
  synchronization failure code;
- an unknown optional section is skipped, an unsupported required section uses its
  declared supported fallback, and a document with no compatible required fallback
  invokes the safe local fallback;
- learning-language selection falls back to `learning_language_selector_fallback` /
  `default`, which is independently supportable without `language_role_selector` /
  `guided`; no required section reuses the same unsupported component/variant tuple as
  both primary and fallback;
- no wire model contains SQL fields, Firebase UID semantics, CSS, coordinates, scripts,
  arbitrary URLs, platform view classes, or unrestricted commands; and
- a simulated breaking change fails until it has a new major, migration guidance, and
  the 180-day prior-major compatibility fixtures.

## 2. Build, Migrate, and Start the Local Topology

Build and verify the Rust workspace and Vue client before creating containers:

```bash
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
cargo test --locked --workspace architecture_
npm ci --prefix web
npm run typecheck --prefix web
npm run test:unit --prefix web
npm run build --prefix web
```

Phase 7 migration and role gate (PostgreSQL 18.4 via Testcontainers; requires Docker):

```bash
cd backend
cargo test --locked -p lewo_tests \
  --test profile_migration_smoke \
  profile_postgres_ \
  -- --nocapture
```

Targeting `--test profile_migration_smoke` keeps the Phase 7 checkpoint independent of
later test files that also use the `profile_postgres_*` prefix.

Phase 8 catalogue bootstrap gate (PostgreSQL 18.4 via Testcontainers; requires Docker):

```bash
cd backend
cargo test --locked -p lewo_tests \
  --test profile_catalogue_bootstrap \
  profile_postgres_ \
  -- --nocapture
```

The `import_catalogue` binary publishes the compile-time embedded approved source only.
No catalogue source-path environment variable exists. Compose catalogue-import execution
remains deferred until T285 creates `deploy/compose.yaml`.

Future deployment topology (available only after T285 creates `deploy/compose.yaml`; not
part of the Phase 7 checkpoint; Compose migration execution is not yet validated):

```bash
docker compose -f deploy/compose.yaml up --build -d postgres
docker compose -f deploy/compose.yaml run --rm migrate
docker compose -f deploy/compose.yaml up -d app otel-collector
docker compose -f deploy/compose.yaml ps
```

Pass conditions:

- the explicit one-shot migration exits successfully before the application starts;
- the application image runs as a non-root user and serves the compiled Vue assets from
  the same origin as `/api/v1`;
- `/live` reports process health, `/ready` reports PostgreSQL and signing-key readiness,
  and readiness becomes false during graceful shutdown; and
- configuration contains the approved limits/retention periods in one structured source,
  while secret values are injected at runtime and are absent from images and logs; and
- **Architecture evidence**: `cargo test --locked --workspace architecture_` proves
  source-level dependency direction, application SQL prohibition, module schema reference
  ownership, and composition boundaries. Phase 5 enforces source dependency and
  SQL/schema-reference policies only; it is not a complete Cargo dependency-graph verifier.
  Cargo compilation and workspace manifests remain separate evidence. Adding a
  `cargo metadata` graph policy requires a concrete new invariant and is not part of the
  Phase 5 architecture gate.
- **PostgreSQL privilege evidence**: the Phase 7 gate above (`--test profile_migration_smoke
  profile_postgres_`) proves reviewed migrations, idempotent rerun, capability-role least
  privilege, cross-schema DML denial, live schema-scoped pool `search_path`, and
  credential-redacted migration failures on PostgreSQL 18.4. A static Rust source scan does
  not verify PostgreSQL grants.

Resetting local test volumes is destructive and intentionally omitted. Use the
repository's documented recoverable test-environment reset procedure only after verifying
the exact non-production target.

## 3. Authentication, Mapping, Policy, and Abuse Controls

Run the focused backend suites:

```bash
cargo test --workspace auth_
cargo test --workspace identity_
cargo test --workspace eligibility_
cargo test --workspace rate_limit_
```

The authentication matrix must cover:

- one bearer token only and the 16 KiB limit;
- missing, expired, invalid signature, non-RS256 algorithm, missing/unknown `kid`, bad
  audience, bad issuer, empty/oversized subject, future `iat`/`auth_time`/`nbf`, and valid
  tokens;
- a fresh cached Firebase certificate set, refresh-ahead, an unknown key without a refresh
  storm, signing-key fetch outage after cache expiry, the 256 KiB response,
  16-certificate, 16 KiB PEM, two-second connect, and five-second total bounds, keys fetched
  only from the configured Google Firebase certificate endpoint, and no redirect or
  token-controlled `jku`/`x5u` key URL;
- distinct `authentication_required`, `token_expired`, `invalid_token`, and provider-
  neutral `authentication_unavailable` results; and
- an internal disabled/deleted check on every protected request. The selected baseline
  permits Firebase revocation lag only until the otherwise valid ID token expires.

Run the 100-way first-access and policy cross-product fixtures. Pass only when one exact
issuer/subject maps to one product-generated `ProductUserId`, every repeat resolves that
ID, and no response exposes or promotes a Firebase UID. Denied/unknown/unavailable access,
unsatisfied/unknown/unavailable consent, disabled/deleted lifecycle, and mapping conflict
must create no profile, assignment, or exposure. An identity-mapping conflict must return
HTTP 409 `account_access_unavailable` with no issuer, external subject, competing
`ProductUser` identifiers, or other mapping details in context; an unchanged automatic
retry must not resolve the conflict; and one security alert must be emitted. Non-confirmed
adult eligibility must preserve guided onboarding while creating zero assignments and
exposures. Synthetic Policy Principal Provisioning Boundary fixtures must be present
before allowed onboarding; a bare valid Firebase token must never create allowed access
or satisfied consent.

Rate evidence uses a single trusted-proxy topology and test server time. The configured
GCRA/token-bucket limits are 60 reads, 10 mutations, and 60 event submissions per user per
minute with burst equal to each route quota, plus 120 pre-authentication requests per
abuse-control scope per minute. The next immediate request is rejected with
`rate_limit_exceeded` and `Retry-After`; refill behavior is deterministic. Only a keyed
digest of trusted IPv4 `/32` or IPv6 `/64` scope may enter the bounded in-memory limiter;
no raw network address appears in persistence, logs, traces, or metrics. Verify 10-minute
idle eviction, 10,000/5,000 pre-auth/authenticated key caps, full-map 429 behavior, and the
documented one-burst reset after process restart. Spoofed, multiple, obfuscated, malformed,
or untrusted-peer `Forwarded` values must be rejected or ignored as designed, and
`X-Forwarded-For` must never select the abuse scope.

Boundary fixtures reject a JWT or event envelope over 16 KiB, a profile mutation over 64
KiB, or a `ScreenDocument` over 256 KiB before expensive processing/rendering. Every
string and collection also exercises its TypeSpec bound and a shallow configured nesting
limit; an aggregate limit is never inferred solely from member bounds.

## 4. Core User Stories and Profile Invariants

```bash
cargo test --locked --workspace profile_domain_
cargo test --locked --workspace profile_postgres_
npm run test:e2e:onboarding-online --prefix web
```

The broad `profile_postgres_` command is the cross-phase PostgreSQL acceptance family.
The Phase 7 migration/role suite and Phase 8 catalogue bootstrap suite are present;
first-save, sequential-update, support-change, and rollback suites remain future work.
For the Phase 7 migration/role gate alone, use the `--test profile_migration_smoke`
command from §2. For the Phase 8 catalogue bootstrap gate alone, use the
`--test profile_catalogue_bootstrap` command from §2.

Use the canonical valid/invalid language fixtures to exercise:

1. First allowed onboarding creates active `LanguageSet` version 1.
2. A changed save observed at version 1 creates version 2 and leaves version 1 immutable.
3. An unchanged normalized save returns the current result and creates no new row.
4. Empty, duplicate, and more-than-five targets; native-as-target; unsupported roles; and
   missing required script return their exact typed validation errors.
5. Learning may equal native and may also occur in the target set.
6. Catalogue support changes affect read annotations but never stored option IDs or prior
   version metadata.
7. Script, region, RTL, localized name/autonym, and NFC fixtures round-trip exact option
   identities.

Inspect only through owner-scoped test/read ports. There must be one profile head, an
immutable contiguous version sequence, and an unordered unique target set. A second
authenticated user must receive `resource_not_found` rather than any profile, operation,
or result detail belonging to the first user.

## 5. Concurrency, Idempotency, and Expiry

```bash
cargo test --workspace profile_concurrency_ -- --test-threads=1
cargo test --workspace operation_replay_
cargo test --workspace operation_resurrection_
```

Required scenarios and outcomes:

| Scenario | Expected result |
|----------|-----------------|
| 10,000 sequential distinct valid changes | Strict versions 1..10,000; one active head |
| 1,000 two-client races from one base | One distinct changed mutation succeeds; the other is `language_set_version_conflict` |
| 100 simultaneous exact retries before expiry | One logical result and at most one new version |
| Same ID with changed canonical payload before expiry | `operation_identifier_reused`; no profile change |
| Committed save with lost response, then exact retry before expiry | Original logical result |
| Known or unknown payload at the exact expiry and afterward | `operation_expired`; no create, update, or replay |
| Full operation compacted after analytics retention, then ID retried | Still `operation_expired`; ID never becomes new |
| Other owner submits or queries operation | Non-enumerating `resource_not_found` |

Freeze only the test time source; production decisions use server/PostgreSQL time after
row-lock acquisition. Assertions must show operation-then-profile-head lock ordering, no
silent merge, no last-write-wins, an outbox event in the same commit as the first accepted
set, and analytics/telemetry failure having no effect on the profile transaction.

## 6. Semantic Screens and Safe Fallback

```bash
cargo test --workspace screen_document_
npm run test:component:onboarding --prefix web
npm run test:e2e:compatibility --prefix web
```

Run older, current, newer, and future-native capability fixtures. Verify the highest
mutually supported schema and every component/variant/action allowlist. Confirm every
required section's fallback uses a distinct supportable component/variant/action set;
learning-language selection must fall back to `learning_language_selector_fallback` /
`default` without requiring `language_role_selector` / `guided`. Receipt and cache
of 1,000 assigned documents must create zero exposures. A forbidden action, script, URL,
or value must never execute; the client renders its fixed safe local fallback and submits
the bounded diagnostic when possible. A 406 compatibility result must include the
server-generated document-attempt, session, and correlation identifiers needed by that
event while authorizing no profile mutation.

The returned document must include an embedded catalogue snapshot, operation/document/
session binding, presentation locale/direction, required semantic fallbacks, and an expiry
no more than 24 hours after server issue. Vue remains responsible for layout, focus,
accessible behavior, and local input state.

## 7. Temporary Disconnection and Reconnect

```bash
npm run test:e2e:offline --prefix web
cargo test --workspace offline_sync_
cargo test --workspace analytics_delivery_fault_
```

Validate this bounded journey:

1. Sign in online, resolve a compatible document, and cache only the account-partitioned
   document/catalogue, original timing anchor, one pending mutation, and applicable event.
2. Disconnect, render the unexpired document, complete the form, and queue one mutation
   using its original operation ID. Do not start a second pending mutation.
3. Reconnect. Attempt the related exposure first, then the independently idempotent
   mutation. Make the exposure endpoint unavailable: the valid mutation must still reach
   its normal terminal result.
4. Retry exposure up to 10 attempts or 7 days, whichever occurs first. A late valid
   exposure may associate with completion; an unassociated completion remains excluded
   from experiment results.
5. Expire the bearer token before reconnect. Synchronization pauses until a valid token
   resolves the original `ProductUserId`; a token for another account cannot reveal or
   submit the pending record.
6. Switch accounts and verify the old IndexedDB partition closes immediately and exposes
   no values. Returning to the original account requires online server re-resolution
   before its partition reopens.
7. Expire/invalidate the cached screen and verify that no new mutation starts; the fixed
   local reconnect screen is shown.

The browser cache and service worker may contain only versioned hashed static shell
assets plus the bounded account partition. Authenticated API responses and JWTs are never
service-worker cached or stored in IndexedDB. Browser Background Sync is not required;
reconnect is application-managed.

## 8. Exposure Timing and Experiment Outcomes

```bash
cargo test --workspace experiment_assignment_
cargo test --workspace exposure_timing_
cargo test --workspace onboarding_event_idempotency_
cargo test --workspace experiment_analysis_
```

Assignment fixtures must reproduce one sticky variant from ProductUserId, experiment ID,
version 1, and rule version with exact configured 50/50 weights. Feature enablement and
experiment activation remain separate. Ineligible, unknown, or unavailable adult
experiment eligibility always produces guided without a delivered assignment, including
when a prior sticky row exists, and produces no exposure. The seeded A/A instrumentation
fixture must pass; it does not create a production A/A volume gate.

For exposure, assert that required interactive content is visible, in the accessibility
tree, and operable before the client creates `experiment_variant_rendered`. Run these
timing fixtures:

| Timing fixture | Expected ingestion result |
|----------------|---------------------------|
| Online render delivered with valid anchor and receipt/candidate gap from -2s through +30s | `counted`; canonical time equals server receipt |
| Offline render with valid signed anchor and in-range monotonic delta | `counted`; canonical time is anchor plus delta |
| Delayed delivery over 30s with valid anchor inside document/retry bounds | `counted` at derived render time, not receipt time |
| Skewed client wall clock but valid monotonic evidence | Same derived canonical time; wall clock remains diagnostic |
| Browser restart/lost monotonic baseline | `diagnostic_only: clock_discontinuity` |
| Bad signature/key/purpose/binding/variant, or derived time over two seconds beyond receipt, or other out-of-range delta | Bounded diagnostic-only reason; zero analysis contribution |

Repeat one event ID 100 times and obtain the same result once. Reuse it with changed
canonical payload and receive `event_identifier_reused` while preserving the first result.
The seven event variants are closed; product fact uniqueness follows the keys in the
specification, while separate validation attempts remain distinct.

Outcome datasets must demonstrate:

- only a counted exposure enters the denominator;
- an associated first accepted LanguageSet within 24 hours is one completion;
- after 24 hours without an associated completion, one abandonment is derived;
- exit-only, 100 exit retries, exit then in-window completion, and out-of-window completion
  produce mutually exclusive outcomes; and
- analysis waits for eligible profile outbox backlog to clear.

The 90-day decision fixture may declare compact the winner only with at least 100 valid
exposures per variant, at least 5 percentage points observed completion uplift, and the
lower bound of the versioned two-sided Newcombe-Wilson 95% interval above zero, while all
guardrails pass.
Otherwise it is inconclusive and guided remains default. Any confirmed protection or
accessibility regression stops new experimental delivery immediately.

## 9. Accessibility, Localization, and Browser Acceptance

```bash
npm run test:a11y --prefix web
npm run test:e2e:browser-matrix --prefix web
npm run test:localization --prefix web
```

Automated checks use Vitest/Vue Test Utils, Playwright, and axe-core, but do not replace
manual assistive-technology evidence. Run guided, compact, and safe fallback in every
approved browser/version combination and the recorded screen-reader matrix.

Pass conditions:

- WCAG 2.2 AA automated checks report no applicable violation;
- the entire flow works by keyboard with visible focus and no trap;
- step changes focus the heading and failed submit focuses a linked text error summary;
- every control exposes name, role, state, required state, selected value, and error
  association;
- Arabic and Hebrew preserve logical reading and focus order;
- localized name/autonym, script and region distinctions, NFC, locale plural rules, and
  number formatting match fixtures; and
- the real latest two stable Safari majors are tested on Safari environments. Playwright
  WebKit alone is supporting evidence, not Safari release evidence.

Record the exact browser, OS, assistive-technology, and fixture versions with the result.

## 10. Observability, Fault Injection, Capacity, and Cost

```bash
cargo test --workspace observability_
cargo test --workspace fault_injection_
docker compose -f deploy/compose.yaml --profile load run --rm k6
```

For every request and worker path, confirm correlated JSON logs, bounded-cardinality
metrics, and OTLP traces. Bearer tokens, raw subjects, trust material, selected language
values, and unbounded user/event/operation/session/assignment/trace IDs must be absent
from metric labels and prohibited fields. Stop the collector: application operations must
continue and exporter failure must remain bounded.

Inject identity-key, PostgreSQL, event-ingestion, outbox-consumer, and telemetry failures.
Confirm every mapping conflict alerts; five consecutive synchronization failures alert;
and fallback/error rates alert only when they exceed 5% across at least 20 attempts in a
24-hour window. Counted and diagnostic-only exposures, guided eligibility fallback,
assignment, exit, completion, abandonment, retry, conflict, and worker backlog remain
distinguishable.

The pinned k6 scenario uses 25 concurrent onboarding sessions and records browser/API
measurements. Pass when at least 95% of compatible screens become interactive within two
seconds and at least 99% of saves reach a terminal result within two seconds. The report
must also project the complete VPS, PostgreSQL, backup, TLS/proxy, and telemetry costs for
approximately 1,000 first-year users: total must be at most USD 100 per month, with zero
AI/media invocation or paid per-request AI/media cost.

## 11. Export, Deletion, Retention, Backup, Restore, and Rollback

```bash
cargo test --workspace owner_export_
cargo test --workspace retention_
cargo test --workspace deletion_contribution_
docker compose -f deploy/compose.yaml --profile recovery run --rm restore-test
```

Use two synthetic owners. Each module's export contribution must include only the
requesting owner's mappings, LanguageSet history, operation records/tombstones,
assignments, exposures, onboarding events, and audit records, excluding trust material and
the other owner. A valid deletion instruction must immediately deny access and cause
active personal rows to be removed or irreversibly de-identified within 30 days. The
external backup process must make the same data unrecoverable after 90 days. The detached
180-day identity digest may only prevent old-data rebinding; it cannot identify a
ProductUser or restore data.

Boundary-time retention fixtures verify 60-day logs, 14-day traces, 90-day onboarding
analytics/dedup, 365-day security audit, operation compaction without ID resurrection,
and centrally configured durations. All cleanup reruns must be idempotent and observable.

Recovery evidence uses a daily encrypted off-host PostgreSQL backup and the same pinned
PostgreSQL major. Restore into an isolated non-production environment, run integrity and
owner-isolation checks, and record elapsed recovery. Pass at RPO no greater than 24 hours
and RTO no greater than 4 hours. Repeat at least quarterly in production operations.

Before deployment rollback:

1. run migration compatibility against an empty database and a database containing
   accepted versions, operations, assignments, exposures, and pending outbox rows;
2. deploy by immutable image digest and run readiness/contract smoke checks;
3. if the prior runtime cannot read the new contract/data state, disable profile writes
   before rollback rather than losing or rewriting accepted state; and
4. restore the prior digest, verify reads/idempotent retries, then resume writes only when
   compatibility evidence passes.

Production host/TLS configuration, secrets, immutable-digest rollout, off-host backup,
and telemetry sink are owned by the external Ansible repository. This application
repository supplies image, migration, Compose, contract, and health behavior that the
Ansible validation invokes.

## Acceptance Record

Archive the following together for a release candidate:

- TypeSpec generation diff and consumer compatibility result;
- Rust, PostgreSQL, Vue, offline, accessibility, localization, browser, security, and
  fault-suite reports with fixture versions;
- assignment/A/A, exposure timing, outcome, and stop-gate results;
- container SBOM/vulnerability/secret-scan evidence and immutable image digest;
- latency, load, projected monthly cost, and bounded telemetry reports;
- latest backup-restore timing and rollback rehearsal; and
- explicit approval of the Firebase token-expiry revocation window, timing-anchor threat
  model, operation tombstone privacy classification, actual Safari matrix, and production
  telemetry retention/alert wiring.

The feature is ready for rollout only when the Policy Principal Provisioning Boundary
producer is operational and public access/consent decisions are reliable. Experiment
activation has the additional confirmed-adult evidence and all experiment, security,
accessibility, localization, instrumentation, and protection gates. A failed experiment
gate must not prevent ordinary guided onboarding for an otherwise authorized user.
