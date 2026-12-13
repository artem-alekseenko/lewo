# Feature Specification: [FEATURE NAME]

**Feature Branch**: `[caller branch or N/A with reason]`

**Created**: [DATE]

**Status**: Draft

**Input**: User description: "$ARGUMENTS"

<!--
  Every mandatory section MUST remain in the final specification. If a section does not
  apply, write "N/A" and give a specific reason. Do not remove the section.
-->

## User Scenarios & Testing *(mandatory)*

<!--
  User stories MUST be prioritized and independently testable. Each story MUST provide
  measurable acceptance criteria. Use more or fewer stories as needed.
-->

### User Story 1 - [Brief Title] (Priority: P1)

[Describe the user journey and value in plain language.]

**Why this priority**: [Explain the value and priority.]

**Independent Test**: [State how this story can be verified by itself.]

**Acceptance Scenarios**:

1. **Given** [initial state], **When** [action], **Then** [observable result].
2. **Given** [initial state], **When** [action], **Then** [observable result].

**Measurable Acceptance Criteria**:

- **AC-US1-001**: [Observable outcome with a pass or fail threshold.]

---

### User Story 2 - [Brief Title] (Priority: P2)

[Describe the user journey and value in plain language.]

**Why this priority**: [Explain the value and priority.]

**Independent Test**: [State how this story can be verified by itself.]

**Acceptance Scenarios**:

1. **Given** [initial state], **When** [action], **Then** [observable result].

**Measurable Acceptance Criteria**:

- **AC-US2-001**: [Observable outcome with a pass or fail threshold.]

---

### User Story 3 - [Brief Title] (Priority: P3)

[Describe the user journey and value in plain language.]

**Why this priority**: [Explain the value and priority.]

**Independent Test**: [State how this story can be verified by itself.]

**Acceptance Scenarios**:

1. **Given** [initial state], **When** [action], **Then** [observable result].

**Measurable Acceptance Criteria**:

- **AC-US3-001**: [Observable outcome with a pass or fail threshold.]

---

[Add more user stories when required.]

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The system MUST [specific, testable capability].
- **FR-002**: The system MUST [validation or state rule].
- **FR-003**: The system MUST [failure or recovery behavior].
- **FR-004**: The system MUST [authorization or ownership behavior].
- **FR-005**: The system MUST [observable or persistence behavior].

Use a clarification marker only when no safe default exists:

- **FR-006**: The system MUST [NEEDS CLARIFICATION: one specific decision and why it matters].

### Key Entities *(include when the feature involves data)*

- **[Entity 1]**: [Meaning, identity, lifecycle, and relationships.]
- **[Entity 2]**: [Meaning, identity, lifecycle, and relationships.]

## Domain Model Impact *(mandatory)*

<!--
  Name affected canonical concepts. Keep domain entities separate from persistence models,
  generated wire models, UI components, and AI output. State N/A with a reason if no
  canonical concept changes.
-->

**Affected Concepts**: [WrittenTerm, Meaning, Representation, LearningUnit, Review, Probe,
SkillState, ReviewSchedule, or N/A with a reason]

**Invariants**:

- **DM-001**: [Invariant with a binary pass or fail condition.]
- **DM-002**: [State transition and required inputs, rule version, and server time.]

**Learning Subject Impact**: [word, expression, grammar pattern, or N/A with a reason]

**LearningUnit Readiness**: [one Meaning and complete LanguageSet representations, or N/A]

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-001 | [failure trigger] | [deterministic behavior] | [preserved state or repair] | [bounded retry or fallback] | [observable result] |
| FM-002 | [boundary condition] | [deterministic behavior] | [preserved state or repair] | [bounded retry or fallback] | [observable result] |

## Contract and Compatibility Impact *(mandatory)*

**External Consumers**: [HTTP, screen documents, analytics, messages, shared wire models,
or N/A with a reason]

**Canonical Contract Sources**: [TypeSpec paths when expressive or ADR explaining why TypeSpec is inadequate]

**Schema and Consumer Versions**: [current versions and supported compatibility window]

**Breaking Change Policy**: [version, migration guidance, compatibility tests, or N/A]

**Generated Artifacts**: [derived OpenAPI, JSON Schema, Protocol Buffers, SDK inputs, or docs]

**Backend Ownership**: [sections, order, variants, data, eligibility, flags, experiment
assignments, and allowlisted declarative actions, or N/A with a reason]

**Client Ownership**: [component layout, local state, animation, accessibility, complex
interaction, native navigation, permissions, recording, and playback]

**Screen Contract Restrictions**: [semantic components; no executable code, arbitrary
scripts, platform view classes, or unrestricted navigation targets]

**Client Capabilities and Fallbacks**: [reported schema, types, variants, unknown optional
behavior, and required fallbacks supported by the requesting client]

<!--
  TypeSpec MUST NOT define database schemas, internal domain entities, or UI implementation
  details. Generated artifacts MUST NOT be edited manually.
-->

## Offline Behavior *(mandatory)*

**Available Offline**: [journeys and explicit exclusions]

**Operation Identity and Idempotency**: [client-generated IDs and retry result]

**Synchronization and Conflicts**: [ordering, detection, resolution, and recovery]

**Cache and Expiration**: [scope, expiration, and stale-data behavior for screen documents,
assignments, content, and pending actions]

**Time Source**: [server time, recorded offset, and client-time restrictions]

## Security, Privacy, and Child Safety *(mandatory)*

**Authentication and Authorization**: [actors, permissions, and least-privilege rules]

**Ownership and Input Validation**: [ownership checks and type, size, and content limits]

**Abuse Controls**: [rate limits, audit events, and alert conditions]

**Data Rights**: [export, deletion, retention duration or reason for N/A, and redaction]

**Child, Parent, and Teacher Access**: [consent and access model or N/A with a reason]

**Separate Child Threat and Privacy Analyses**: [both analyses when the feature affects
child data, voice, generated content, parent access, teacher access, or consent records;
otherwise N/A with a reason]

**Voice and Generated Content**: [recording, moderation, retention, and access controls]

**AI Prompt Data**: [retention, access, redaction, and deletion or N/A with a reason]

## Observability Requirements *(mandatory)*

**Structured Logs**: [events and correlation identifiers]

**Metrics**: [bounded labels, thresholds, and alert conditions]

**Distributed Traces**: [boundaries and correlation propagation]

**Required Outcomes**: [requests, jobs, AI, media cost, retries, rejections, experiments,
sync failures, and reviews affected by this feature]

<!-- High-cardinality identifiers MUST remain in logs or traces, not metric labels. -->

## AI and Infrastructure Cost Impact *(mandatory)*

**AI Capabilities**: [logical capabilities or N/A with a reason]

**AI Stages and Schemas**: [structured generation, schema validation, judging, and versions]

**Canonical Data Boundary**: [AI output MUST NOT directly modify canonical domain data]

**Pre-Judge Checks**: [applicable deterministic checks and approved dictionaries, or a
recorded reason for each omitted applicable check]

**Evaluation Gate**: [dataset version, sample size, false-acceptance limit, or N/A]

**Operation Records**: [logical capability, provider, model, prompt template and version,
input and output tokens when available, latency, retries, estimated and billed cost when
available, validation results, judge results, final decision, and trace correlation IDs]

**Provider Replacement**: [provider-neutral interface and configuration or N/A]

**Paid-Operation Attribution**: [user, subscription, purchased limit, internal operation,
or system retry]

**Cost Budget**: [unit, threshold, measurement window, and infrastructure or media cost]

## Experiment Impact *(mandatory)*

**Feature Flags**: [flags and lifecycle or N/A with a reason]

**Experiment**: [hypothesis, primary metric, guardrails, population, exclusions, variants,
assignment unit, version, and start and stop conditions, or N/A with a reason]

**Assignment and Exposure**: [deterministic sticky assignment and render-time exposure]

**Child Safety Review**: [named privacy and product-safety approvals or N/A]

## Accessibility and Localization *(mandatory)*

**Affected Platforms**: [web, native Android, native iOS, and backend contract impact]

**Accessibility**: [assistive technology, input, focus, audio, captions, and error behavior]

**Language and Locale**: [identifiers, writing systems, direction, normalization,
pluralization, pronunciation, and formatting]

**Native Behavior**: [shared behavior and platform-native implementation boundaries]

**Acceptance and Test Links**: [measurable AC and Test Strategy rows for each affected platform]

## Test Strategy *(mandatory)*

<!--
  Map tests to risks and requirement IDs. Consider domain, property, database, contract,
  consumer, schema fixture, migration, end-to-end, offline sync, accessibility,
  localization, security, load, fault injection, AI evaluation, A/A, and backup/restore.
  Do not use an arbitrary coverage percentage as the strategy.
-->

| Risk or Requirement | Test Type | Fixture, Dataset, or Matrix | Required Evidence |
|---------------------|-----------|-----------------------------|-------------------|
| [FR/AC/FM/DM ID] | [selected test type] | [versioned input] | [pass or fail evidence] |

**Omitted Test Types**: [type and reason it cannot reduce a stated risk, or none]

## Migration Requirements *(mandatory)*

**Data and Content**: [forward migration, validation, and rollback]

**Contracts and Clients**: [version overlap, compatibility window, and fallback]

**Deployment**: [ordering, image identity, migration command, and rollback procedure]

**Required Migration Tests**: [fixtures and expected forward and rollback results]

## Success Criteria *(mandatory)*

<!-- Each criterion MUST be measurable and technology-agnostic. -->

### Measurable Outcomes

- **SC-001**: [User-visible outcome with threshold and measurement window.]
- **SC-002**: [Capacity outcome with workload, latency percentile and target, error threshold, and measurement window.]
- **SC-003**: [Task-completion outcome with target population and threshold.]
- **SC-004**: [Reliability, safety, or cost outcome with a pass or fail threshold.]

## Assumptions

- [Assumption about target users or roles.]
- [Assumption about intermittent connectivity, with a reference to Offline Behavior.]
- [Assumption about affected platforms, with a reason for any exclusion.]
- [Dependency on an existing system, contract, dataset, or service.]
