# Feature Specification: Bounded Memory Queue Build and Rollback Notes

**Feature Branch**: `023-lexical-frequency-memory`

**Created**: 2026-12-22

**Status**: Accepted (2026-12-22)

**Input**: Owner decision of 2026-12-22 on the [stand rehearsal](../022-lexical-frequency-storage/evidence/stand-rollback.md) and the
[022 evidence](../022-lexical-frequency-storage/evidence/pinned-file.md): `rank` must run on the stand host, the rollback notes must
be completed, and `queue` and `coverage` must not read a half-replaced queue.

**Normative sources**: Constitution 2.0.0; ADRs 0001, 0003 (with 021 ADR 0001), 0004; specifications [020](../020-lexical-frequency/spec.md),
[021](../021-lexical-frequency-fixes/spec.md), [022](../022-lexical-frequency-storage/spec.md), valid except where named here. No ADR
changes; earlier artifacts are not edited.

## Scope

**In scope**: Memory of `rank`; the lock for `queue` and `coverage`; runbook notes on the previous image.

**Out of scope**: Queue contents or order, lookup, readiness rules of images, AI, production steps, human linguistic checks.

## Clarifications

### Session 2026-12-22

- Q: May the build change its results to save memory? → A: No. Units and ranks stay byte-equal for equal inputs.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Operator builds the queue on the server (Priority: P1)

**Why this priority**: On the stand host (3.9 GB, about 1.9 GB available, shared with production) `rank` was stopped by the memory
guard; its peak resident memory on the workstation is 1.45 GB.

**Independent Test**: Build the queue with page sizes 1 and large on the same inputs; compare rows.

**Acceptance Scenarios**:

- **AC-US1-001**: **Given** equal inputs, **When** the queue is built with any page size, **Then** units and meaning ranks are
  byte-equal to those of the 022 build.
- **AC-US1-002**: **Given** the pinned file, **When** the operator runs `rank`, **Then** its peak resident memory is at most 400 MB.

### User Story 2 - Reports never see a half-replaced queue (Priority: P2)

- **AC-US2-001**: **Given** `rank` holds the lock `knowledge.frequency`, **When** `queue` or `coverage` starts, **Then** it waits and
  then reports the new build.

### User Story 3 - Runbook covers the previous image (Priority: P3)

- **AC-US3-001**: The runbook says that the previous image answers `/ready` with 503 `migration_version_mismatch` while it serves
  requests, and that the migration owner runs `ANALYZE` on both L0 tables before the previous image activates a version.

### Edge Cases

- A word with WordNet senses but no dictionary meaning: no rank rows, as today.
- A page boundary between two keys: each key is processed whole in one page.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The store MUST read English dictionary meanings only for keys that have WordNet senses, in pages of whole keys ordered by
  key in byte order, after a given key.
- **FR-002**: `build_queue` MUST write the build row and the units first, release Wordfreq rows and headwords, then compute and insert
  meaning ranks page by page. Results MUST NOT depend on the page size.
- **FR-003**: `queue` and `coverage` MUST take the transaction lock `knowledge.frequency` before their first read.
- **FR-004**: The runbook MUST describe the readiness answer of the previous image, the manual `ANALYZE`, and the memory `rank` needs.

## Domain Model Impact *(mandatory)*

None.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-001 | `rank` fails between pages | Roll back | Previous build kept | Run again | None |
| FM-002 | `queue` or `coverage` waits for `rank` | Wait, then report | None | None | Operator waits up to the build time |

## Contract and Compatibility Impact *(mandatory)*

No HTTP, TypeSpec or command-line change.

## Offline Behavior *(mandatory)*

Unchanged.

## Security, Privacy, and Child Safety *(mandatory)*

No privilege, data or role change.

## Observability Requirements *(mandatory)*

Unchanged audit lines.

## AI and Infrastructure Cost Impact *(mandatory)*

No AI or paid service. `rank` fits a host with 1.9 GB available memory.

## Experiment Impact *(mandatory)*

None.

## Accessibility and Localization *(mandatory)*

No screen change.

## Test Strategy *(mandatory)*

| Risk | Test |
|---|---|
| Results change with paging (FR-001, FR-002) | Integration: page sizes 1 and large give equal rows; existing byte-equality tests |
| Key split across pages | Integration: a key with several meanings at a page boundary |
| Half-replaced queue read (FR-003) | Integration: reader started while the lock is held |
| Memory (AC-US1-002) | Measured on the pinned file by the coordinating agent, then `rank` on the stand |

## Migration Requirements *(mandatory)*

None.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: Peak resident memory of `rank` on the pinned file at most 400 MB.
- **SC-002**: Units and meaning ranks of the pinned file equal those of 022 (same row count and digest of ordered rows).
- **SC-003**: `rank` completes on the stand without the memory guard stopping it, in at most 10 minutes.

## Assumptions

- PostgreSQL memory for batched inserts stays as today.
