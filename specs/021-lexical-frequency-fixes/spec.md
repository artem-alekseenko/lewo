# Feature Specification: Lexical Frequency Follow-up Fixes

**Feature Branch**: `021-lexical-frequency-fixes`

**Created**: 2026-12-22

**Status**: Draft, awaiting owner acceptance of the spec and [ADR 0001](adrs/0001-lookup-completeness.md)

**Input**: Owner decision of 2026-12-22 on the findings of [020 evidence](../020-lexical-frequency/evidence/pinned-file.md):
findings 1, 2, 4, 5 and 6 and the two known Serbian follow-ups become one follow-up feature; the SC-007 limit of 020 is raised to
350 MB.

**Normative sources**:

- Constitution 2.0.0, Principles I, V, IX, X, XI, XIII, XIV, XV.
- ADRs [0001](../../docs/adr/0001-vocabulary-domain-model.md), [0003](../../docs/adr/0003-storage-first-acquisition-and-provenance.md),
  [0004](../../docs/adr/0004-first-dictionary-source.md). Feature [ADR 0001](adrs/0001-lookup-completeness.md) amends ADR 0003 section 3
  step 2 and needs owner acceptance.
- [020 specification](../020-lexical-frequency/spec.md) and its [ADR](../020-lexical-frequency/adrs/0001-frequency-data.md), which stay
  valid except where named here. 020 artifacts are not edited.

## Scope

**In scope**:

- Ekavian pairs compared over all lines of a snapshot, not one line (020 FR-007 as written).
- Serbian rows keep the labels `Ekavian`, `Serbia` and `Serbian`, so the coverage report counts unverified forms correctly.
- Activation refreshes PostgreSQL statistics of the L0 tables before it plans its queries.
- The coverage report reads L0 through its index.
- A lookup returns every meaning of the typed key that the active source version holds, even when stored meanings already cover the
  requested languages.
- Runbook: rollback to the previous image without its `migrate`.
- Storage limit of 020 SC-007 raised to 350 MB.

**Out of scope**:

- AI of any kind, Features B and C, new infrastructure, Croatian, Bosnian and Montenegrin.
- Changes to the queue contents (for example the unit `00`).
- Human linguistic checks, in this or any later feature.
- Production import or activation.

## Clarifications

### Session 2026-12-22

- Q: Is the 020 storage overrun accepted? → A: Yes. The limit becomes 350 MB.
- Q: May a lookup call the source although stored meanings cover every requested language? → A: Yes, once per active source
  version, typed language and key, so that homographs and further meanings are returned. This amends ADR 0003 section 3 step 2.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Operator runs activation and coverage without stalls (Priority: P1)

The operator imports a dictionary version and activates it at once, then prints the coverage report for 10,000 words.

**Why this priority**: On the pinned file, activation right after import ran 19.7 minutes inside one transaction, and the report did
not finish in 10 minutes.

**Independent Test**: Import and activate in one go on a database whose statistics predate the import; run `coverage` on a database
where sequential scans are disabled.

**Acceptance Scenarios**:

- **AC-US1-001**: **Given** an imported version whose L0 rows were never analysed, **When** the operator activates it, **Then**
  activation analyses `l0_entry_senses` and `l0_translations` before revalidation, and both tables show a new analyse time.
- **AC-US1-002**: **Given** a current build, **When** the operator runs `coverage`, **Then** the report reads L0 through
  `l0_entry_senses_lookup_idx` and prints the same numbers as before.

### User Story 2 - Serbian rules apply to the whole meaning (Priority: P1)

A learner sees only ekavian Serbian, and the coverage report counts as unverified only forms that carry no Serbian label.

**Why this priority**: 020 compared ekavian pairs within one source line, while one meaning can span several lines, and it did not
store the labels the report checks.

**Independent Test**: A snapshot built in the test with one meaning in two lines.

**Acceptance Scenarios**:

- **AC-US2-001**: **Given** `mlijeko` in one line and `mleko` for the same meaning in another, **When** the snapshot is imported,
  **Then** `mlijeko` is dropped and counted as `sr_ekavian_pair`, and no derived row is made from a dropped form.
- **AC-US2-002**: **Given** a Serbian form labelled `Ekavian`, `Serbia` or `Serbian`, **When** it is imported, **Then** its
  `variant_tags` hold that label and the coverage report does not count it as unverified; the concept key does not change.

### User Story 3 - Search returns every meaning of the typed word (Priority: P2)

A learner types `свет` and gets every meaning the dictionary lists under that key, including the one written `све̑т`, even if
another meaning was stored earlier from an English lookup.

**Why this priority**: 69 of the 13,922 SC-001 checks of 020 failed this way; the accepted 020 spec says search returns both homographs.

**Independent Test**: A stored meaning of `свет` from an English lookup and a second L0 meaning under the same search key.

**Acceptance Scenarios**:

- **AC-US3-001**: **Given** one stored meaning of a key covering all requested languages and a second meaning only in L0, **When**
  the key is looked up for the first time in the active version, **Then** both meanings are returned and stored.
- **AC-US3-002**: **Given** the same lookup again, **When** it runs, **Then** no source is called.

### Edge Cases

- Quota guard refuses the call: stored meanings are returned as before.
- L1 records expired by retention: the next lookup asks the source once more.
- A new source version is activated: each key is asked once more in that version.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The snapshot reader MUST hold the Serbian rows of all lines and decide ekavian pairs per meaning over the whole
  snapshot before derived Latin rows are made. Counts keep their names.
- **FR-002**: Serbian rows MUST keep the labels `Ekavian`, `Serbia` and `Serbian` in `variant_tags`. The concept key MUST NOT change.
- **FR-003**: The mapping rule MUST be renamed `wiktextract-mapping/3`.
- **FR-004**: Migration 6010 MUST grant `MAINTAIN` on `knowledge.l0_entry_senses` and `knowledge.l0_translations` to
  `lewo_knowledge_import` and nothing else.
- **FR-005**: Activation MUST run `ANALYZE` on both L0 tables after it has found the version and before revalidation starts.
- **FR-006**: The coverage query MUST compare unit keys with L0 keys in the collation of the L0 column.
- **FR-007**: A lookup MUST call each enabled source that supports the typed language for every requested language that has no L1
  record of that source at its active version for the typed key, even when stored meanings cover the language
  ([ADR 0001](adrs/0001-lookup-completeness.md)). Other rules of ADR 0003 section 3 stay.
- **FR-008**: The runbook MUST say that activation analyses L0, and how the previous image starts without running its `migrate`.

### Key Entities

- **L1 lookup record**: existing; now also decides when stored meanings are complete.

## Domain Model Impact *(mandatory)*

**Affected Concepts**: None. Identifiers, concepts, senses and learning units do not change.

- **DM-001**: Concept keys do not depend on `variant_tags`; a re-import under rule 3 keeps every concept key that rule 2 produced
  for kept rows.
- **DM-002**: Senses whose only rows FR-001 now drops are withdrawn by activation and counted, as in 020 SC-005.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-001 | `ANALYZE` fails or the role lacks `MAINTAIN` | Activation stops before its transaction | Nothing changes | Apply 6010 | None |
| FM-002 | Source call fails during a lookup that stored meanings could answer | Return stored meanings; write no L1 record | None | Next lookup asks again | Stored meanings |
| FM-003 | Previous image started with its `migrate` | `migrate` refuses unknown 6008–6010 and the app does not start | None | Runbook: start only the app | Outage until done |

## Contract and Compatibility Impact *(mandatory)*

**External Consumers**: No HTTP contract change. `meanings` may hold more items, within the existing limit of 20.

**Canonical Contract Sources**: Unchanged. Operator command lines are unchanged.

**Schema and Consumer Versions**: Vocabulary API `v1` unchanged.

**Breaking Change Policy**: None needed. 6010 is a grant only.

**Generated Artifacts, Backend and Client Ownership, Screen Contracts, Client Capabilities**: Unchanged; N/A.

## Offline Behavior *(mandatory)*

Unchanged from 018 and 020.

## Security, Privacy, and Child Safety *(mandatory)*

**Authentication and Authorization**: `MAINTAIN` lets the import role analyse, vacuum, cluster, reindex, refresh and lock the two L0
tables, which it already fills and deletes. No other role and table gains a privilege.

**Data Rights, Child Access, Voice, AI Prompt Data**: Unchanged; N/A.

## Observability Requirements *(mandatory)*

**Structured Logs**: The activation audit line is unchanged. No typed text is logged.

**Metrics**: Existing lookup metrics count the additional source calls.

## AI and Infrastructure Cost Impact *(mandatory)*

**AI Capabilities**: N/A, no AI.

**Cost Budget**: No paid service. Storage of 020 at most 350 MB (owner decision). A lookup reads L0 once more per key and version.

## Experiment Impact *(mandatory)*

No flag, no experiment.

## Accessibility and Localization *(mandatory)*

No screen change. Serbian is ekavian in both scripts, as in 020.

## Test Strategy *(mandatory)*

| Risk or requirement | Test |
|---|---|
| Ijekavian form kept across lines (FR-001) | Mapping unit cases and a snapshot import |
| Labels lost or keys changed (FR-002, DM-001) | Mapping cases, coverage fixture, concept keys before and after |
| Activation plans on stale statistics (FR-004, FR-005) | Integration: analyse time after activation, role grants |
| Coverage scans L0 (FR-006) | Integration with sequential scans disabled and index scan counts |
| Homographs missing, repeated source calls (FR-007) | Storage-first integration: first and second lookup, retention, quota refusal |
| Previous image (FR-008) | Existing `knowledge_previous_image`; rollback rehearsal on the stand |

## Migration Requirements *(mandatory)*

- 6010 is a grant only and idempotent on replay.
- After deployment, import and activate the pinned file under rule 3, then run `rank`.
- Rollback: as 020; 6010 needs nothing.

## Success Criteria *(mandatory)*

### Measurable Outcomes

Measured on the pinned file and list of 020 ([quickstart](quickstart.md)).

- **SC-001**: At least 99.9% of the 020 SC-001 checks return their meaning.
- **SC-002**: Activation directly after import takes at most 60 seconds.
- **SC-003**: `coverage --top 1000,3000,10000` takes at most 60 seconds.
- **SC-004**: No lexeme, concept or kept sense identifier changes; withdrawals are counted.
- **SC-005**: p95 of a repeated lookup for `en`, `ru` and `sr-Cyrl` stays within 20% of the 020 values.
- **SC-006**: The 020 tables and indexes take at most 350 MB.

## Assumptions

- The source labels some ekavian forms; unlabelled forms stay unverified until Feature B checks them automatically.
