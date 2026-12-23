# Feature Specification: Queue Build Within 400 MB

**Feature Branch**: `024-lexical-frequency-headwords`

**Created**: 2026-12-23

**Status**: Accepted (2026-12-23)

**Input**: Owner decision of 2026-12-23 on the [023 evidence](../023-lexical-frequency-memory/evidence/pinned-file.md): bring the peak
memory of `rank` to the 023 target of 400 MB and reject a page size of zero (023 T002 review finding F001).

**Normative sources**: Constitution 2.0.0; ADRs 0001, 0003 (with 021 ADR 0001), 0004; specifications 020–023, valid except where named
here. No ADR change; earlier artifacts are not edited.

## Scope

**In scope**: How the unit part of the queue build holds headwords and keys in memory; the page size argument.

**Out of scope**: Queue contents or order, meaning ranks, lookup, AI, production steps, human linguistic checks.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Operator builds the queue within 400 MB (Priority: P1)

**Why this priority**: 023 left `rank` at 757 MB: all 1.17 million English headwords with display and base forms, the fact map and
the display map are held at once, and every key is copied into the ordered units.

**Independent Test**: Build with headword page sizes 1 and large on the same inputs; compare rows. Measure `rank` on the pinned file.

**Acceptance Scenarios**:

- **AC-US1-001**: **Given** equal inputs, **When** the queue is built with any headword page size, **Then** units and meaning ranks are
  byte-equal to those of the 023 build.
- **AC-US1-002**: **Given** the pinned file, **When** the operator runs `rank`, **Then** its peak resident memory is at most 400 MB.

### User Story 2 - A zero page size is rejected (Priority: P2)

- **AC-US2-001**: **Given** a page size of zero, **When** the build is called, **Then** it cannot be expressed: the parameter type is
  non-zero.

### Edge Cases

- A headword whose display form equals its key keeps no separate display entry and still displays as its key.
- A page boundary between two headwords never splits one key.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The page size arguments of the queue build MUST be non-zero by type.
- **FR-002**: The store MUST read English headwords in pages of whole keys ordered by key in byte order, after a given key; the build
  MUST fold each page into the facts and keep a display form only when it differs from the key.
- **FR-003**: The domain ordering MUST take the facts by value and move keys into the units instead of copying them.
- **FR-004**: Stored rows MUST NOT depend on page sizes.

## Domain Model Impact *(mandatory)*

None.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-001 | `rank` fails between pages | Roll back | Previous build kept | Run again | None |

## Contract and Compatibility Impact *(mandatory)*

No HTTP, TypeSpec or command-line change.

## Offline Behavior *(mandatory)*

Unchanged.

## Security, Privacy, and Child Safety *(mandatory)*

No privilege, data or role change.

## Observability Requirements *(mandatory)*

Unchanged audit lines.

## AI and Infrastructure Cost Impact *(mandatory)*

No AI or paid service.

## Experiment Impact *(mandatory)*

None.

## Accessibility and Localization *(mandatory)*

No screen change.

## Test Strategy *(mandatory)*

| Risk | Test |
|---|---|
| Zero page size (FR-001) | Compile-time type; existing callers pass non-zero constants |
| Results change with headword paging (FR-002, FR-004) | Integration: page sizes 1 and large give equal units and ranks |
| Ordering changes (FR-003) | Existing ordering unit tests |
| Memory (AC-US1-002) | Measured on the pinned file by the coordinating agent, then `rank` on the stand |

## Migration Requirements *(mandatory)*

None.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: Peak resident memory of `rank` on the pinned file at most 400 MB.
- **SC-002**: Units and meaning ranks of the pinned file equal those of 023 (same row count and digest of ordered rows).
- **SC-003**: `rank` completes on the stand without the memory guard stopping it, in at most 10 minutes.

## Assumptions

- If the three changes leave `rank` above 400 MB, the coordinating agent reports the measured value and the remaining holder; the owner
  decides further steps.
