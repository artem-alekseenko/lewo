# Implementation Plan: [FEATURE]

**Branch**: `[###-feature-name]` | **Date**: [DATE] | **Spec**: [link]

**Input**: Feature specification from `specs/[###-feature-name]/spec.md`

**Note**: This template is filled in by the `speckit.plan` command. The command defines
the execution workflow.

## Summary

[Extract the primary requirement, measurable outcome, and technical approach from the spec]

## Technical Context

<!--
  ACTION REQUIRED: Replace every field with a concrete answer. Use NEEDS CLARIFICATION
  when research is required. Use N/A only with a specific reason.
-->

**Language/Version**: [e.g., TypeScript 5.5, Swift 6, Kotlin 2 or NEEDS CLARIFICATION]

**Primary Dependencies**: [libraries and frameworks with versions or NEEDS CLARIFICATION]

**Storage**: [e.g., PostgreSQL, device storage, files, or N/A with a reason]

**Testing**: [tools and test types selected by the specification's risk-based strategy]

**Affected Platforms**: [backend, web, native Android, native iOS; use N/A only with a reason]

**Project Type**: [e.g., modular monolith, native client, shared library, or NEEDS CLARIFICATION]

**Performance Goals**: [metric, percentile, load, and threshold or NEEDS CLARIFICATION]

**Constraints**: [measurable limits, offline guarantees, and regulatory constraints]

**Scale/Scope**: [users, data volume, request volume, screens, or other explicit limits]

**Module Boundaries**: [affected modules, data owners, and public application interfaces]

**External Contracts**: [canonical TypeSpec paths, consumers, versions, or N/A with a reason]

**Offline and Time Rules**: [operation IDs, sync, conflicts, caches, expiry, and server time]

**Security and Privacy**: [auth, ownership, threats, consent, retention, and child-safety impact]

**Observability**: [logs, metrics, traces, correlation, cardinality, and alert thresholds]

**AI and Cost**: [capabilities, stages, evaluation gates, paid-operation attribution, and limits]

**Compatibility and Migration**: [contract, data, content, client, deployment, and rollback]

**Delivery**: [Dockerfiles, non-root runtime, readiness, liveness, graceful shutdown,
Compose production-image and dependency parity, substitute compatibility, and image identity]

**Accessibility and Localization**: [platform behavior, locales, scripts, direction, and pronunciation]

## Constitution Check

*GATE: MUST pass before Phase 0 research. Re-check after Phase 1 design.*

Record both pre-research and post-design results in Status and Evidence. Use `PASS`, `N/A - <reason>`, or `VIOLATION` for each row. Evidence MUST cite a section
or artifact in this feature directory.

| Principle Area | Gate | Status | Evidence |
|----------------|------|--------|----------|
| Domain model | Canonical concepts remain separate. LearningUnits have one Meaning and cover the LanguageSet when Ready. All three subject types are supported. | [STATUS] | [spec or data-model reference] |
| TypeSpec contracts | External contracts are defined first in TypeSpec when adequate. Generation inputs are pinned. Output is stable for unchanged inputs. CI regenerates artifacts and fails on unexplained repository diffs. | [STATUS] | [contract path and CI check] |
| Backend-driven UI | Screen data is semantic and allowlisted. Required fallbacks match the requesting client's reported capabilities. | [STATUS] | [contract and client behavior] |
| Experiments | Flags and experiments are separate. Assignment is deterministic and sticky. Exposure occurs after render. | [STATUS] | [experiment definition or reason] |
| Modular architecture | The design is a modular monolith. Boundaries and data ownership are enforceable. Frameworks do not leak into the domain model. | [STATUS] | [module map and boundary test] |
| Learning core | Scheduling, evaluation, forms, history, and skill updates reproduce from versioned inputs and server time. | [STATUS] | [rules and tests or reason] |
| AI dependency | AI uses provider-neutral stages, complete operation records, and measured acceptance gates. | [STATUS] | [AI design or reason] |
| Offline and idempotency | Stable operation IDs, retry behavior, sync, conflicts, caches, expiry, and time sources are explicit. | [STATUS] | [offline design or reason] |
| Security and child safety | Least privilege, input limits, auth, ownership, rate limits, audit, export, deletion, consent, and child risks are addressed. | [STATUS] | [threat and privacy references] |
| Observability and cost | Signals avoid unbounded metric labels. Each paid operation records all applicable attribution categories. | [STATUS] | [signal and cost model] |
| Risk-based testing | Tests map to invariants, acceptance criteria, failure modes, and compatibility risks. | [STATUS] | [spec test strategy] |
| Container delivery | Deployable backends use non-root images, lifecycle checks, Compose, immutable digests, compatible migrations, and behavior-compatible local substitutes. | [STATUS] | [delivery design or reason] |
| Accessibility and localization | Web, Android, and iOS impact is explicit. Text, locale, pronunciation, and assistive behavior are covered. | [STATUS] | [platform requirements] |
| Simplicity and ADRs | Added infrastructure has a measured requirement. Every constitution-triggered decision has an ADR. | [STATUS] | [decision and ADR or reason] |

Every row MUST be `PASS`, `N/A` with a reason, or a `VIOLATION` backed by a complete
Complexity Tracking row and ADR. Stop for any unexplained, unjustified or unauthorized violation. Documentation does
not waive policy. Link all required ADRs even where the gate passes.

## Design and Verification

Retain the applicable specification IDs and link detailed evidence instead of duplicating
it. Explain each N/A. Unknown applicability is unresolved.

**Architecture decisions**: [accepted decisions reused, constraints, options, tradeoffs,
measured need compared with the current design, exact ADR paths and consequences.
Check changes to module boundaries, data owners, persistence technology, external
contract style, deployment units, providers, security trust boundaries and infrastructure
platforms. Include reversals requiring data or contract migration, coordinated client
release or a new production dependency.]

**Domain and failure behavior**: [link data-model.md, canonical invariants and mappings
to storage, wire, UI and AI representations. For each failure give trigger, integrity
effect, retry or fallback, user-visible result and recovery.]

**Contract pipeline**: [canonical paths and operations, versions and constraints,
generated files and client/server types, mappings and runtime validation, pinned tool
versions and configuration, generation commands and CI diff check, schema fixtures
and consumer tests. Check prior-major support under the applicable policy, typed
errors, required fields, enums, allowlists and negative fixtures. Keep schema-valid
application failures in application tests. Include semantic UI ownership, capability negotiation, ignored
unknown optional components and supported required fallbacks.]

**Compatibility and rollout**: [supported client/server version skew, overlap window,
breaking versions, data, schema and content evolution, ordered rollout, migration command,
preconditions before DDL, fail-closed diagnostics, authorized derivations only,
atomicity or staging, version dependencies, rerun semantics, verification, reversible
steps, irreversible effects and
rollback or recovery with fixtures.]

**Trust and privacy**: [trace actors and operations to authentication, authorization
and separate ownership checks, cross-user/group denial, trust boundaries, input type,
size and content limits, rate limits, audit events, safe failures, exposure, transfers,
consent, access, redaction, retention, deletion and export. Include separate threat
and privacy analyses for children’s data, voice recordings, generated content,
parental or teacher access or consent records.]

**Offline recovery**: [local versus server authority, stable client operation IDs,
same ID and payload yielding one mutation across transport retries, distinct new operations,
sync ordering, concurrent or delayed conflicts and resolution, partial failures, visible
recovery, cache scope, expiry and staleness, server time or recorded offset and replay.]

**AI quality and spend**: [provider-neutral configuration, separate generation,
versioned structured validation and judging decisions, no direct canonical writes,
fallbacks and duplicate charges. Record all VII operation fields including prompt ID
and version, provider/model, tokens, latency, retries, estimated and billed cost,
decisions and trace IDs. Explain unavailable usage or cost. Address raw prompts and
context under IX. For automatic acceptance give versioned dataset, minimum sample
and numeric false-acceptance limit. Confidence alone is insufficient. Record reasons
for skipping applicable deterministic or dictionary checks before judging.
Attribute every paid operation to all applicable user, subscription, purchased limit,
internal operation and system retry categories. Include media and infrastructure budgets with units, thresholds and windows or explicit absence of cost.]

**Signals and performance**: [SC thresholds, workloads, percentiles, error rates,
windows, runtime and resource conditions, measurement procedure, alerts, privacy-safe
structured logs, metrics with bounded labels and distributed traces with correlation IDs.
Map applicable principle X signals including retries, rejection and sync failures.]

**Experiments**: [link principle IV design, flags, version, sticky assignment,
render-confirmed exposure, guardrails, child eligibility and named privacy and
product-safety approvals before activation.]

**Platform matrix**: [affected shared and native behavior, supported browser/runtime
versions and acceptance devices per requirements, assistive technology and input,
focus, audio, captions, errors, language identifiers, scripts, direction, normalization,
pluralization, pronunciation and regional formatting.]

**Operations**: [self-hosted environment differences, multi-stage builds, immutable
image digests, lifecycle and health checks, Compose parity including substitute API,
configuration and failure behavior, structured configuration and secret owners,
no secrets in source or layers, operational failure and recovery procedures.]

### Risk-based test strategy

| Story, FR/AC/DM/FM/SC or risk | Level and rationale | Fixture, dataset or matrix | Observable pass/fail evidence |
|---|---|---|---|
| [spec ID and boundary] | [why this test reduces risk] | [versioned inputs and conditions] | [expected result and verification method] |

Consider constitution XI levels including unit/property, boundary, database integration,
migration, schema and consumer compatibility, browser and native end-to-end, offline
and concurrency, accessibility, localization, security, load, fault injection, AI
evaluation, A/A and backup/restore. Link specification reasons why omitted types cannot
reduce stated risks. Identify quickstart scenarios and applicable CI checks for contract generation,
module boundaries, required tests, migration safety, containers and secret scanning.

## Project Structure

### Documentation (this feature)

```text
specs/[###-feature-name]/
├── plan.md              # This file (speckit.plan output)
├── research.md          # Phase 0 output
├── data-model.md        # Phase 1 output
├── quickstart.md         # Phase 1 validation guide
├── contracts/           # Applicable canonical sources or references and fixtures
├── adrs/                # Required decision records; remove if no ADR trigger exists
└── tasks.md             # speckit.tasks output; not created by speckit.plan
```

Generated OpenAPI, JSON Schema, Protocol Buffers, SDK inputs, and documentation are
derived artifacts. They MUST NOT be edited manually.

### Source Code (repository root)

<!--
  ACTION REQUIRED: Replace the examples with the real layout. Delete unused options.
  Module ownership and public boundaries MUST be visible in the selected structure.
-->

```text
# [REMOVE IF UNUSED] Option 1: Single process or library
src/
├── domain/
├── application/
├── adapters/
└── contracts/

tests/
├── contract/
├── integration/
└── unit/

# [REMOVE IF UNUSED] Option 2: Lewo multi-platform product
backend/
├── src/
│   └── modules/
│       └── [module]/
│           ├── domain/
│           ├── application/
│           └── adapters/
└── tests/

specs/[feature]/contracts/
└── [surface].tsp

web/
├── src/features/
└── tests/

android/
├── app/src/main/
└── app/src/test/

ios/
├── Sources/
└── Tests/

deploy/
├── compose/
└── docker/
```

**Structure Decision**: [Document the selected structure, module ownership, and public interfaces]

## Complexity Tracking

> Link the violated principle, policy authority, risks, residual exposure and applicable
> validation or follow-up in the evidence and ADR.
> **Fill ONLY if Constitution Check contains a violation that requires justification.**

| Violated Rule | Requirement and Evidence | Simpler Alternative Rejected Because | Mitigation | ADR |
|---------------|--------------------------|--------------------------------------|------------|-----|
| [e.g., distributed deployment] | [measured isolation or scaling need] | [evidence the modular monolith cannot meet it] | [bounded mitigation] | [ADR link] |
