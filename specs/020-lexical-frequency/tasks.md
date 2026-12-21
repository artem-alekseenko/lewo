---
description: "Task list for feature 020 word frequency and dictionary corrections"
---

# Tasks for Word Frequency and Dictionary Corrections

Sources: [spec.md](spec.md), [plan.md](plan.md), [research.md](research.md), [data-model.md](data-model.md),
[contracts/README.md](contracts/README.md), [adrs/0001](adrs/0001-frequency-data.md). Commit messages use `(LEWO-020-Txxx)`.
The crate `knowledge` is not a declarable test package, so its behavior is tested in `lewo_tests`. No task uses AI, touches production or
asks a person to judge translations.

## Phase 1: Foundation

- [ ] T001 Add backend/migrations/knowledge/6008_search_keys.sql: the wider primary key and the `derivation` column of l0_translations, and `lexemes.lookup_key` with its index (data-model.md Changed tables). It applies to a database with 018 rows and keeps them. Add 6008 to the version lists of the migration tests (depends: none) (validation: cargo-test:knowledge_migrations; cargo-test:profile_migration_smoke)
- [ ] T002 Add backend/migrations/knowledge/6009_frequency.sql with the five tables, checks and grants of data-model.md New tables. The role test proves that lewo_knowledge reads only frequency_sources and concept_frequencies and writes none of the five. Zero counts are refused (depends: T001) (validation: cargo-test:knowledge_migrations; cargo-test:profile_migration_smoke; cargo-test:knowledge_role_grants)

## Phase 2: User Story 1 – Find a word typed without stress marks (P1)

Checkpoint: AC-US1-001 and AC-US1-002 pass.

- [ ] T003 [US1] Change backend/crates/knowledge/src/domain/normalization.rs to `lexeme-normalization/2` (FR-001) and expose the match key, equal to the rule 1 search key. Tests in knowledge_normalization.rs cover `соба́ка`, `жѝвот`, kept letters `й ё č ć š ž đ`, and equality with rule 1 for all other languages. Update rule names in other tests (depends: none) (validation: cargo-clippy; cargo-test:knowledge_normalization; cargo-test:knowledge_domain)
- [ ] T004 [US1] Use the match key instead of the search key when wiktextract/mapping.rs removes repeats and when application/combine.rs compares forms (FR-003, research R2). `за́мок` and `замо́к` of one meaning give two rows with one search key, and two sources listing them are not joined by that pair (depends: T001, T003) (validation: cargo-clippy; cargo-test:knowledge_wiktextract_mapping; cargo-test:knowledge_combining)
- [ ] T005 [US1] Write `lexemes.lookup_key` in knowledge_repository.rs and find senses by the indexed column. Rows without a key are still found through the normalized form (FR-004, research R7). A lookup of `собака` finds a stored `соба́ка` with and without a stored key (depends: T001, T003) (validation: cargo-clippy; cargo-test:knowledge_lookup; cargo-test:knowledge_storage_first_reuse)
- [ ] T006 [US1] Fill `lookup_key` of every stored lexeme during activation, in the batches of application/revalidate.rs and revalidation_store.rs (FR-004). After activation no lexeme has an empty or outdated key, and an interrupted activation changes none (depends: T005) (validation: cargo-clippy; cargo-test:knowledge_revalidation_retention)
- [ ] T007 [US1] Add lewo_tests/tests/knowledge_identity_preservation.rs. Starting from rows with rule 1 keys and saved learning units, import and activation under rule 2 keep all lexeme, concept, sense and unit identifiers. `замок` returns both words, and displayed forms keep their marks (AC-US1-002, FR-002, DM-001, DM-002) (depends: T004, T006) (validation: cargo-test:knowledge_identity_preservation)

## Phase 3: User Story 2 – Serbian in both scripts, one standard (P1)

Checkpoint: AC-US2-001 to AC-US2-003 pass.

- [ ] T008 [US2] Add backend/crates/knowledge/src/domain/serbian.rs with pure functions for strong and weak ekavian counterparts and for the `sr-cyrl-latn/1` display form (data-model.md Serbian rules). Test target knowledge_serbian.rs covers `mlijeko`, `ljekar`, `vaseljena`, `Љубав`, `ЉУБАВ`, `жѝвот`, mixed scripts and foreign letters (depends: T003) (validation: cargo-clippy; cargo-test:knowledge_serbian)
- [ ] T009 [US2] Change the Serbo-Croatian label rule in wiktextract/mapping.rs to the label table of data-model.md and rename the rule to `wiktextract-mapping/2` (FR-005, FR-006). `Latin`, `Ekavian` and `Serbia` rows are stored, and out-of-scope labels are counted as sr_out_of_scope_label. Update rule names in other tests (depends: T004) (validation: cargo-clippy; cargo-test:knowledge_wiktextract_mapping; cargo-test:knowledge_snapshot_import)
- [ ] T010 [US2] Drop forms with a counterpart for the same meaning in wiktextract/mapping.rs and add the derived Latin row where a meaning has Cyrillic only (FR-007, FR-008). All rows of the data-model.md case table that concern one line pass, and the import stores `derivation` (depends: T008, T009) (validation: cargo-clippy; cargo-test:knowledge_wiktextract_mapping; cargo-test:knowledge_snapshot_import)
- [ ] T011 [US2] Collect forms with a strong counterpart in wiktextract/snapshot.rs and delete their Serbian rows, with Latin rows derived from them, in the import transaction before commit (FR-007, FR-009). The report counts label, pair, elsewhere and derived rows, and language totals equal the stored rows (depends: T010) (validation: cargo-clippy; cargo-test:knowledge_snapshot_import)
- [ ] T012 [US2] Add lewo_tests/tests/knowledge_serbian_import.rs with a small snapshot built in the test. `tijelo` alone is absent when another entry pairs it with `telo`, `polje` and `vaseljena` stay, a derived form is found by lookup, and the support count stays 1 (AC-US2-002, AC-US2-003, DM-003) (depends: T005, T011) (validation: cargo-test:knowledge_serbian_import)

## Phase 4: User Story 3 – Order words by frequency (P2)

Checkpoint: AC-US3-001 and AC-US3-002 pass.

- [ ] T013 [P] [US3] Add deploy/scripts/export_frequency.py, which writes the two TSV files of contracts/README.md from wordfreq 3.1.1 and a WordNet 3.0 dict folder and prints their SHA-256. A second run gives equal bytes. It refuses another wordfreq version. Add deploy/scripts/test_export_frequency.py with stub inputs (depends: none) (validation: docker-compose-build-app)
- [ ] T014 [P] [US3] Add backend/crates/knowledge/src/domain/frequency.rs with a Zipf type, conversion to linear frequency, the lemma sum of FR-011 and the order of FR-012. Test target knowledge_frequency.rs shows two forms of Zipf 5.00 giving 5.30, `saw` not added to `see`, and unknown after known (depends: none) (validation: cargo-clippy; cargo-test:knowledge_frequency)
- [ ] T015 [US3] Add backend/crates/knowledge/src/infrastructure/frequency_tsv.rs, a streaming reader of both TSV formats that validates header, number range and line length and returns the file digest. Bad header, zero count, a long line and invalid UTF-8 give a named error with the line number (depends: T014) (validation: cargo-clippy; cargo-test:knowledge_frequency)
- [ ] T016 [US3] Add application/import_frequency.rs and infrastructure/frequency_store.rs to load one source in one transaction with an audit line (FR-010). Test target knowledge_frequency_import.rs shows that an equal digest changes nothing, a wrong digest keeps the old rows, and a new file replaces only its own source (depends: T002, T015) (validation: cargo-clippy; cargo-test:knowledge_frequency_import)
- [ ] T017 [P] [US3] Add backend/crates/knowledge/src/application/wordnet_link.rs with the pure rule `wordnet-link/1` (research R5, FR-013). Test target knowledge_wordnet_link.rs covers one meaning on both sides, a clear match, a tie, fewer than two shared stems, and a close second meaning. The last three stay unresolved (depends: none) (validation: cargo-clippy; cargo-test:knowledge_wordnet_link)
- [ ] T018 [US3] Add application/build_ranks.rs to compute word_ranks for the active dictionary version from form frequencies and base-form links, in one transaction, and to delete ranks of other versions (FR-011, FR-012, DM-004, DM-005). Ten runs give equal rows, and an interrupted run keeps the old ones (depends: T016) (validation: cargo-clippy; cargo-test:knowledge_frequency_import)
- [ ] T019 [US3] Extend application/build_ranks.rs to store concept_frequencies through `wordnet-link/1` and to set orders_meanings only when the most frequent WordNet meaning of the word is linked (FR-013, FR-014). Tests cover a linked main meaning, an unlinked main meaning and a tie of counts, which sets no flag (depends: T017, T018) (validation: cargo-clippy; cargo-test:knowledge_frequency_import)
- [ ] T020 [US3] Add the subcommands `frequency`, `rank` and `queue` of contracts/README.md to bin/knowledge_import.rs and composition/knowledge_import.rs. Unknown values print as `unknown`, failures exit non-zero, and `queue` stops with a clear message when no order exists for the active version (FM-003) (depends: T019) (validation: cargo-fmt-check; cargo-clippy; cargo-test:knowledge_frequency_import)

## Phase 5: User Story 4 – Know how complete the dictionary is (P2)

Checkpoint: AC-US4-001 and AC-US4-002 pass.

- [ ] T021 [US4] Add application/coverage.rs and infrastructure/coverage_store.rs with the numbers of data-model.md Coverage report for the first N words. Test target knowledge_coverage.rs compares every number with a hand-counted data set that has gaps in each language (FR-016, AC-US4-001) (depends: T010, T018) (validation: cargo-clippy; cargo-test:knowledge_coverage)
- [ ] T022 [US4] Add the subcommand `coverage --top N[,N...]` to knowledge_import. The text shows words, meanings and languages, derived Latin forms, Serbian forms without evidence and the sentence that correctness is not measured (AC-US4-002) (depends: T020, T021) (validation: cargo-fmt-check; cargo-clippy; cargo-test:knowledge_coverage)

## Phase 6: User Story 5 – Usual meaning first (P3)

Checkpoint: AC-US5-001 passes.

- [ ] T023 [US5] Read concept_frequencies for English words in lookup_store.rs and add the count to the order of meanings in application/lookup.rs as data-model.md states (FR-015). Test target knowledge_meaning_order.rs shows the linked main meaning first, unknown after known, and no effect on completeness order (depends: T005, T019) (validation: cargo-clippy; cargo-test:knowledge_meaning_order; cargo-test:knowledge_lookup)
- [ ] T024 [US5] Extend knowledge_meaning_order.rs: words without a linked main meaning, words typed in Russian, and a dictionary version without a built order give results equal to those without frequency data (AC-US5-001, FR-014, FM-003) (depends: T023) (validation: cargo-test:knowledge_meaning_order)

## Phase 7: Cross-story completion

- [ ] T025 List loaded frequency sources after the dictionary sources in application/data_sources.rs and lookup_store.rs in the existing response shape (FR-017). vocabulary_http.rs checks name, version, licence and notice, and an empty list of frequency sources changes nothing (depends: T016) (validation: cargo-clippy; cargo-test:vocabulary_http)
- [ ] T026 Update deploy/ansible/knowledge-import-runbook.md in Russian with export, `frequency`, `rank`, `queue`, `coverage`, the new report counts, repeating `rank` after each activation, and the first activation under rule 2 with the same pinned file. Production steps keep their separate owner approval (FR-018) (depends: T013, T022) (validation: docker-compose-build-app)
- [ ] T027 Run the whole workspace test suite and fix regressions caused by this feature. No existing assertion is weakened, and rule names in tests are the current ones (depends: T007, T012, T024, T025) (validation: cargo-workspace-test; cargo-fmt-check; cargo-clippy)
