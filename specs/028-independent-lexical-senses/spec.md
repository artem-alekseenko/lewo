# Feature Specification: Preservation of Independent Lexical Senses

**Feature Branch**: `028-independent-lexical-senses`

**Created**: 2026-12-24

**Status**: Accepted by the owner on 2026-12-24. Implemented on this branch; SC-001 to SC-005 hold on
the pinned dictionary ([evidence](evidence/pinned-dictionary.md))

**Input**: Owner decision of 2026-12-24 (decision D2 of feature 027): correct lookup first, so that resolving a word form adds results and does
not remove the word's own meanings. Feature 027 is blocked by this feature.

**Normative sources**: Constitution 2.0.0; ADRs 0001, 0003 (with 021 ADR 0001), 0004; specifications 018 and 020–025, valid except where named
here. This feature **amends** 018 FR-002 (a base word's meanings are returned "instead", at most 20 meanings) and 025 FR-004 and FR-005
(which meanings a joined list holds, its order and limit). No ADR change.

## Background

`colours` is the plural of `colour` and also a word of its own: "Flag denoting the nationality of a vessel". When the word has no
native-language translation, lookup asks its base word and returns only the base word's result. The own meaning disappears, together with its
translations into the user's other languages. 025 joins the two lists only when the answer comes through a full word (`tarp` →
`tarpaulin`), and even there it drops every meaning that carries a link, also one that explains a meaning of its own.

This happens on `main` today, without the links of 027. 19,414 words have both a note about a base word and a meaning of their own; 2,025 of
them are among the first 10,000 words. 1,731 of these 2,025 lose own meanings for at least one native language, and 754 lose translations into
other languages with them. [research.md](research.md) holds the cause, the prototype and the numbers.

## Owner decisions of 2026-12-24

- **D1. Limit of a joined result.** Keeping own meanings and the 20-meaning limit together pushes out translated meanings of the other word:
  1,041 results of 116 frequent words in the prototype ([research R5](research.md#r5-the-limit-of-20)). Approved: one word still
  gives at most 20 meanings, a joined result at most 60. The longest result measured has 50. This changes one number in the `v1` contract. An old
  page that is still open rejects a longer result until it is reloaded.
- **D2. The relation as a separate field.** Decided: not in this feature ([research R7](research.md#r7-the-relation-as-metadata)).

## Scope

**In scope**: Which meanings a result holds after a successful fallback, their order and limit, telling a pure note about a form from a meaning,
a repeatable comparison through the real lookup.

**Out of scope**: When a fallback starts and how many words it tries, new links (027), dictionary data and import, combining, L1 and L2 storage,
meaning ranks, AI, showing the grammatical relation as a field, production steps.

## Terms

| Term | Meaning |
|---|---|
| **Own meaning** | A meaning of the typed form that is not a structural note |
| **Structural note** | A meaning that only says how the form relates to another word ("plural of colour"). [data-model.md](data-model.md#structural-note) defines it; in doubt a meaning is an own meaning |
| **Resolved meaning** | A meaning of a base word or full word that lookup reached from the typed form |
| **Successful fallback** | A step of 025 FR-004 whose result is served instead of the typed form's result alone |
| **Earlier result** | The first fallback result without a native-language translation but with more use than the typed form's own; today a later step replaces it |

## User Scenarios & Testing *(mandatory)*

### User Story 1 - A word form keeps its own meanings (Priority: P1)

**Why this priority**: The dictionary holds the meaning and the user typed exactly this word, but cannot see or save it.

**Independent Test**: Store `colours`, `colour` and `color` as the dictionary lists them and look up `colours` with native language `ru`.

**Acceptance Scenarios**:

- **AC-US1-001**: **Given** `colours` has the own meaning "Flag denoting the nationality of a vessel" without any translation and a base word
  with Russian translations, **When** it is looked up with native language `ru`, **Then** the translated meanings of the other word come first and
  the flag meaning is in the list.
- **AC-US1-002**: **Given** `neighboring` has an own meaning translated into French but not into Hebrew, **When** a user with native language `he`
  and the learning language `fr` looks it up, **Then** the own meaning is in the list with its French translations.
- **AC-US1-003**: **Given** `colours` also has the note "plural of colour", **When** a fallback succeeds, **Then** the note is not listed.
- **AC-US1-004**: **Given** a word whose own meaning has a native-language translation, **When** it is looked up, **Then** the result is the same as
  before this feature.
- **AC-US1-005**: **Given** no base or full word has a useful translation, **When** the word is looked up, **Then** the result is the same as before,
  notes included.

### User Story 2 - The user sees which word a meaning belongs to (Priority: P1)

- **AC-US2-001**: **Given** a result with meanings of `color`, `colour` and `colours`, **When** it is shown for `colours`, **Then** each meaning of
  another word names that word, and the meanings of `colours` do not.

### User Story 3 - The owner sees that nothing is lost (Priority: P2)

- **AC-US3-001**: **Given** a dictionary database, **When** a word list is looked up with the old and the new lookup, **Then** the comparison lists
  every added and removed meaning and translation, and separates notes, own meanings and resolved meanings.

### Edge Cases

- A linked sense explains itself ("Abbreviation of Toronto: the largest city in Ontario"): it is an own meaning and stays.
- A note has a translation (`those`: "plural of that"): it stays.
- The typed form and the other word have the same gloss: both stay, because they are different `Concept`s of different words.
- One `Concept` is reached twice: it is listed once, at its first place.
- The own meanings and the resolved ones exceed the limit: FR-006 decides.
- `tarps` → `tarp` → `tarpaulin`: own meanings of all three are kept.
- `civilised`: a base word gives only a French translation, a later full word gives the native one. The meanings of both are listed.
- Two words name each other, or a chain is longer: unchanged, one link step.
- Reading the notes fails: nothing is recognized as a note, so nothing is left out.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: After a successful fallback the result MUST hold every own meaning of the typed form, with all its translations into the requested
  languages. This applies to base words, full words and full words of base words. An earlier result MUST be kept in the
  same way when a later step answers.
- **FR-002**: A meaning is a structural note only when all conditions of [data-model.md](data-model.md#structural-note) hold: the source marks
  the relation, the whole gloss is the fixed wording for it, and the meaning has no translation. A meaning that fails any condition MUST be
  treated as an own meaning.
- **FR-003**: After a successful fallback, structural notes of the typed form MUST NOT be listed. Notes of a base word that led to a full word or
  gave the earlier result MUST NOT be listed either. In every other result notes stay, because they are the only hint to the other word.
- **FR-004**: The order MUST be: (1) translated meanings of the resolved words, (2) translated own meanings, (3) other meanings of the resolved
  words, (4) other own meanings. Resolved words follow in this order: the word that answered, the base word that led to it, the earlier result.
  "Translated" means into any requested language. Inside each word the order of its own result stays, including meaning ranks (020 FR-016).
- **FR-005**: A `Concept` MUST be listed once. Meanings MUST NOT be merged, and a translation MUST NOT move from one meaning to another. Every
  listed meaning keeps its `ConceptId`, `SenseId`s, provenance, translations and preselection.
- **FR-006**: The result of one word holds at most 20 meanings, as before. A joined result holds at most 60 (D1). Beyond it, untranslated
  resolved meanings MUST be left out from the end, then translated ones. Own meanings of the typed form are never left out for this reason.
- **FR-007**: The steps, their order, the condition that starts and ends them, the link depth and the three words per step of 025 FR-004 MUST
  NOT change. For each word and language set, the same step answers as before.
- **FR-008**: Joining MUST NOT call a source for dictionary data, write to L1 or L2, or create a `Concept`, `Lexeme` or `Sense`.
- **FR-009**: The outcome MUST be computed from the joined list, as in 025 FR-005.
- **FR-010**: A repeatable comparison MUST run the real lookup over a word list and compare meanings, translations and identifiers by the
  logical identity of [data-model.md](data-model.md#logical-identity-for-comparisons).

## Domain Model Impact *(mandatory)*

**Affected Concepts**: None. A structural note is a property of how a result is composed; `Lexeme`, `Sense` and `Concept` stay as stored.

**Invariants**:

- **DM-001**: Looking up the same words in the same order leaves the same rows in L1, L2 and provenance as before this feature.
- **DM-002**: A saved entry refers to the `Concept` and `Sense`s of the chosen meaning. Existing entries and progress do not change.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-001 | Reading base words or links fails or times out | Treat as none, as 025 FM-001 | Nothing stored | Next lookup | At most: a note is listed among the meanings |
| FM-002 | The source changes the wording of notes | They count as own meanings | Nothing lost | Extend the list in a later feature | A note is listed among the meanings |
| FM-003 | The base word's source call fails | As before: outcome of 018 FM-008 | Nothing stored | Next lookup | The typed form's result |

## Contract and Compatibility Impact *(mandatory)*

`LookupResult.meanings` allows 60 instead of 20 entries in the vocabulary `v1` contract; no field changes ([contracts](contracts/README.md)). No
database or import change. The word of a meaning is already `typed.displayForm`, and the page names it (025 FR-006). The previous image works on
the same database.

## Offline Behavior *(mandatory)*

Unchanged: lookup needs the server.

## Security, Privacy, and Child Safety *(mandatory)*

No privilege, role or data change. Gloss text is compared with fixed wording and never executed. No user data is stored.

## Observability Requirements *(mandatory)*

Unchanged.

## AI and Infrastructure Cost Impact *(mandatory)*

No AI or paid service. No additional read: one read of all links of a form replaces the two of today.

## Experiment Impact *(mandatory)*

None: the change corrects lost data and has no variants.

## Accessibility and Localization *(mandatory)*

The page of 025 FR-006 names the word of each meaning inside the radio label in every UI locale. No text changes. The list can be longer; it
stays one radio group.

## Test Strategy *(mandatory)*

| Risk or requirement | Test |
|---|---|
| Note or meaning (FR-002) | Unit tests: each fixed wording, a tail with its own explanation, a note with a translation, unknown wording |
| Own meaning with a native-language translation, with another translation, without any (FR-001, AC-US1-004) | Lookup integration on stored rows |
| Several parts of speech, equal and different glosses, a base word with more translations (FR-001, FR-005) | Lookup integration |
| Several base words, three full words, a chain, an earlier result (FR-001, FR-004, FR-007) | Lookup integration; all existing 025 cases |
| Limits (FR-006) | Unit tests at 20 for one word and at 59, 60 and more for a joined list |
| Contract | Generated schemas; fixtures with 21, 60 and 61 meanings |
| Real regressions | Fixture of the real records of `colours`, `coloured`, `neighbors`, `neighboring`, `organised`, `utilized` |
| Identity, L1, L2, provenance, saved entries (FR-005, FR-008, DM-001, DM-002) | Row digests and identifiers before and after; an entry saved before and read after |
| Determinism, no duplicates | Two runs give equal lists; no `Concept` twice |
| Page (AC-US2-001) | Component test with three words |
| Comparison (FR-010) | Fixture run and small files, among them one translation replaced by another |

Omitted: AI, load and browser tests, because no model, query load or screen changes.

## Migration Requirements *(mandatory)*

None. The change takes effect with the image and ends with its rollback. No import, activation or `rank` is needed.

## Success Criteria *(mandatory)*

### Measurable Outcomes

Measured with the real lookup on the pinned dictionary in a local database, for the 19,414 words of [research R3](research.md#r3-size) and the
75 words of [affected-words.txt](affected-words.txt) with the links of 027 added on a copy.

- **SC-001**: No own meaning and no translation of one is lost. For each word, native language and language set, the result contains every own
  meaning that the typed form's result has without any fallback, with the same translations.
- **SC-002**: No other loss. Compared with the previous lookup, coverage and the first meaning stay, and only structural notes may be missing.
- **SC-003**: `ConceptId`, `SenseId`s and provenance of every meaning present in both results are equal, and no `Concept` appears twice.
- **SC-004**: Row counts and digests of L1, L2 and provenance after the same word list are equal for both lookups.
- **SC-005**: p95 of a repeated lookup is at most 20% slower for the direct path, for a base word and for a full word, each measured apart.
- **SC-006**: The size of results is reported: mean, p95 and the share above 20 and above 40.

## Assumptions

- "Own" says that the dictionary lists the meaning under the typed word, not that it is common or linguistically correct.
- Saving a meaning without any translation is still refused by 018 FR-005.
- Release follows the usual owner approval.
