# ADR 0003: TypeSpec v1 Contracts and Compatible Semantic Screens

- **Status**: Accepted
- **Date**: 2026-07-19
- **Decision owners**: API and client architecture
- **Related requirements**: FR-AUTH-003, FR-AUTH-006, FR-AUTH-011,
  FR-SCR-001 through FR-SCR-011, FR-EXP-009 through FR-EXP-011, FR-EXP-016,
  FR-OFF-002 through FR-OFF-004, FR-OFF-010, FR-SEC-002, FR-A11Y-006 through
  FR-A11Y-010

## Context and evidence

The web client consumes profile reads and mutations, capability negotiation, semantic
screens, experiment delivery, event ingestion results, offline operation envelopes, and
typed errors. Future native clients are compatibility consumers. Screen schema 1 must
survive unknown optional sections, supply compatible fallbacks for every required
section, and exclude executable or platform-specific content. Breaking API or screen
changes require a major version and 180 days of prior-major support.

The approved wire shapes are expressible in TypeSpec. Relational invariants, canonical
payload hashing, authorization, Unicode semantic checks, and timing-evidence verification
are behavior rather than wire shape and remain application responsibilities. Therefore no
exception canonical format is necessary.

## Decision

Use TypeSpec as the sole canonical external contract source under
`specs/001-language-profile-onboarding/contracts`. The service namespace is
`Lewo.Contracts.AuthenticatedLanguageProfileOnboarding.V1`, mounted at `/api/v1`.
TypeSpec compiler, HTTP, OpenAPI, OpenAPI 3, and JSON Schema packages are pinned together
at 1.14.0 in an exact npm lockfile and run on Node.js 24.18.0 LTS.

The v1 source set defines four public operations:

- resolve an onboarding `ScreenDocument` from `ClientCapabilities` and a client-generated
  operation ID;
- read the authenticated user's language profile;
- submit one profile mutation by operation ID; and
- ingest one typed onboarding event.

It also defines provider-neutral bearer authentication, bounded typed errors including
HTTP 409 `account_access_unavailable` for identity-mapping conflicts, eligibility
failure outcomes, account access outcomes, profile results, all seven approved onboarding
event variants, exposure `counted` versus `diagnostic_only` results, and the distinction
among `occurredAt`, `receivedAt`, and `canonicalExposureAt`. The internal eligibility and
consent application port is intentionally absent because ADR 0001 keeps it in-process;
only its externally observable outcomes are TypeSpec models. Identity resolution precedes
every protected operation, so each operation's 409 response union can return
`account_access_unavailable` while remaining distinct from operation-ID, event-ID, and
LanguageSet-version conflicts. The same code is a `SynchronizationFailureCode` because a
pending mutation may encounter the mapping conflict during synchronization. Error context
never contains issuer, external subject, competing ProductUser identifiers, or other
mapping details; an unchanged automatic retry does not resolve the conflict.

Generation emits OpenAPI 3.1 and JSON Schema into committed
`contracts/generated/openapi/` and `contracts/generated/json-schema/` directories. Those
documents, SDK inputs, and rendered documentation are derived and are never edited
manually. The generated trees are tracked Git artifacts and are not ignored. Future CI
removes the generated output, regenerates from the lockfile and pinned configuration,
fails on `git diff --exit-code`, fails when `git ls-files --others --exclude-standard`
finds unexpected generated files, and compares a second clean temporary project-copy
generation by path and byte hash. Approved fixtures validate against emitted schemas.
Any later SDK generator consumes generated OpenAPI or JSON Schema; it does not become
another canonical source.

### Semantic screen contract

`ScreenDocument` contains document and schema versions, catalogue snapshot/version,
issue and expiry times, the separately authorized operation expiry, presentation locale
and direction, allowlist versions, assignment delivery state, ordered sections, the
pseudonymous server-issued `AccountBindingId`, and the opaque server timing anchor. It
never carries a token, raw external identity, internal `ProductUserId`, CSS, arbitrary
HTML, script, URL, platform view class, or unrestricted navigation command.
`LanguageProfileView` likewise exposes `AccountBindingId` rather than `ProductUserId`.
TypeSpec remains the sole canonical external contract source for these shapes
(ADR 0007).

Required sections are a closed union of allowlisted semantic components and always carry
a typed fallback from the same supported set whose component type, variant, and actions
can be supported independently of the primary. Initial required component semantics are
role explanation, language-role selection, compact profile selection, confirmation, and
submission. Learning-language selection uses `language_role_selector` / `guided` as
primary and the distinct baseline `learning_language_selector_fallback` / `default` as
fallback; the compact guided fallback reuses that baseline learning selector so a client
without `language_role_selector` / `guided` can still complete learning-language
selection. Known optional components such as progress and validation summary are also
typed. A narrowly bounded forward-compatible extension envelope contains only an
allowlisted component type/version/variant tuple and localized text copy. It has no
action, URL, script, markup, navigation, or opaque-data field; an older client skips an
unsupported tuple.

Actions are a closed, versioned union limited to advance, go back, confirm role, submit
language profile, and exit onboarding. The client reports supported schema versions,
component types, variants, action types, platform, application version, and requested
locale. The backend chooses the highest mutually supported schema and only emits required
content with a supported fallback. The Vue client owns actual layout, form state, focus,
keyboard behavior, error association, localization rendering, animation, navigation, and
device behavior. A document rejected for forbidden or incompatible content invokes a safe
local screen and a diagnostic event rather than partial execution. A typed compatibility
failure returns server-created document-attempt, session, and correlation identifiers so
that event remains owner-verifiable, but it authorizes no profile mutation.

User-visible fallback text is NFC and bounded, but message identifiers plus bounded typed
text/integer/number arguments are preferred so the client can apply locale plural and
number rules. Language option IDs remain opaque; direction, script, region, localized
name, autonym, and current support annotation are explicit catalogue/profile fields. The
platform discriminator allows web, Android, and iOS without importing a platform view
type; web is the sole implemented consumer in this feature.

### Versioning and compatibility

The initial HTTP contract major is `v1` and screen schema is `1`. Additive optional fields
and new optional sections are allowed only when old consumers safely ignore them. A
breaking wire, required-component, action, or semantic change introduces a new major,
migration guidance, and consumer fixtures. The previous major remains served for 180
days. Stable operation IDs are explicit so generated SDK names do not drift.

TypeSpec bounds strings and collections and identifies the 16 KiB JWT and event-envelope,
64 KiB mutation, and 256 KiB screen limits in documentation where aggregate HTTP byte
limits cannot be expressed structurally. Axum/Tower enforce aggregate bytes before body
deserialization. Application tests enforce target-set uniqueness, NFC semantics,
allowlist membership, hashes, ownership, expiry, and timing evidence. These behavioral
checks do not create a competing schema source.

## Dependency rationale

The official TypeSpec compiler and official HTTP, OpenAPI, OpenAPI 3, and JSON Schema
libraries directly satisfy the constitution's contract-first and generated-artifact
rules. Matching 1.14.0 versions avoid emitter/compiler skew. Node 24 LTS supplies a
supported, reproducible build runtime. No REST or TypeSpec versioning library is required
for this first explicit `/api/v1` namespace; adding one without a second version would
increase configuration without changing behavior.

## Alternatives considered

- **Hand-written OpenAPI or JSON Schema**: rejected because duplicated models drift and
  generated formats are constitutionally derived.
- **Rust Serde structs as the contract source**: rejected because they couple consumers to
  backend implementation and cannot serve future native clients independently.
- **A free-form JSON component tree or pixel-level layout DSL**: rejected because it would
  erase client accessibility and platform ownership and expand the remote execution
  surface.
- **Arbitrary HTML, URL, or command fields**: rejected because allowlist validation cannot
  make unrestricted executable or navigation content safe.
- **A third-party generalized backend-driven UI system**: rejected because the five
  semantic components and two variants do not establish the need for another framework or
  contract dialect.
- **Putting internal eligibility policy on a wire**: rejected because its owner and
  consumer are in one process; only public outcomes need external schemas.

## Consequences

- Backend and web work can validate against one versioned contract before implementation.
- Generated artifacts are reproducible but require exact tool locking and clean-generation
  CI.
- New required screen behavior is intentionally expensive: it needs a mutually supported
  fallback or a new major and coordinated consumer release.
- TypeSpec does not replace domain, authorization, database, or aggregate HTTP-limit tests.
- Native clients can reuse semantics later without importing Vue or web layout details.

## Risks and mitigations

- **Schema drift**: clean regeneration, lockfile installation, fixture validation,
  unexplained-diff failure, unexpected-untracked-file failure, and dual-generation
  path/hash comparison are required in CI.
- **Optional-extension abuse**: extension data has byte/depth limits, no actions, and is
  skipped unless the component is explicitly supported; forbidden content triggers local
  fallback.
- **Accessibility regression hidden by server composition**: the contract carries
  semantic identity only; Vue owns WCAG behavior and guided, compact, and fallback
  fixtures run keyboard, screen-reader, RTL, and locale matrices.
- **Accidental breaking change**: prior-client fixtures compare both wire shape and
  semantic component/action support; breaking changes cannot ship under v1.
- **Sensitive data in schemas or examples**: fixtures use synthetic pseudonymous
  `AccountBindingId` values and languages; bearer tokens, raw provider subjects, and
  internal `ProductUserId` never appear in public documents, generated examples, logs, or
  diagnostics.

## Constitutional compliance

This decision implements Principles II, III, VIII, IX, XI, XIII, and XIV. TypeSpec is
canonical for every expressible external surface, generated forms are immutable outputs,
screens remain semantic and allowlisted, compatibility and offline time concepts are
explicit, and clients retain accessibility/localization ownership. The external contract
style and coordinated-client migration decision are recorded here as required by
Principle XIV.

## Reversal and migration

A compatible additive v1 change regenerates consumers without changing the canonical
source mechanism. A breaking change creates `/api/v2` and screen schema 2, publishes
migration guidance, runs v1/v2 consumer fixtures, and serves v1 for at least 180 days.
Writes that cannot be safely interpreted by an older runtime are feature-gated during a
rollback. Replacing TypeSpec would require a separate accepted ADR, a complete bidirectional
fixture comparison proving identical wire behavior, regenerated SDK inputs, and a
coordinated consumer migration; until cutover, TypeSpec remains canonical and the
replacement is non-authoritative.
