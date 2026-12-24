---
description: "Task list for feature 028 preservation of independent lexical senses"
---

# Tasks for Preservation of Independent Lexical Senses

Sources: [spec.md](spec.md), [data-model.md](data-model.md), [plan.md](plan.md). Commit messages use `(LEWO-028-Txxx)`. The crate `knowledge` is
not a declarable test package, so its behavior is tested in `lewo_tests`. No task uses AI, changes dictionary data or touches production.

The owner decided D1 and D2 and allowed implementation on 2026-12-24.

## Phase 1: Building blocks

- [x] T001 Add form_links to the KnowledgeSource port in ports/source.rs with an empty default: for a language and lookup key it returns links with kind (inflection or alternative), word and gloss of the linking sense. Implement it in wiktionary_source.rs with one query for the active version that keeps the order of BASE_FORMS_SQL and ALTERNATIVE_FORMS_SQL inside each kind. knowledge_lookup.rs checks kinds, order and glosses for a form with two base words, two full words and a row with both columns (depends: none) (validation: cargo-clippy; cargo-test:knowledge_lookup)
- [x] T002 Add the pure function of data-model.md, section Structural note, as application/form_note.rs in the crate knowledge. The new test target knowledge_form_note covers every relation in both letter cases, every tail, every row of the example table, a wrong word, text after an allowed tail and a note with a translation (FR-002, FM-002) (depends: T001) (validation: cargo-clippy; cargo-test:knowledge_form_note)
- [x] T003 Add the pure function that joins the groups answered, led, earlier and own as application/join_result.rs: each Concept once at its first group, order of FR-004, limit of 60 by FR-006, outcome of the joined list by FR-009. The new test target knowledge_join_result covers order, a Concept in two groups, equal glosses of different Concepts, 59, 60 and 61 meanings, 20 own meanings that all stay, and equal output for equal input (depends: none) (validation: cargo-clippy; cargo-test:knowledge_join_result)

## Phase 2: Contract

- [x] T004 Change maxItems of LookupResult.meanings from 20 to 60 in specs/018-vocabulary-core/contracts/v1/models.tsp, regenerate generated/ with the pinned tools, and update the limit in that contracts README. scripts/contracts/verify-generated.sh passes and its output is recorded. vocabulary_contract_fixtures.rs asserts the limit in the generated schema (D1, FR-006) (depends: none) (validation: cargo-test:vocabulary_contract_fixtures)
- [x] T005 Extend web/tests/contract/vocabulary_api_client.test.ts: a lookup answer with 21 and with 60 meanings is accepted and one with 61 is rejected (depends: T004) (validation: web-typecheck; web-test-unit; web-build)

## Phase 3: User Story 1 – A word form keeps its own meanings (P1)

- [x] T006 [US1] In application/lookup.rs read the links of the typed form once with form_links and use them for its base words and full words. When a base word answers, return the join of its result with the own meanings of the typed form. Steps, order and limits of words stay. knowledge_lookup.rs covers a form with an own meaning and a note (AC-US1-001, AC-US1-003), a word with its own native-language translation (AC-US1-004), no useful translation anywhere (AC-US1-005) and a failed read of links (FM-001) (depends: T001, T002, T003, T004) (validation: cargo-clippy; cargo-test:knowledge_lookup; cargo-test:knowledge_storage_first_reuse; cargo-test:vocabulary_http)
- [x] T007 [US1] In application/lookup.rs use the same join when a full word of the typed form or of a base word answers, with the own meanings of the leading base word, and remove the function join with its unit test. knowledge_lookup.rs covers own meanings of all three words in tarps to tarp to tarpaulin and a linked sense with its own explanation that stays; the other 025 cases pass unchanged (FR-001, FR-003) (depends: T006) (validation: cargo-clippy; cargo-test:knowledge_lookup; cargo-test:vocabulary_http)
- [x] T008 [US1] In application/lookup.rs keep the first result that serves better without a native-language translation as the group earlier when a later step answers, and join it with the own meanings when none does. knowledge_lookup.rs covers a base word with only a French translation followed by a full word with the native one, and the case without a later answer (FR-001) (depends: T007) (validation: cargo-clippy; cargo-test:knowledge_lookup)
- [x] T009 [US1] Remove base_forms and alternative_forms from ports/source.rs and wiktionary_source.rs with their SQL, move their remaining tests to form_links, and update the module description of lookup.rs to the steps and order of this feature (depends: T008) (validation: cargo-clippy; cargo-test:knowledge_lookup; cargo-test:knowledge_frequency_queue)

## Phase 4: Regressions

- [x] T010 [P] [US1] Add the new test target knowledge_own_senses with a fixture of the real records of colours, coloured, neighbors, neighboring, organised, utilized and the words they lead to. For native language ru with fr, and for he with fr, each result holds every own meaning with its French translations. A result of a successful fallback holds no structural note of the typed form (FR-003); neighboring with ru has its own native-language translation, needs no fallback and keeps its note (AC-US1-001 to AC-US1-004) (depends: T009) (validation: cargo-clippy; cargo-test:knowledge_own_senses)
- [x] T011 [US1] Extend knowledge_own_senses.rs with own meanings of another part of speech, an equal and a different gloss of the typed and the base word, a base word with more translations, an own meaning without any translation, two base words and three full words. No Concept appears twice, no translation moves between meanings, and two runs give equal lists (FR-004, FR-005, FR-007) (depends: T010) (validation: cargo-clippy; cargo-test:knowledge_own_senses)
- [x] T012 [US1] Extend knowledge_own_senses.rs with a check that repeated lookups of the fixture words after the first one leave row digests of lookup records, lexemes, concepts, senses and provenance unchanged, and that the first lookups store exactly the rows of the words visited. learning_save_entry.rs saves an own meaning from a joined result with its French translation and reads an entry saved from the base word unchanged (FR-008, DM-001, DM-002) (depends: T011) (validation: cargo-clippy; cargo-test:knowledge_own_senses; cargo-test:learning_save_entry)

## Phase 5: User Story 2 – The user sees which word a meaning belongs to (P1)

- [ ] T013 [P] [US2] Extend web/tests/component/vocabulary_lookup_view.test.ts with a result for colours that holds meanings of color, colour and colours: the first two are named inside the radio labels, the last is not, the line above the list is hidden, the first meaning is chosen, and saving an own meaning sends its concept and sense identifiers (AC-US2-001) (depends: T005) (validation: web-typecheck; web-test-unit; web-build)

## Phase 6: User Story 3 – The owner sees that nothing is lost (P2)

- [ ] T014 [US3] Add the new test target knowledge_lookup_compare with an ignored test that reads a database address, a word list and native languages from the environment, runs the real lookup and writes per word and language the meanings with logical identity, identifiers, provenance count, translations and time. A test on a fixture checks the file format and equal content for two runs (FR-010) (depends: T009) (validation: cargo-clippy; cargo-test:knowledge_lookup_compare)
- [ ] T015 [US3] In knowledge_lookup_compare.rs add a comparison of two such files by sets of logical identities: added and removed meanings and translations, changed identifiers, coverage and first meaning, with removed structural notes, own meanings and resolved meanings listed apart. Tests on small files cover a gain, a lost meaning, a lost note, another order and one translation replaced by another while the count stays the same, which is a loss (AC-US3-001) (depends: T014) (validation: cargo-clippy; cargo-test:knowledge_lookup_compare)
- [ ] T016 [US3] In knowledge_lookup_compare.rs add a summary with result sizes (mean, p95, above 20, above 40) and p50 and p95 of the times, and the ignored test compare that reads two paths from the environment. A test on two small files checks the numbers (SC-005, SC-006) (depends: T015) (validation: cargo-clippy; cargo-test:knowledge_lookup_compare)

## After the campaign

The coordinating agent runs the workspace and web suites and [quickstart.md](quickstart.md) on the pinned dictionary. This run is the acceptance
gate: the feature is accepted only when SC-001 to SC-005 hold there. The announcement in docs/announcements.md is written with the release.
