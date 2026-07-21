# Implementation Plan: Authenticated Language Profile Onboarding

**Branch**: `main` | **Date**: 2026-07-19 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/001-language-profile-onboarding/spec.md`

## Summary

Deliver the first authenticated language-profile onboarding slice as a Rust modular
monolith and Vue 3 web client. The backend verifies an external JWT, resolves the exact
issuer/subject pair to a product-generated `ProductUserId`, evaluates persisted access
and consent policy, serves a semantic allowlisted `ScreenDocument`, saves an immutable
versioned `LanguageSet`, and records deterministic experiment assignment and render-time
exposure. PostgreSQL provides transactional identity, versioning, event, and idempotency
guarantees. The web client supports one account-bound offline mutation. TypeSpec is the
canonical source for every client-visible v1 wire contract.

This feature depends on an external **Policy Principal Provisioning Boundary** owned by
the future registration/account-policy capability. That producer must provision exact
verified issuer-subject policy input into `identity_access` before first onboarding
access. Registration, consent collection, age collection, and account-policy
administration remain outside this feature. Production guided onboarding stays blocked
until a real provisioning producer and its access/consent evidence are operational.

## Technical Context

**Language/Version**: Rust 1.97.1 with edition 2024; Node.js 24.18.0 LTS; Vue
3.5.40; TypeScript 6.0.3; TypeSpec 1.14.0. Exact resolution is committed in Rust,
npm, and TypeSpec lockfiles and container digests.

**Primary Dependencies**: Tokio 1.51.4 LTS, Axum 0.8.9, Tower 0.5.3,
tower-http 0.7.0, Serde 1.0.228, SQLx 0.9.0, tracing 0.1.44,
OpenTelemetry 0.32.0, jsonwebtoken 10.4.0, reqwest 0.13.4, governor 0.10.4,
Vue 3.5.40, vue-i18n 11.4.6, idb 8.0.3, Vite 8.1.5, and the pinned TypeSpec
compiler/HTTP/OpenAPI/OpenAPI 3/JSON Schema emitters. Every non-framework dependency
is scoped to a named requirement in [research.md](research.md).

**Storage**: PostgreSQL 18.4 is the only canonical store. Browser IndexedDB, through
idb 8.0.3, holds one account-partitioned pending mutation plus its bounded document,
catalogue, and event evidence. A first-party service worker caches only hashed static
shell assets, never authenticated responses or credentials.

**Testing**: Rust unit/property tests with proptest; PostgreSQL integration and migration
tests with testcontainers-modules; clean TypeSpec compilation, deterministic emission,
fixture validation, and compatibility diffs; Axum/Tower auth/security/fault tests;
Vitest and Vue Test Utils component tests; Playwright, axe-core, real-Safari evidence,
k6 capacity tests, seeded experiment A/A analysis, container lifecycle tests, and
backup/restore/rollback exercises.

**Affected Platforms**: Rust backend and Vue web UI; Android and iOS UI are out of scope,
but both remain future v1 contract consumers and therefore participate in compatibility
fixture design

**Project Type**: Container-first modular monolith with one Rust process, a Vue client
built into the same runtime image and served same-origin, PostgreSQL, and no
microservices, broker, Redis, Kubernetes, generalized analytics, experimentation, or
offline platform.

**Performance Goals**: 95% of screens interactive within 2 seconds and 99% of saves
terminal within 2 seconds at 25 concurrent onboarding sessions

**Constraints**: Adult-only product; maximum 5 targets; 16 KiB JWT/event, 64 KiB
mutation, and 256 KiB `ScreenDocument`; 24-hour screen cache; 7-day operation lifetime;
10 exposure retries or 7 days; exact rate and retention limits from CL-001/CL-002;
feature infrastructure at or below USD 100/month near 1,000 first-year users

**Scale/Scope**: Approximately 1,000 first-year users; one onboarding feature, two
experiment variants, one pending mutation per active onboarding session, one backend
deployment on a self-managed VPS, and no `LearningUnit` or AI/media workload

**Module Boundaries**: `identity_access` owns product identity, external-principal
mapping, access, consent, adult evidence, lifecycle, and non-rebinding state;
`language_profile` owns the catalogue, immutable LanguageSets, active head, mutation
operations, and its outbox; `onboarding` owns sessions, ScreenDocument delivery, the one
experiment, assignment, events, exposure, and completion analysis. `api_runtime` is a
thin composition/worker layer. Cross-module access uses application ports or versioned
internal events; schemas and database roles mirror ownership. Policy-principal rows are
written only through the provider-neutral `identity_access` application port invoked by
the external Policy Principal Provisioning Boundary; no external producer writes private
PostgreSQL tables directly.

**External Dependencies**:

| Dependency | Owner | Obligation for this feature |
|------------|-------|-----------------------------|
| **Policy Principal Provisioning Boundary** | Future registration/account-policy capability | Provisions exact verified issuer-subject policy input before onboarding by calling a provider-neutral `identity_access` application port or command. MUST NOT write another module's private PostgreSQL tables. Production authentication, authorization, and operational interface are deferred to that owning feature. Local, contract, integration, and staging tests use bounded synthetic fixtures. Missing, stale, ambiguous, or unreliable provisioning continues to fail closed. No valid Firebase token alone creates allowed access or satisfied consent. Production guided onboarding remains blocked until the real producer and its access/consent evidence are operational. |

**External Contracts**: Canonical TypeSpec under `contracts/`, namespaced as
`Lewo.Contracts.AuthenticatedLanguageProfileOnboarding.V1` and routed at `/api/v1`,
defines authenticated profile read/mutation, capabilities, ScreenDocument, seven event
variants, offline envelopes/results, timing evidence, and typed errors including
HTTP 409 `account_access_unavailable`. Pinned TypeSpec 1.14.0 emitters derive OpenAPI
3.1 and JSON Schema into committed `contracts/generated/openapi/` and
`contracts/generated/json-schema/` trees. Future CI removes those directories, regenerates
from the lockfile, fails on `git diff --exit-code`, fails when
`git ls-files --others --exclude-standard` finds unexpected generated files, and
compares a second clean temporary project-copy generation by path and byte hash;
generated OpenAPI, schemas, SDK inputs, and documentation are never manually edited.

**Offline and Time Rules**: The client creates `OperationId` before document resolution;
the server preauthorizes it for the internal account/session/document. One bounded
pending mutation replays exactly before the 7-day expiry; changed-payload reuse fails,
at/after expiry always returns `operation_expired`, and optimistic version conflicts are
terminal for that operation. A compact active-account integrity record prevents cleanup
from resurrecting IDs. Experiment documents carry a dedicated nine-day-key-ring HS256
server anchor; only a valid bound anchor plus bounded monotonic elapsed evidence can
produce canonical exposure time. Invalid or discontinuous evidence is diagnostic only.

**Security and Privacy**: Firebase Authentication is the selected initial IdP behind a
provider-neutral verifier. The Rust adapter performs strict RS256, issuer, audience,
subject, time, size, and fixed-key-origin checks, caches only fresh Google certificates,
and fails closed as `authentication_unavailable` when no fresh keys remain. Exact
`(issuer, subject)` maps to product-generated `ProductUserId`; Firebase UID is never a
product foreign key. Persisted internal policy controls access and consent, and persisted
confirmed-adult evidence controls experiment eligibility. Unknown/conflicting evidence
forces guided onboarding. Tower/governor applies bounded GCRA limits; pre-auth scopes use
HMAC'd trusted-proxy network prefixes. Owner checks, redaction, export/deletion, audit,
and approved retention remain mandatory.

**Observability**: Structured JSON `tracing` logs, bounded OpenTelemetry traces/metrics,
OTLP export to a local collector, and correlation propagation are required. Unbounded
identity, event, session, operation, assignment, and trace IDs never become metric
labels. External Ansible selects sinks that enforce 60-day log and 14-day trace
retention, redaction, and the approved synchronization/fallback alert thresholds.

**AI and Cost**: No AI, media, or paid per-request operation. Runtime infrastructure must
be measured against the approved USD 100/month ceiling.

**Compatibility and Migration**: Initial API major v1 and screen schema 1; previous
major supported for 180 days; generated output regenerated in CI; initial-empty,
first-save, catalogue-change, prior-client, deployment, rollback, and backup/restore
fixtures required. Rollback must preserve accepted versions, operations, assignments,
and exposures and pause writes if the old runtime cannot read them.

**Delivery**: One multi-stage non-root application image contains the Rust binary and
hashed Vue assets; PostgreSQL is the only stateful service and a local OpenTelemetry
Collector is telemetry infrastructure. Use graceful shutdown, `/live`, dependency-aware
`/ready`, structured configuration, Compose parity, an explicit migration one-shot,
daily encrypted off-host backups, immutable production image digests, and rollback that
preserves accepted state. One trusted TLS reverse proxy and production sinks are managed
by external Ansible; their product choices are bounded rollout research, not application
dependencies.

**Accessibility and Localization**: Vue web flows meet WCAG 2.2 AA across the latest two
stable releases of Chrome, Edge, Firefox, and Safari. Contracts preserve BCP 47 language,
script, region, direction, NFC text, presentation locale, plural/number inputs, focus and
error semantics; pronunciation/date/currency/payment formatting is N/A for this slice.

**Explicit Follow-up Research**: SQLx 0.9/PostgreSQL 18 query compatibility,
jsonwebtoken maintenance/security acceptance, generated-schema validator details,
external TLS/telemetry products, real-Safari test capacity, and security/privacy approval
of revocation latency and minimized integrity/evidence records are rollout gates with
fixed exit criteria in [research.md](research.md#14-explicitly-bounded-follow-up-research-and-rollout-gates).
None changes the domain, wire contract, process topology, or data ownership selected here.

## Constitution Check

*The initial gate passed before Phase 0 research. The statuses and evidence below are the
required post-design re-evaluation after Phase 1.*

| Principle Area | Gate | Status | Evidence |
|----------------|------|--------|----------|
| Domain model | Canonical concepts remain separate. LearningUnits have one Meaning and cover the LanguageSet when Ready. All three subject types are supported. | PASS | [data-model.md](data-model.md) separates ProductUser, exact external identity, catalogue revisions, immutable LanguageSets, and the active head; native, learning, and target roles retain their distinct invariants. LearningUnit remains out of scope and its future creation-time LanguageSet reference remains preserved by DM-011. |
| TypeSpec contracts | External contracts are defined first in TypeSpec when adequate. Generation inputs are pinned. Output is stable for unchanged inputs. CI regenerates artifacts and fails on unexplained repository diffs. | PASS | [contracts/main.tsp](contracts/main.tsp), [contracts/tspconfig.yaml](contracts/tspconfig.yaml), and the exact lockfile define v1 and its OpenAPI 3.1/JSON Schema generation into committed `contracts/generated/`. The canonical TypeSpec compiles with warnings as errors; [quickstart.md](quickstart.md#1-contract-reproducibility-and-compatibility) and [contracts/README.md](contracts/README.md) require clean deterministic generation, untracked-file detection, dual-generation hash comparison, fixture validation, and diff failure. |
| Backend-driven UI | Screen data is semantic and allowlisted. Required fallbacks match the requesting client's reported capabilities. | PASS | [screen-document.tsp](contracts/v1/screen-document.tsp) contains only semantic allowlisted components/actions, typed required fallbacks (including baseline `learning_language_selector_fallback`), and skippable bounded optional extensions; [ADR-0003](adrs/0003-typespec-v1-contract-and-compatible-semantic-screens.md) prohibits executable, URL, view-class, and pixel-layout fields. |
| Experiments | Flags and experiments are separate. Assignment is deterministic and sticky. Exposure occurs after render. | PASS | [data-model.md](data-model.md) gives feature enablement and experiment configuration separate records, persists SHA-256 sticky assignment, and creates counted exposure only from post-render evidence. [ADR-0005](adrs/0005-bounded-offline-and-experiment-timing.md) records timing trust and the versioned decision rule. |
| Modular architecture | The design is a modular monolith. Boundaries and data ownership are enforceable. Frameworks do not leak into the domain model. | PASS | [ADR-0001](adrs/0001-modular-monolith-boundaries.md) fixes three schema-owning business crates plus composition; [data-model.md](data-model.md#ownership-and-dependency-direction) defines ports, versioned events, schema-scoped roles, audit ownership, and architecture-test rules. |
| Learning core | Scheduling, evaluation, forms, history, and skill updates reproduce from versioned inputs and server time. | N/A - no LearningUnit, review, scheduling, evaluation, or skill-state behavior is created by this feature. | The approved specification explicitly omits learning-core behavior; the plan creates only the future-stable LanguageSet version identity needed by DM-011. |
| AI dependency | AI uses provider-neutral stages, complete operation records, and measured acceptance gates. | N/A - FR-COST-001 prohibits AI and paid media operations in this slice. | [research.md](research.md#12-observability-delivery-backup-and-cost) and [quickstart.md](quickstart.md#10-observability-fault-injection-capacity-and-cost) require zero AI/media calls and measure only infrastructure cost. |
| Offline and idempotency | Stable operation IDs, retry behavior, sync, conflicts, caches, expiry, and time sources are explicit. | PASS | [ADR-0002](adrs/0002-postgresql-identity-profile-and-idempotency.md), [ADR-0005](adrs/0005-bounded-offline-and-experiment-timing.md), and [data-model.md](data-model.md#profile-mutation-transaction-and-public-precedence) fix operation authorization, result precedence, active-account nonreuse tombstones, account partitions, retry bounds, and server/monotonic time roles. |
| Security and child safety | Least privilege, input limits, auth, ownership, rate limits, audit, export, deletion, consent, and child risks are addressed. | PASS | [ADR-0004](adrs/0004-firebase-authentication-trust-boundary.md) records strict JWT/key-cache/proxy/rate-limit controls and accepted revocation semantics; [data-model.md](data-model.md#identity-resolution-transaction) enforces persisted access and consent before JIT mapping. Conflicting identity mappings return HTTP 409 `account_access_unavailable` without mapping details. Confirmed internal adult evidence gates only the experiment; the product remains adult-only. Policy principals are provisioned by the external Policy Principal Provisioning Boundary, never by a bare Firebase token. |
| Observability and cost | Signals avoid unbounded metric labels. Each paid operation records all applicable attribution categories. | PASS | [ADR-0006](adrs/0006-single-vps-container-and-observability-boundary.md) fixes JSON/OTLP signals, cardinality prohibitions, exact retention/alerts, cost accounting, and failure isolation. Paid per-request operations do not exist. |
| Risk-based testing | Tests map to invariants, acceptance criteria, failure modes, and compatibility risks. | PASS | [data-model.md](data-model.md#fixture-and-test-evidence-map) maps every risk family to fixtures and evidence; [quickstart.md](quickstart.md) provides the corresponding contract, concurrency, security, offline, experiment, browser, recovery, rollback, capacity, and cost validation entry points. |
| Container delivery | Deployable backends use non-root images, lifecycle checks, Compose, immutable digests, compatible migrations, and behavior-compatible local substitutes. | PASS | [ADR-0006](adrs/0006-single-vps-container-and-observability-boundary.md) selects one multi-stage non-root application image, PostgreSQL and local collector containers, explicit migration one-shot, health/drain behavior, immutable digests, external backup, and Ansible-owned production rollout; [quickstart.md](quickstart.md#2-build-migrate-and-start-the-local-topology) defines evidence. |
| Accessibility and localization | Web, Android, and iOS impact is explicit. Text, locale, pronunciation, and assistive behavior are covered. | PASS | TypeSpec carries locale, direction, script, region, autonym, semantic copy, typed plural/number arguments, and no platform view types. [quickstart.md](quickstart.md#9-accessibility-localization-and-browser-acceptance) requires WCAG 2.2 AA, keyboard/focus/error, RTL/NFC, screen-reader, and actual latest-two-browser evidence; non-applicable pronunciation/date/currency/payment behavior remains explicit. |
| Simplicity and ADRs | Added infrastructure has a measured requirement. Every constitution-triggered decision has an ADR. | PASS | ADR-0001 through ADR-0006 record module/data ownership, PostgreSQL persistence/migration, TypeSpec/UI contract, Firebase/security trust, offline/timing/client coordination, and VPS/container/telemetry choices. Each rejects unneeded microservices, Kafka, Redis, Kubernetes, and generalized platforms. |

Both constitution gates pass. No violation or unexplained complexity is present.

## Project Structure

### Documentation (this feature)

```text
specs/001-language-profile-onboarding/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── package.json
│   ├── package-lock.json
│   ├── main.tsp
│   ├── tspconfig.yaml
│   ├── v1/
│   ├── fixtures/v1/
│   └── generated/        # derived; CI output, never hand-edited
├── adrs/                 # ADR-0001 through ADR-0006
└── tasks.md             # created only by a later $speckit-tasks command
```

Generated OpenAPI, JSON Schema, SDK inputs, and documentation are derived artifacts and
must never be edited manually. The complete `contracts/generated/` trees are committed
tracked baselines; they are not Git-ignored.

### Source Code (repository root)

Target structure after the relevant foundational phases (Phase 1 scaffold plus later
module, test-package, and migration work). Phase 1 creates compilable crate manifests,
minimal stubs, and directory placeholders; not every physical subdirectory below exists
until the phase that introduces that layer or suite.

```text
backend/
├── Cargo.toml
├── crates/
│   ├── shared_kernel/src/             # product IDs and server-time primitives only
│   ├── identity_access/src/{domain,application,infrastructure,interface}/
│   ├── language_profile/src/{domain,application,infrastructure,interface}/
│   ├── onboarding/src/{domain,application,infrastructure,interface}/
│   ├── api_runtime/src/{composition,config,http,workers,observability}/
│   ├── test_support/src/              # test-only helpers; production must not depend
│   └── lewo_tests/tests/              # integration suites; quickstart filter prefixes
├── migrations/{identity_access,language_profile,onboarding}/
└── dependency-probes/                 # standalone gate workspace; not a workspace member

web/
├── src/
│   ├── app/
│   ├── features/onboarding/{domain,application,infrastructure,interface}/
│   ├── shared/{contracts,i18n,accessibility}/
│   └── service-worker/   # first-party hashed-shell caching only
├── public/               # fixed public metadata/assets; no authenticated data
└── tests/{contract,component,e2e,offline,accessibility}/

deploy/
├── Containerfile         # Node build stage + Rust build stage + non-root runtime
└── compose.yaml          # application, PostgreSQL, local OTLP collector
```

**Structure Decision**: Three business crates make domain/application/infrastructure/
interface boundaries and schema ownership enforceable while preserving one process. The
composition crate may depend on module interfaces; business modules depend only on the
minimal shared kernel and declared ports/events. The Vue feature mirrors the same
separation but introduces no router, global state library, or general UI DSL for this
single flow. The one runtime image serves the web build and API same-origin. Production
inventory, TLS proxy, secrets, host configuration, backups, telemetry sinks, and rollout
orchestration remain in an external Ansible repository; this repository owns build
contexts and local Compose validation only. [ADR-0001](adrs/0001-modular-monolith-boundaries.md)
and [ADR-0006](adrs/0006-single-vps-container-and-observability-boundary.md) record the
boundary and deployment consequences.

## Design Artifact Map

| Concern | Authoritative design evidence |
|---------|-------------------------------|
| Domain entities, PostgreSQL ownership, state transitions, locks, idempotency, retention, and internal events | [data-model.md](data-model.md) |
| Wire operations, semantic ScreenDocument, events, mutation results, and typed errors | [contracts/](contracts/) |
| Technology, trust, timing, dependency, and bounded rollout research | [research.md](research.md) |
| Consequential architecture, persistence, contract, provider, offline, and deployment choices | [adrs/](adrs/) |
| Requirement/risk validation scenarios and expected evidence | [quickstart.md](quickstart.md) |

The detailed fixture matrix maps identity, profile, operation, event, offline, experiment,
localization/accessibility, migration, capacity, and failure-mode invariants to the
selected test layers. It is validation design only; implementation work is intentionally
deferred to a later `$speckit-tasks` command.

## Complexity Tracking

No constitution violations require complexity tracking.
