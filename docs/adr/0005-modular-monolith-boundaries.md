# ADR 0005: Modular Monolith Boundaries

- **Old path**: `specs/001-language-profile-onboarding/adrs/0001-modular-monolith-boundaries.md` (ADR 0001 of feature 001)
- **Status**: Accepted; amended by [ADR 0002](0002-knowledge-and-learning-modules.md), which adds the modules `knowledge` and
  `learning`, and by [ADR 0008](0008-account-policy-boundary.md), which adds the module `account_policy`: the three domain modules
  below are now six. Requirement identifiers below are those of feature 001.
- **Date**: 2026-07-19
- **Decision owners**: Backend and product architecture
- **Related requirements**: FR-AUTH-004 through FR-AUTH-011, FR-LS-001 through
  FR-LS-012, FR-SCR-001 through FR-SCR-011, FR-EXP-001 through FR-EXP-017,
  CL-002, CL-004, DM-001 through DM-012

## Context and evidence

The feature introduces internal identity mapping, product access and consent policy,
versioned language profiles, semantic onboarding delivery, and one bounded experiment.
The projected first-year population is approximately 1,000 users, the measured workload
is 25 concurrent onboarding sessions, and the infrastructure budget is at most USD 100
per month. Nothing in the approved specification establishes independent scaling,
availability, isolation, or deployment requirements for any of these capabilities.

The constitution requires a modular monolith, explicit data ownership, communication
through public application interfaces or versioned events, and framework-free domain
rules. It also rejects generalized experimentation, analytics, and offline platforms for
this slice. Keeping policy evaluation in-process avoids a new availability dependency at
the fail-closed access boundary required by CL-004.

## Decision

Implement one Rust modular monolith with three domain modules and one composition layer:

1. `identity_access` owns `ProductUser`, external identity mappings, account lifecycle,
   deleted-identity tombstones, product-access policy, required-consent policy, adult
   experiment-eligibility evidence, and its identity/policy audit records. Its public
   application interface authenticates an
   already verified external principal, evaluates access then consent in the specified
   precedence, resolves or creates a product identity, and returns a provider-neutral
   eligibility decision. It also exposes a provider-neutral policy-principal
   provisioning port or command used exclusively by the external **Policy Principal
   Provisioning Boundary**. That future registration/account-policy capability owns
   production authentication, authorization, and operational interface for provisioning;
   it MUST NOT write private PostgreSQL tables directly. Local, contract, integration,
   and staging tests use bounded synthetic fixtures. Missing, stale, ambiguous, or
   unreliable provisioning continues to fail closed. No valid Firebase token alone
   creates allowed access or satisfied consent. Registration, consent collection, age
   collection, and account-policy administration remain outside this feature. Production
   guided onboarding remains blocked until the real producer and its access/consent
   evidence are operational.
2. `language_profile` owns the versioned language catalogue view used for validation,
   the active profile head, the stable server-issued `AccountBindingId` mapping on that
   head, immutable `LanguageSet` versions, profile mutation authorization and
   idempotency state, its profile/operation audit records, and the feature-local
   profile outbox.
3. `onboarding` owns onboarding sessions, capability negotiation, document-resolution
   attempts and issued `ScreenDocument` metadata, the one named experiment and its
   assignments, onboarding event ingestion, counted exposures, completion association,
   derived experiment
   outcomes, and its screen/experiment safety audit records. It is not a reusable
   experimentation or analytics platform.
4. `api_runtime` is a composition layer, not a domain module. It wires Axum routes,
   authentication middleware, application services, PostgreSQL adapters, bounded worker
   loops, configuration, health checks, and telemetry. It owns no canonical business
   data.

Each domain module is represented as a separate Cargo workspace crate. Inside each crate,
`domain`, `application`, `infrastructure`, and `interface` namespaces make dependency
direction explicit. Domain code may depend only on its own value types and a deliberately
small shared kernel containing product-generated identifiers—including opaque
`ProductUserId` and `AccountBindingId` representations—and server-time abstractions.
Axum, Tower, SQLx, Serde wire models, Firebase models, and OpenTelemetry types do not enter
domain entities or rules.

Module interaction uses documented application ports. Each owner exposes a bounded audit
export/deletion contribution rather than writing another module's private audit tables.
The one asynchronous interaction
needed by this slice is a versioned `FirstLanguageSetAcceptedV1` internal event emitted by
`language_profile` and consumed idempotently by `onboarding`. PostgreSQL schemas mirror
module ownership, and production database roles prevent a module adapter from reading or
writing another module's private tables. Automated architecture tests reject forbidden
crate dependencies and cross-schema SQL.

`ProductUserId` is a product-generated UUID and remains the canonical internal owner and
experiment assignment unit. It is never replaced by `AccountBindingId` for backend
authorization or persistence. `AccountBindingId` is a distinct server-generated UUIDv4
owned by `language_profile` and shared only as an opaque representation through the
shared kernel; it is the public offline partition alias, not an authority key ([ADR 0007](0007-account-binding-id.md)).
A `ProductUser` may have no binding before a language-profile head is initialized; each
head has exactly one binding that remains stable while the head exists. Binding is not
pre-created in `identity_access`.
An external identity is the exact configured issuer plus subject pair; the provider UID
is only the subject half of that mapping and never becomes an entity identifier. Policy
principals and mappings remain internal to `identity_access`. Conflicting mappings that
prevent safe account resolution surface publicly as HTTP 409
`account_access_unavailable` without issuer, subject, or competing ProductUser details.

The eligibility and consent boundary remains an in-process application interface. Product
access and required consent come from internal persisted policy rows and fail closed when
unknown or unavailable. Confirmed-adult evidence also comes from internal persisted age
evidence initially. Missing, conflicting, unknown, or unavailable adult evidence disables
experiment assignment and returns ordinary guided onboarding; it does not block an
otherwise eligible user's profile flow. The product remains adult-only and does not add a
known-child state to onboarding.

## Dependency rationale

Rust workspace crates provide compiler-enforced dependency direction without a custom
framework. Tokio, Axum, Tower, Serde, SQLx, tracing, and OpenTelemetry remain adapters in
the application or infrastructure layers because they directly satisfy the runtime,
HTTP, serialization, persistence, and observability requirements. No service framework,
message broker, cache server, or dependency-injection framework is introduced.

## Alternatives considered

- **Separate identity, profile, screen, experiment, analytics, and eligibility services**:
  rejected because there is no independent scaling or isolation evidence, while network
  failure would complicate a fail-closed boundary and exceed the cost target.
- **A fourth standalone experiment platform module**: rejected because one named,
  versioned experiment does not justify a generalized platform. Experiment behavior stays
  cohesive with onboarding.
- **A separate eligibility process**: rejected because CL-004 selects internal persisted
  policy and the modular monolith can enforce its trust and availability requirements.
- **A single unstructured application crate**: rejected because it would not make data
  ownership or dependency direction testable.
- **Using Firebase UID as `ProductUserId`**: rejected because it couples every product
  entity and migration to one provider, violates DM-002, and risks rebinding retained data.

## Consequences

- One process and database transaction boundary make the first-access and profile
  invariants straightforward to enforce.
- Feature behavior can be tested through public module ports without HTTP or provider
  types.
- A module may evolve internally without coordinating every other module, but public port
  and event changes require compatibility tests.
- Cross-module reporting must use application queries, projections, or versioned events;
  direct joins across private schemas are intentionally unavailable.
- The Rust workspace contains more crates than a flat prototype, but the boundaries are
  consequential data-owner boundaries required by the constitution rather than deployable
  units.

## Risks and mitigations

- **Boundary erosion**: architecture tests, schema-scoped database roles, and review rules
  reject imports and SQL that bypass public ports.
- **Shared-kernel growth**: only opaque identifiers (including `ProductUserId` and
  `AccountBindingId` representations) and server-time abstractions are admitted; shared
  business rules, binding generation, and persistence stay with an owner module.
- **Policy outage fails closed**: the policy data is stored in the same PostgreSQL
  deployment and read through a narrow port; readiness and fault tests verify explicit
  `eligibility_unavailable` outcomes.
- **Cross-module event lag biases experiment results**: the profile outbox is durable,
  consumer handling is idempotent, analysis excludes windows with eligible backlog, and
  lag is measured and alerted.
- **Privacy leakage through module APIs**: ports carry `ProductUserId` for internal
  authority, may return public `AccountBindingId` where the wire contract requires it,
  and never carry raw tokens, raw external subjects, selected-language metric labels,
  binding values as telemetry labels, or unrelated policy evidence.

## Constitutional compliance

This decision implements Principles I, IV, V, VIII, IX, X, XI, and XIV. It preserves
domain independence from UI and providers, keeps assignment distinct from exposure,
records explicit data ownership, and introduces no distributed platform. Learning-core
and AI principles are not activated because the feature creates no `LearningUnit` and
uses no AI. The module boundary and data ownership change are recorded here as required
by Principle XIV.

## Reversal and migration

A module may become a separate process only after measured scaling, isolation,
availability, or deployment evidence demonstrates a monolith limitation. Extraction must
first stabilize its application port as a versioned TypeSpec wire contract, replace its
in-process calls with an outbox/inbox boundary, backfill data into storage owned by the new
process, dual-read or shadow-check results, and then cut over with a rollback window. The
canonical `ProductUserId` and event identities remain unchanged. A failed extraction rolls
traffic back to the in-process adapter while the original PostgreSQL ownership remains
authoritative.
