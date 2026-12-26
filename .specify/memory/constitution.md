# Lewo Constitution

## Core Principles

### I. Domain Model First

A `Lexeme`, a `Sense`, a `Concept`, a `LearningUnit`, a `Review`, a `Probe`, a
`SkillState`, and a `ReviewSchedule` MUST be separate domain concepts.

- A `Lexeme` is a dictionary unit of exactly one catalogue language: a normalized written
  form with a subject type.
- A `Concept` is a language-independent meaning.
- A `Sense` is one meaning of one `Lexeme` and MUST refer to exactly one `Concept`.
  `Sense`s of different languages that refer to the same `Concept` are translations of
  each other.
- A `LearningUnit` is a user's unit of study. It MUST refer to exactly one `Concept`. A
  `Ready` `LearningUnit` MUST have one `Sense` of that `Concept` for every language in its
  `LanguageSet`.

The system MUST support words, expressions, and grammar patterns as distinct `Lexeme`
subject types. Canonical domain rules MUST NOT depend on screen structure, client
widgets, or AI provider output formats.

`Lexeme`, `Sense`, `Concept`, translations, and usage examples MUST belong to a shared
linguistic knowledge base. `LearningUnit`, `Review`, `SkillState`, and `ReviewSchedule`
MUST belong to one user. Deleting a user's data MUST NOT require deleting shared
knowledge. Shared knowledge MUST NOT contain a user's personal data.

Rationale: These boundaries prevent translation ambiguity, keep learning state auditable
across languages and clients, and let knowledge obtained for one user serve all users.

### II. Contract-First Development with TypeSpec

Externally consumed contracts MUST be defined before their implementation. TypeSpec
MUST be the canonical source when it can express the wire shape, constraints, and
version metadata. An ADR MUST name another canonical format when TypeSpec cannot express
a required contract.

This rule applies, when relevant, to:

- HTTP APIs;
- backend-driven screen documents;
- analytics event envelopes;
- asynchronous message schemas; and
- shared wire models.

OpenAPI, JSON Schema, Protocol Buffers, SDK inputs, and documentation emitted from
TypeSpec are derived artifacts. Generated artifacts MUST NOT be edited manually.
Generation MUST use pinned tool versions and configuration. Generated output MUST remain
stable when canonical sources, tool versions, and configuration are unchanged. CI MUST
regenerate derived artifacts and fail on any unexplained repository diff.

A breaking contract change MUST have an explicit version, migration guidance, and
consumer compatibility tests. TypeSpec MUST NOT be the source of truth for database
schemas, internal domain entities, or UI implementation details.

Rationale: Contract-first work makes consumer impact visible before code changes and
prevents wire-schema drift.

### III. Semantic Backend-Driven UI

Onboarding and every screen with an experiment on its structure MUST be backend-driven
screens. Vocabulary and learning screens MAY be client-owned screens over a data API: the
client then owns their sections, order, and components, and the backend MUST still own the
domain rules, data, limits, errors, eligibility, and feature flags they show. A
specification MUST state which kind each of its screens is. The rules below on screen
structure and screen contracts apply to backend-driven screens.

The backend MUST own:

- screen sections and their order;
- semantic component variants and section data;
- eligibility, feature flags, and experiment assignments; and
- declarative actions limited to allowlisted types and schema-defined parameters.

Clients MUST own:

- the internal layout of complex components that contain client-managed subviews or state;
- local UI state and animations;
- accessibility behavior;
- interactions that require multiple local UI events, continuous input, or device APIs;
- native navigation and platform permissions; and
- audio recording and playback.

Screen contracts MUST use semantic components. They MUST NOT contain executable code,
arbitrary scripts, platform-specific view classes, or unrestricted navigation targets.
Every component and action type MUST belong to a versioned allowlist.

Clients MUST report supported schema versions, component types, and variants. An unknown
optional component MUST be ignored without breaking the screen. Every required component
MUST define a fallback that the requesting client supports in its reported capabilities.

Rationale: This split permits backend composition without turning remote data into
executable client code or erasing native platform behavior. Screens whose structure is not
varied remotely do not carry the cost of a screen document.

### IV. Experimentation from the First Release

Feature flags and experiments MUST be separate concepts. Experiment assignment MUST be
deterministic and sticky for one explicit experiment version. Assignment MUST NOT count
as exposure. Exposure MUST be recorded only after the client confirms that experimental
content was rendered.

Every experiment MUST define:

- a hypothesis;
- one primary metric;
- guardrail metrics;
- a target population;
- exclusion rules;
- variants;
- an assignment unit; and
- start and stop conditions.

An experiment involving children MUST define child-specific eligibility rules. It MUST
have recorded approval from named privacy and product-safety owners before activation.
Privacy, consent, security, and payment protections MUST NOT be weakened by an experiment.

Rationale: Assignment and exposure measure different events. Their separation prevents
biased analysis and protects users from unsafe variants.

### V. Modular Architecture

The system MUST start as a modular monolith. A specification MAY propose distribution
only when it documents an independent scaling, isolation, availability, or deployment
requirement that a modular monolith cannot meet.

Modules MUST communicate only through documented public application interfaces or
versioned events. A module MUST NOT read or modify another module's internal data.
Module boundaries MUST be represented in code structure and enforced by automated tests.
Infrastructure framework types and behavior MUST NOT leak into any domain model concept
or domain rule.

Rationale: Explicit ownership keeps change local. Distribution remains a measured
response to a stated constraint.

### VI. Deterministic Learning Core

Review scheduling, correctness evaluation, accepted word forms, review history, and
skill-state updates MUST be reproducible. The same canonical inputs, rule version, and
server reference time MUST produce the same result. Canonical review events MUST record
their inputs, result, rule version, and server time.

The default review experience MUST NOT require the user to choose `Easy` or `Hard`.
A correct answer MUST map to the normal successful outcome. An incorrect answer MUST map
to the failed outcome. A user MAY enable optional `Easy` and `Hard` feedback.

A `LearningUnit` MUST have one `ReviewSchedule`. It MAY have multiple states scoped by
language, direction, and skill. The system MAY ask more probes for weaker skills while
reviewing the `LearningUnit` as one unit.

Rationale: Deterministic rules support audit, replay, offline reconciliation, and fair
learning behavior.

### VII. AI Is an Untrusted External Dependency

AI output MUST be structured and validated against a versioned schema. AI output MUST NOT
directly modify canonical domain data. Generation, validation, and judging MUST be
separate stages with separate recorded decisions.

Every AI operation MUST record:

- logical capability;
- provider and model;
- prompt template identifier and version;
- input and output token usage when the provider reports it;
- latency and retries;
- estimated and billed cost when available;
- validation results;
- judge results;
- final decision; and
- trace correlation identifiers.

An unavailable usage or cost field MUST be recorded as unavailable with a reason. AI
providers and models MUST be replaceable through provider-neutral interfaces and
configuration.

An automatic acceptance rule MUST state numeric limits for false acceptance and the
minimum evaluation sample size. It MUST cite a versioned evaluation dataset. A model's
reported confidence MUST NOT authorize acceptance by itself. An applicable deterministic
check or approved dictionary source SHOULD run before an AI judge. A skipped applicable
check MUST have a recorded reason.

Rationale: Schema validation, staged decisions, and measured evaluations contain model
errors and make cost and behavior auditable.

### VIII. Offline-First and Idempotent Operations

Clients MUST support user journeys during intermittent connectivity when those journeys
do not require a live external decision. Every user-created operation MUST have a stable,
client-generated identifier. A retry with the same identifier and payload MUST produce
one logical mutation.

Every offline mutation MUST define synchronization ordering, conflict detection, conflict
resolution, and user-visible recovery behavior. Backend-driven screen documents,
experiment assignments, learning content, and pending review actions MUST define cache
scope, expiration, and stale-data behavior.

Server time and client time MUST NOT be interchangeable. Canonical ordering, expiration,
and scheduling decisions MUST use an explicit server time or recorded server offset.

Rationale: Stable operation identity and explicit time rules prevent duplicate progress
and inconsistent review state after reconnection.

### IX. Security, Privacy, and Child Safety

The system MUST follow least privilege. Secrets MUST NOT be committed to source control
or included in container image layers. Every external input MUST be validated against
explicit type, size, and content constraints before use.

Every feature MUST explicitly address authentication, authorization, ownership checks,
rate limits, auditability and required audit events, data export, and data deletion. A
feature that affects children's data, voice recordings, generated content, parental
access, teacher access, or consent records MUST include a separate threat analysis and
privacy analysis.

Raw prompts and model context MAY contain personal data. Each AI capability MUST define
retention duration, access scope, redaction rules, and deletion behavior before production
use.

Rationale: Child and voice data create distinct harms. They require explicit controls,
not inheritance from general account security.

### X. Observability and Cost Accountability

Production operations MUST emit structured logs, metrics, and distributed traces with
correlation identifiers. Identifiers with unbounded value sets MUST remain in logs or
traces. They MUST NOT be metric labels.

The system MUST measure:

- request latency and error rates;
- background job state and terminal outcome;
- AI token usage;
- AI and media cost;
- retries and fallbacks;
- generated-content rejection rates;
- experiment assignment and exposure;
- synchronization failures; and
- review outcomes.

Every paid operation MUST be attributable to a user, subscription, purchased limit,
internal operation, or system retry. When more than one applies, all applicable
attributions MUST be recorded.

Rationale: Bounded metrics remain operable. Attribution connects reliability and product
decisions to their actual cost.

### XI. Testing Is Part of the Feature

Every specification MUST define a test strategy that maps tests to stated invariants,
acceptance criteria, failure modes, and compatibility risks. A test type MAY be omitted
only when the specification records why it cannot reduce a stated risk.

The strategy MUST consider, when relevant:

- domain unit tests and property-based tests;
- database integration and migration tests;
- API contract and consumer compatibility tests;
- schema fixture tests;
- end-to-end and offline synchronization tests;
- accessibility and localization tests;
- security, load, and fault-injection tests;
- AI evaluation datasets;
- experiment A/A tests; and
- backup and restore tests.

Test selection MUST trace to risks recorded in the specification. An arbitrary coverage
percentage MUST NOT replace risk coverage or acceptance evidence.

Rationale: A feature is not complete until its failure modes and compatibility claims
have executable evidence.

### XII. Container-First Delivery

Every deployable backend process MUST have a multi-stage Dockerfile. Its production stage
MUST run as a non-root user. Each process MUST support graceful shutdown, readiness and
liveness checks, and structured configuration.

Docker Compose MUST support local development and integration testing with the same
deployable images and service dependencies used in production. A managed production
service MAY use a local substitute. The substitute MUST match every API version,
configuration behavior, and failure mode exercised by production-relevant tests.

Production deployments MUST reference immutable image digests. Database migrations MUST
be explicit, reviewed, and compatible with the documented deployment and rollback
procedure.

Rationale: Reproducible images and explicit lifecycle behavior reduce differences between
development, testing, and production.

### XIII. Accessibility, Localization, and Native Platforms

Accessibility and localization MUST be acceptance requirements. The product MUST support
web, native Android, and native iOS clients. Shared contracts and cross-platform behavior
MUST be reused. UI implementation details SHOULD remain native to each platform.

Specifications and contracts MUST address language identifiers, writing systems, text
direction, Unicode normalization, pluralization, pronunciation, and locale-specific
formatting when the feature handles language or user-visible text.

Rationale: Language learning fails when text identity or pronunciation is implicit.
Native accessibility behavior also differs by platform and requires platform-level evidence.

### XIV. Simplicity and Measurable Decisions

The project MUST NOT introduce microservices, event streaming platforms, Kubernetes,
custom frameworks, or additional infrastructure without a documented requirement and a
comparison with the current design.

An ADR MUST record a decision that adds or changes a module boundary, data owner,
persistence technology, external contract style, deployment unit, external provider,
security trust boundary, or infrastructure platform. An ADR MUST also record a decision
whose reversal requires a data or contract migration, a coordinated client release, or a
new production dependency. Every feature specification MUST satisfy the Specification
Requirements below.

Rationale: Named triggers make architectural review consistent and keep complexity tied
to measurable needs.

### XV. Storage-First Knowledge Acquisition

Before calling an external knowledge provider, including an LLM, translation service,
dictionary, or corpus, the system MUST look up its own knowledge base. A provider request
MUST ask only for knowledge that the knowledge base lacks.

A provider result whose source licence permits storage MUST be persisted with its
provenance before use. Provenance MUST record the source, source version, licence,
retrieval time, and, for AI output, every field required by Principle VII. A result that
has not passed the stages of Principle VII MUST remain a candidate and MUST NOT be served
as canonical knowledge. A source whose terms forbid storage MUST be marked as such, and
its results MUST NOT enter the knowledge base.

No storage layer MAY retain data indefinitely. Raw provider responses, candidates, and
canonical knowledge MUST each have a retention period and a revalidation or removal rule
recorded in an ADR before the first production use of a provider. Knowledge that is kept
only while a source confirms it, and is removed by a recorded rule after that, satisfies
this requirement without a fixed period.

Rationale: Fetching each piece of knowledge once and reusing it lowers cost and latency as
usage grows, while provenance and retention keep reuse lawful and auditable.

### XVI. Shared Learning Is Explicit

A user's vocabulary, `LearningUnit`s, and progress MUST be visible to another user or group
only after that user's explicit consent. Consent MUST be revocable and MUST be checked by
the server for every access. Group membership and group roles MUST be explicit, and each
role MUST state its permitted operations. Adult access to a child's data MUST also satisfy
Principle IX.

Rationale: Shared learning is valuable only when each person controls what others see.

## Specification Requirements

Every feature specification MUST include each item below. An item that does not apply
MUST remain present with a specific reason.

- Measurable acceptance criteria. Each criterion MUST state an observable outcome and a
  pass or fail threshold.
- Failure modes. Each mode MUST state its trigger, data-integrity effect, retry or
  fallback, and user-visible result.
- Security and privacy impact. Child safety, consent, ownership, retention, export, and
  deletion MUST be addressed when affected.
- Offline behavior. The specification MUST cover operation identity, idempotency,
  synchronization, conflicts, caches, pending actions, and time sources.
- Compatibility impact. The specification MUST identify affected contracts, schema
  versions, clients, consumers, and fallbacks.
- Observability requirements. Required logs, metrics, traces, correlation, and alert
  thresholds MUST be stated.
- AI and infrastructure cost impact. Paid operations MUST state every applicable
  attribution category and a measurable budget or explicit absence of cost.
- Migration requirements. Data, contract, content, client, deployment, and rollback
  effects MUST be stated.
- A risk-based test strategy. It MUST map selected test types to requirements and failure
  modes.

A specification that affects canonical learning concepts MUST state domain invariants.
A specification that exposes a contract MUST identify its canonical TypeSpec source or
the ADR for an exception. A specification that introduces an experiment MUST include all
experiment fields required by Principle IV.

## Delivery and Compliance

Every plan MUST perform a Constitution Check before research and repeat it after design.
A violation MUST name the violated rule, evidence, rejected compliant alternative,
mitigation, and ADR. An unexplained or unjustified violation MUST stop planning.

Tasks MUST trace to specification requirements, risks, and contracts. Required tests and
cross-cutting work MUST be scheduled before the affected story is declared complete.
External contract generation and compatibility fixtures MUST precede consumer
implementation.

CI MUST verify contract generation, module boundaries, required tests, migration safety,
container configuration, and secret scanning when those controls apply. Reviewers MUST
reject implementation that violates an unexplained constitution rule.

## Governance

This constitution governs all specifications, plans, tasks, implementation, and review.
When another project artifact conflicts with it, this constitution takes precedence.
A plan that violates it MUST identify and justify the violation under Delivery and
Compliance.

The development tooling of the repository, namely the development orchestrator in
`agent-orchestration/` and the agent policies in `.agent/`, is not part of the product. A
small direct change to it MAY be made without a specification, plan, or task set when the
repository workflow in `AGENTS.md` allows it. Such a change MUST still keep secrets out of
source control (Principle IX) and MUST carry focused tests (Principle XI).

An amendment MUST include a documented rationale, impact analysis, migration plan when
applicable, semantic version change, and ratification date. The amendment record MUST
receive explicit approval before merge.

Version changes follow semantic versioning:

- MAJOR for a backward-incompatible governance change or principle removal or redefinition;
- MINOR for a new principle, section, or materially expanded obligation; and
- PATCH for a clarification that does not change required behavior.

The original ratification date MUST remain unchanged. The last-amended date MUST change
for every approved amendment. Each specification, plan, task set, and implementation
review MUST record constitution compliance or an explicit, justified violation.

**Version**: 3.0.0 | **Ratified**: 2026-07-19 | **Last Amended**: 2026-12-26
