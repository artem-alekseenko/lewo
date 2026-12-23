# Feature Specification: Translations Through the Full Word

**Feature Branch**: `025-alternative-forms`

**Created**: 2026-12-23

**Status**: Accepted (2026-12-23)

**Input**: Owner report and decision of 2026-12-23: `tarp` shows no Russian translation on test.lewo.app. Use the source's `alt_of` links
of short forms and spelling variants, and keep the word's own meanings, such as the verb `tarp`, in the list.

**Normative sources**: Constitution 2.0.0; ADRs 0001, 0003 (with 021 ADR 0001), 0004; specifications 018 and 020–024, valid except where
named here. This feature extends 018 FR-002. No ADR change; earlier artifacts are not edited.

## Background

The source writes "Clipping of tarpaulin" for the noun `tarp` and keeps the translations at `tarpaulin`. It names the full word in
`alt_of`. The import reads only `form_of` (inflections), so the link is lost. In the pinned file (2026-10-01) about 138,000 English senses
of 110,000 words carry a link that FR-001 accepts.

## Scope

**In scope**: Importing the links, lookup through them, naming the word of each meaning on the page, the import runbook.

**Out of scope**: AI translations and words that no dictionary translates (separate feature), the frequency queue and meaning ranks,
translated glosses, production steps.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - A short form gives the translations of its full word (Priority: P1)

**Independent Test**: Import a fixture with `tarp` and `tarpaulin`; look up `tarp` with native language `ru`.

**Acceptance Scenarios**:

- **AC-US1-001**: **Given** the noun `tarp` is a clipping of `tarpaulin`, which has a Russian translation, **When** a user with native
  language `ru` looks up `tarp`, **Then** the meanings of `tarpaulin` come first, with that translation as cue.
- **AC-US1-002**: **Given** the verb `tarp` names no full word, **When** `tarp` is looked up, **Then** its meaning follows those of
  `tarpaulin`, and the meaning "Clipping of tarpaulin" is not listed.
- **AC-US1-003**: **Given** `tarps` is the plural of `tarp`, **When** `tarps` is looked up, **Then** the translated meanings of
  `tarpaulin` are returned.
- **AC-US1-004**: **Given** a typed word with its own native-language translation, **When** it is looked up, **Then** the result is the same
  as before this feature.

### User Story 2 - The page says which word a meaning belongs to (Priority: P1)

- **AC-US2-001**: **Given** a result with meanings of `tarpaulin` and of `tarp`, **When** it is shown for the typed form `tarp`, **Then**
  each meaning of `tarpaulin` names that word and the meaning of `tarp` does not.

### Edge Cases

- The full word is missing from the dictionary or has no native-language translation: the next link is tried, then the result is as before.
- A sense names itself, or a word that differs only in letter case: no link is stored.
- Two words name each other: links are followed once, so lookup ends.
- The active version was imported by an earlier image: it holds no links and lookup works as before.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The import MUST store, for an English sense, the first word of its `alt_of` when the sense is tagged `alternative` or
  `abbreviation` and is not tagged `misspelling`, `pronunciation-spelling`, `nonstandard`, `obsolete`, `archaic` or `contraction`. A word
  whose match key equals that of the headword MUST NOT be stored.
- **FR-002**: The link MUST be stored apart from the base form of an inflection. The frequency queue and meaning ranks MUST NOT change.
- **FR-003**: The mapping rule MUST become `wiktextract-mapping/4`. Concept keys MUST NOT change.
- **FR-004**: When a result has no native-language translation, lookup MUST try in this order and stop at the first result that serves the
  user better: base words of the typed form (as in 018), full words of the typed form, full words of its base words. At most three words
  are tried for each form, those named by most senses first, then by order in the file.
- **FR-005**: A result found through a full word MUST hold the meanings of the full word first, then the meanings of the form that led
  to it, without the meanings that are links. It holds at most 20 meanings: the last meanings of the full word are left out
  first, but at least one stays. The outcome MUST be computed from the joined list.
- **FR-006**: The page MUST name the word of a meaning when the result mixes words and that word is not the typed one. When all meanings
  belong to one other word, one line above the list names it, in wording that is true for inflections and for short forms.

## Domain Model Impact *(mandatory)*

None. Meanings keep their `Concept`; a saved entry belongs to the concept of the chosen meaning.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-001 | Reading the links fails or times out | Treat as no links | Nothing stored | Next lookup | Result of the typed form |

## Contract and Compatibility Impact *(mandatory)*

No contract change. The new column is nullable, so the previous image keeps working on the new schema.

## Offline Behavior *(mandatory)*

Unchanged.

## Security, Privacy, and Child Safety *(mandatory)*

No privilege, data or role change. Existing table grants cover the column.

## Observability Requirements *(mandatory)*

Unchanged.

## AI and Infrastructure Cost Impact *(mandatory)*

No AI or paid service. Two more local reads, only for a word without a native-language translation.

## Experiment Impact *(mandatory)*

None.

## Accessibility and Localization *(mandatory)*

The word of a meaning is part of the radio label and carries the `lang` and `dir` of the lookup language. Texts exist in every UI locale.

## Test Strategy *(mandatory)*

| Risk | Test |
|---|---|
| Wrong links stored (FR-001) | Mapping tests for each accepted and refused tag |
| Queue changes (FR-002) | Integration: equal queue with and without links |
| Lookup order, joined list, loops (FR-004, FR-005) | Integration on stored rows |
| Previous image (compatibility) | Existing `knowledge_previous_image` |
| Page (FR-006) | Component tests |

## Migration Requirements *(mandatory)*

One additive migration, 6012. The links appear after the same pinned file is imported again under a new label, activated and ranked.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: On test.lewo.app `tarp` shows a Russian translation from `tarpaulin`, and the verb stays in the list.
- **SC-002**: Queue units and meaning ranks of the pinned file equal those of 024.

## Assumptions

- The first native-language translation found is good enough to stop. A form with several full words (`ad`) shows one of them.
