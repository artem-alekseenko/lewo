---
description: "Task list for feature 020 word frequency and dictionary corrections"
---

# Tasks for Word Frequency and Dictionary Corrections

Sources: [spec.md](spec.md), [plan.md](plan.md), [research.md](research.md), [data-model.md](data-model.md),
[contracts/README.md](contracts/README.md), [adrs/0001](adrs/0001-frequency-data.md). Commit messages use `(LEWO-020-Txxx)`.
The crate `knowledge` is not a declarable test package, so its behavior is tested in `lewo_tests`. No task uses AI, touches production or
asks a person to judge translations.

## Phase 1: Foundation

- [x] T001 Add backend/migrations/knowledge/6008_search_keys.sql with the nullable columns and indexes of data-model.md Changed tables, and add 6008 to the version lists of the migration tests. It applies to a database with 018 rows, keeps them, and changes no key or existing column (depends: none) (validation: cargo-test:knowledge_migrations; cargo-test:profile_migration_smoke)
- [x] T002 Add backend/migrations/knowledge/6009_frequency.sql with the six tables, checks, cascades and grants of data-model.md New tables. The role test proves that lewo_knowledge only reads frequency_sources, frequency_builds and meaning_ranks. Zero counts and a unit without exactly one of position and folded_into are refused (DM-004) (depends: T001) (validation: cargo-test:knowledge_migrations; cargo-test:profile_migration_smoke; cargo-test:knowledge_role_grants)
- [x] T003 Add lewo_tests/tests/knowledge_previous_image.rs. It runs the L0, lexeme, sense, provenance, lookup and activation statements of the 018 code, copied from commit d59653e, on the new schema holding rows with search keys and derived rows. All succeed, no row is lost, and the new columns keep their values (FM-006, research R9) (depends: T001, T002) (validation: cargo-test:knowledge_previous_image)

## Phase 2: User Story 1 – Find a word typed without stress marks (P1)

Checkpoint: AC-US1-001 and AC-US1-002 pass.

- [x] T004 [US1] Change backend/crates/knowledge/src/domain/normalization.rs to `lexeme-normalization/2` (FR-001) and add the match key, equal to the rule 1 search key. Tests in knowledge_normalization.rs cover `соба́ка`, precomposed `ѝ` and `ā`, kept letters `й ё č ć š ž đ`, and equality of both keys with rule 1 for all other languages. Update rule names in other tests (depends: none) (validation: cargo-clippy; cargo-test:knowledge_normalization; cargo-test:knowledge_domain)
- [x] T005 [US1] Make wiktextract/mapping.rs write the match key to lookup_key and the search key to search_key where they differ, and make application/combine.rs compare match keys (FR-003). `за́мок` and `замо́к` of one meaning stay two rows with one search key, and two sources listing them are not joined by that pair (depends: T001, T004) (validation: cargo-clippy; cargo-test:knowledge_wiktextract_mapping; cargo-test:knowledge_combining)
- [x] T006 [US1] Find L0 rows in infrastructure/wiktionary_source.rs by lookup_key or search_key (FR-004). A lookup of `собака` returns a stored `соба́ка` row, a row without search_key is found exactly as before, and the L0 import writes search_key (FM-004) (depends: T005) (validation: cargo-clippy; cargo-test:knowledge_lookup; cargo-test:knowledge_snapshot_import)
- [x] T007 [US1] Write `lexemes.search_key` for every new lexeme in knowledge_repository.rs and find senses by that column. Rows without a key are still found by the present scan of their language (FR-004, research R7). A lookup of `собака` finds a stored `соба́ка` with and without a stored key (depends: T001, T004) (validation: cargo-clippy; cargo-test:knowledge_lookup; cargo-test:knowledge_storage_first_reuse)
- [x] T008 [US1] Fill `search_key` of every stored lexeme during activation, in the batches of application/revalidate.rs and revalidation_store.rs (FR-004). After activation no lexeme has an empty or outdated key, and an interrupted activation changes none (FM-005) (depends: T007) (validation: cargo-clippy; cargo-test:knowledge_revalidation_retention)
- [x] T009 [US1] Add lewo_tests/tests/knowledge_identity_preservation.rs. Starting from rows with rule 1 keys and saved learning units, import and activation under rule 2 keep all lexeme, concept, sense and unit identifiers. `замок` returns both words, and displayed forms keep their marks (AC-US1-002, FR-002, DM-001, DM-002) (depends: T006, T008) (validation: cargo-test:knowledge_identity_preservation)

## Phase 3: User Story 2 – Serbian in both scripts, one standard (P1)

Checkpoint: AC-US2-001 to AC-US2-003 pass.

- [x] T010 [US2] Add backend/crates/knowledge/src/domain/serbian.rs with pure functions for ekavian counterparts on the Latin search key and the `sr-cyrl-latn/1` display form (data-model.md Serbian rules). Test target knowledge_serbian.rs covers `mlijeko`, `mlijéko`, `ljekar`, `vaseljena`, `polje`, `Љубав`, `ЉУБАВ`, `жѝвот`, mixed scripts and foreign letters (depends: T004) (validation: cargo-clippy; cargo-test:knowledge_serbian)
- [x] T011 [US2] Change the Serbo-Croatian label rule in wiktextract/mapping.rs to the label table of data-model.md and rename the rule to `wiktextract-mapping/2` (FR-005, FR-006). `Latin`, `Ekavian` and `Serbia` rows are stored, `Ijekavian` with `Serbia` is dropped, and drops are counted as sr_out_of_scope_label (depends: T005) (validation: cargo-clippy; cargo-test:knowledge_wiktextract_mapping; cargo-test:knowledge_snapshot_import)
- [x] T012 [US2] Drop forms with an ekavian counterpart for the same meaning in wiktextract/mapping.rs and count them as sr_ekavian_pair (FR-007, FR-009). The pair rows of the data-model.md case table pass, including `mléko`/`mlijéko`, `vaseljena` and `tijelo` in two meanings (depends: T010, T011) (validation: cargo-clippy; cargo-test:knowledge_wiktextract_mapping)
- [x] T013 [US2] Store derived Latin rows with derivation and derived_from in wiktextract/mapping.rs and the L0 insert of l0_repository.rs where a meaning has Cyrillic only, and count them (FR-008, FR-009). The derivation rows of the case table pass, and the import report shows the count (depends: T012) (validation: cargo-clippy; cargo-test:knowledge_wiktextract_mapping; cargo-test:knowledge_snapshot_import)
- [x] T014 [US2] Read derivation and derived_from in infrastructure/wiktionary_source.rs and carry them in the source answer of the source port and domain provenance types (FR-008). A lookup answer for a derived row names rule and Cyrillic form; other rows have none (depends: T006, T013) (validation: cargo-clippy; cargo-test:knowledge_lookup)
- [x] T015 [US2] Write derivation and derived_from to the sense provenance in application/combine.rs and knowledge_repository.rs; the upsert sets them from the new values (FR-008, DM-003). A derived sense has its own provenance with both values and support count 1 (depends: T014) (validation: cargo-clippy; cargo-test:knowledge_combining; cargo-test:knowledge_lookup)
- [x] T016 [US2] Compare derivation and derived_from in activation revalidation (application/revalidate.rs, revalidation_store.rs) like other provenance values (FR-008, ADR 0003 section 8). A sense that changes from derived to listed loses the mark, the reverse gains it, and identifiers stay (depends: T008, T015) (validation: cargo-clippy; cargo-test:knowledge_revalidation_retention)
- [x] T017 [US2] Add lewo_tests/tests/knowledge_serbian_import.rs with a snapshot built in the test. Labels and pairs give the expected rows, a derived form is found by lookup, keeps rule and Cyrillic form after activation, and adds no support (AC-US2-002, AC-US2-003, DM-003) (depends: T016) (validation: cargo-test:knowledge_serbian_import)

## Phase 4: User Story 3 – Queue words by frequency (P2)

Checkpoint: AC-US3-001 to AC-US3-003 pass.

- [x] T018 [P] [US3] Add backend/crates/knowledge/src/domain/frequency.rs with a Zipf type, linear conversion, folding of FR-012 and the order of FR-013. Test target knowledge_frequency.rs: two forms of Zipf 5.00 give 5.30, a lemma absent from Wordfreq gets its forms' sum, a form with two bases or its own meaning or a folded base does not fold, unknown comes last (AC-US3-002, DM-004) (depends: none) (validation: cargo-clippy; cargo-test:knowledge_frequency)
- [x] T019 [P] [US3] Add infrastructure/frequency_files.rs with a streaming reader of the Wordfreq `cB` MessagePack file (contracts/README.md) that returns forms with Zipf values and the file digest. Test target knowledge_frequency_files.rs uses bytes built in the test; a wrong header, an unknown type, a long string and invalid UTF-8 give named errors (FM-001) (depends: none) (validation: cargo-clippy; cargo-test:knowledge_frequency_files)
- [x] T020 [US3] Add to infrastructure/frequency_files.rs a reader of `WNdb-3.0.tar.gz`: ustar members index.sense and data files, giving sense key, word, part of speech, gloss and count. Tests use an archive built in the test; a missing member, a bad checksum, an oversized member and a bad line give named errors (depends: T019) (validation: cargo-clippy; cargo-test:knowledge_frequency_files)
- [x] T021 [US3] Add application/import_frequency.rs and infrastructure/frequency_store.rs to load one source in one transaction under the lock `knowledge.frequency`, with an audit line (FR-010). Test target knowledge_frequency_import.rs: the stored digest changes nothing, a digest unlike `--sha256` keeps old rows, a new file replaces its source and deletes all builds (depends: T002, T020) (validation: cargo-clippy; cargo-test:knowledge_frequency_import)
- [x] T022 [P] [US3] Add backend/crates/knowledge/src/application/wordnet_link.rs with the pure rule `wordnet-link/1` and the linked prefix (research R5, FR-014). Test target knowledge_wordnet_link.rs: a clear match links; one sense on each side, a better untranslated meaning, a tie and a close second stay unresolved; the prefix stops at an unlinked sense or a tie (depends: none) (validation: cargo-clippy; cargo-test:knowledge_wordnet_link)
- [x] T023 [US3] Add application/build_queue.rs and its queries in frequency_store.rs to build queue_units and the build row, reading the active version after the lock and deleting other builds (FR-011..013, FR-017, FR-018). knowledge_frequency_queue.rs: a word absent from the dictionary, an untranslated and a fully translated word are units; `runs` folds, `saw` not (depends: T018, T021) (validation: cargo-clippy; cargo-test:knowledge_frequency_queue)
- [x] T024 [US3] Extend knowledge_frequency_queue.rs: ten builds of equal inputs give byte-equal units, an interrupted build keeps the old one, and a missing source stops the build with its reason (AC-US3-001, DM-005, FM-002, FM-009) (depends: T023) (validation: cargo-test:knowledge_frequency_queue)
- [x] T025 [US3] Extend application/build_queue.rs to store meaning_ranks through `wordnet-link/1` with prefix ranks over all parts of speech of a word (FR-014, FR-015, DM-006). Tests: a linked top sense, an unlinked top sense, a tie at the top, and two English words that never share a rank (depends: T022, T023) (validation: cargo-clippy; cargo-test:knowledge_frequency_queue)
- [x] T026 [US3] Add the currency condition of data-model.md as one query in frequency_store.rs, used by queue reads (FR-017). Test target knowledge_frequency_currency.rs: the stored digest keeps the build current; a new digest, another active version or an old rule name makes it stale (AC-US3-003) (depends: T025) (validation: cargo-clippy; cargo-test:knowledge_frequency_currency)
- [x] T027 [US3] Extend knowledge_frequency_currency.rs with overlaps: an import waits while a build holds the lock; an activation committed during a build leaves that build stale; a build started for an old version never deletes the newer current build (FR-018, FM-007, FM-008) (depends: T026) (validation: cargo-test:knowledge_frequency_currency)
- [x] T028 [US3] Add the subcommands `frequency`, `rank` and `queue` of contracts/README.md to bin/knowledge_import.rs and composition/knowledge_import.rs. Unknown values print as `unknown`, failures exit non-zero, and `queue` exits 2 with the reason when no current build exists (FM-003) (depends: T026) (validation: cargo-fmt-check; cargo-clippy; cargo-test:knowledge_frequency_queue)

## Phase 5: User Story 4 – Know how complete the dictionary is (P2)

Checkpoint: AC-US4-001 and AC-US4-002 pass.

- [ ] T029 [US4] Add application/coverage.rs and infrastructure/coverage_store.rs computing every metric of data-model.md Coverage report as numerator and denominator over the active version and current build. Test target knowledge_coverage.rs compares each with a hand-counted data set that has gaps in each language (FR-019, AC-US4-001) (depends: T013, T026) (validation: cargo-clippy; cargo-test:knowledge_coverage)
- [ ] T030 [US4] Add the subcommand `coverage --top N[,N...]` to knowledge_import. The text shows each metric as numerator / denominator, derived Latin cells, unverified Serbian forms and the closing sentence of data-model.md, and stops when no current build exists (AC-US4-002) (depends: T028, T029) (validation: cargo-fmt-check; cargo-clippy; cargo-test:knowledge_coverage)

## Phase 6: User Story 5 – Usual meaning first (P3)

Checkpoint: AC-US5-001 passes.

- [ ] T031 [US5] Read meaning_ranks of a current build in lookup_store.rs and add prefix_rank to the order of meanings in application/lookup.rs for meanings of the shown English headword (FR-016). Test target knowledge_meaning_order.rs: prefix meanings first in rank order, a meaning of another headword unranked, completeness order unchanged (depends: T007, T026) (validation: cargo-clippy; cargo-test:knowledge_meaning_order; cargo-test:knowledge_lookup)
- [ ] T032 [US5] Extend knowledge_meaning_order.rs: words without a prefix, a tie at the top, words typed in Russian, a stale build and no build give results byte-equal to those without frequency data (AC-US5-001, FM-003, FM-008) (depends: T031) (validation: cargo-test:knowledge_meaning_order)

## Phase 7: Cross-story completion

- [ ] T033 List loaded frequency sources after the dictionary sources in application/data_sources.rs and lookup_store.rs in the existing response shape (FR-020). vocabulary_http.rs checks name, version, licence and notice, and an empty list of frequency sources changes nothing (depends: T021) (validation: cargo-clippy; cargo-test:vocabulary_http)
- [ ] T034 Update deploy/ansible/knowledge-import-runbook.md in Russian: where to get and check both files, `frequency`, `rank`, `queue`, `coverage`, new report counts, `rank` after each activation, first activation under rule 2 with the pinned file, and rollback with its provenance window (research R9). Production steps keep their separate owner approval (FR-021) (depends: T030) (validation: docker-compose-build-app)
- [ ] T035 Run the whole workspace test suite. It passes with no existing assertion weakened, and every test names the current rule versions. A failure outside the files of this feature's tasks stops the task with a report instead of a fix (depends: T003, T009, T017, T024, T027, T032, T033) (validation: cargo-workspace-test; cargo-fmt-check; cargo-clippy)
