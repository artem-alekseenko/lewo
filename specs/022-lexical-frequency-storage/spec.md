# Feature Specification: Lexical Frequency Storage and Activation Checks

**Feature Branch**: `022-lexical-frequency-storage`

**Created**: 2026-12-22

**Status**: Accepted (2026-12-22)

**Input**: Owner decision of 2026-12-22 on the [021 evidence](../021-lexical-frequency-fixes/evidence/pinned-file.md): fix `rank` so
that the queue table does not double, and correct the two remaining findings (activation without `MAINTAIN`, labels lost on duplicates).

**Normative sources**:

- Constitution 2.0.0, Principles I, V, IX, X, XI, XIII, XIV, XV.
- ADRs [0001](../../docs/adr/0001-vocabulary-domain-model.md), [0003](../../docs/adr/0003-storage-first-acquisition-and-provenance.md)
  with feature 021 [ADR 0001](../021-lexical-frequency-fixes/adrs/0001-lookup-completeness.md), [0004](../../docs/adr/0004-first-dictionary-source.md).
- [020](../020-lexical-frequency/spec.md) and [021](../021-lexical-frequency-fixes/spec.md) specifications, valid except where named
  here. Their artifacts are not edited. No ADR changes.

## Scope

**In scope**:

- `rank` replaces the queue without leaving the old rows in the table file.
- Activation stops when the import role cannot analyse the L0 tables.
- Duplicate Serbian rows keep the union of their confirming labels.
- Runbook wording for both.

**Out of scope**: Queue contents, lookup behaviour, AI, new infrastructure, production steps, human linguistic checks.

## Clarifications

### Session 2026-12-22

- Q: Raise the storage limit or fix `rank`? → A: Fix `rank`. The limit stays 350 MB.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Queue storage stays flat across builds (Priority: P1)

The operator runs `rank` after every activation and frequency import. The queue table keeps the size of one build.

**Why this priority**: After the second build the table file was 489 MB for 244 MB of rows, over the 350 MB limit.

**Independent Test**: Two builds with equal inputs and enough units to fill many pages; compare the table size after each.

**Acceptance Scenarios**:

- **AC-US1-001**: **Given** a current build, **When** `rank` runs again with equal inputs, **Then** the size of `queue_units` after it
  is at most the size after the first build plus one page per index and the table.
- **AC-US1-002**: **Given** a build that fails before commit, **When** it rolls back, **Then** the previous units are all present.

### User Story 2 - Activation refuses missing privileges (Priority: P2)

**Acceptance Scenarios**:

- **AC-US2-001**: **Given** the import role without `MAINTAIN` on an L0 table, **When** the operator activates a version, **Then**
  activation stops with a named error before any change, and the version stays imported.

### User Story 3 - Labels survive duplicates (Priority: P2)

**Acceptance Scenarios**:

- **AC-US3-001**: **Given** two identical Serbian rows of one meaning, the first unlabelled and the second labelled `Ekavian`, in one
  line or in two lines, **When** the snapshot is imported, **Then** one row is stored with the label, and the duplicate is counted once.

### Edge Cases

- `rank` while `queue` or `coverage` runs: one waits for the other; lookups are not affected because they do not read `queue_units`.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: Migration 6011 MUST grant `TRUNCATE` on `knowledge.queue_units` to `lewo_knowledge_import` and nothing else.
- **FR-002**: `rank` MUST empty `knowledge.queue_units` with `TRUNCATE` inside its transaction, after it holds the lock
  `knowledge.frequency` and has read the active version, and before it writes units. All other 020 build rules (FR-017, FR-018) stay.
- **FR-003**: Activation MUST check with `has_table_privilege` that the current role has `MAINTAIN` on both L0 tables before it analyses
  them, and stop with a named error otherwise.
- **FR-004**: When two Serbian rows are duplicates by meaning, language and match key, the stored row MUST carry the union of their
  confirming labels after the script tags, within one line and across lines. The rule name stays `wiktextract-mapping/3`: the set of
  rows does not change.
- **FR-005**: The runbook MUST state that activation stops without `MAINTAIN`, and that `queue` and `coverage` wait while `rank` runs.

## Domain Model Impact *(mandatory)*

None. No identifier, key or row set changes.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-001 | `rank` fails after `TRUNCATE` | Roll back | Old units restored | Run again | None |
| FM-002 | Role lacks `TRUNCATE` (6011 missing) | `rank` stops with the database error | Old build unchanged | Apply 6011 | None |
| FM-003 | Role lacks `MAINTAIN` | Activation stops before its transaction | Nothing changes | Apply 6010 | None |

## Contract and Compatibility Impact *(mandatory)*

No HTTP contract or command-line change. The previous image runs on the schema; 6011 is a grant only.

## Offline Behavior *(mandatory)*

Unchanged.

## Security, Privacy, and Child Safety *(mandatory)*

`TRUNCATE` on one table the import role already fills and deletes. No other privilege changes. No personal data.

## Observability Requirements *(mandatory)*

Unchanged audit lines.

## AI and Infrastructure Cost Impact *(mandatory)*

No AI, no paid service. Storage of the 020 tables at most 350 MB.

## Experiment Impact *(mandatory)*

None.

## Accessibility and Localization *(mandatory)*

No screen change.

## Test Strategy *(mandatory)*

| Risk | Test |
|---|---|
| Table doubles (FR-002) | Integration: sizes after two builds with many pages |
| Old build lost on failure (FM-001) | Existing interrupted-build test plus size check |
| Concurrency rules of 020 break | Existing `knowledge_frequency_currency` tests |
| Activation runs on old statistics (FR-003) | Integration with `MAINTAIN` revoked |
| Labels lost (FR-004) | Mapping and snapshot cases in one line and across lines |

## Migration Requirements *(mandatory)*

- 6011 is a grant only and idempotent on replay.
- After deployment run `rank` once; the table file is replaced.

## Success Criteria *(mandatory)*

### Measurable Outcomes

Measured on the pinned file as in 021.

- **SC-001**: After two consecutive `rank` runs, the 020 tables with indexes take at most 350 MB.
- **SC-002**: `rank` takes at most 10 minutes.
- **SC-003**: Stored Serbian confirming labels are not fewer than in 021 (569), and unverified Serbian forms not more.
- **SC-004**: Activation as a role without `MAINTAIN` stops with the named error.

## Assumptions

- Operators do not run `queue` or `coverage` as part of user traffic.
