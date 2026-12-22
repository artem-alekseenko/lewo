---
description: "Task list for feature 021 lexical frequency follow-up fixes"
---

# Tasks for Lexical Frequency Follow-up Fixes

Sources: [spec.md](spec.md), [plan.md](plan.md), [research.md](research.md), [data-model.md](data-model.md),
[adrs/0001](adrs/0001-lookup-completeness.md). Commit messages use `(LEWO-021-Txxx)`. The crate `knowledge` is not a declarable test
package, so its behavior is tested in `lewo_tests`. No task uses AI, touches production or asks a person to judge translations.

## Phase 1: Foundation

- [x] T001 Add backend/migrations/knowledge/6010_l0_maintain.sql granting MAINTAIN on knowledge.l0_entry_senses and knowledge.l0_translations to lewo_knowledge_import, and add 6010 to the version lists of the migration tests. knowledge_role_grants proves the import role can ANALYZE both tables and lewo_knowledge cannot (FR-004) (depends: none) (validation: cargo-test:knowledge_migrations; cargo-test:profile_migration_smoke; cargo-test:knowledge_role_grants)

## Phase 2: User Story 1 – Operator runs activation and coverage without stalls (P1)

Checkpoint: AC-US1-001 and AC-US1-002 pass.

- [x] T002 [US1] Run ANALYZE on knowledge.l0_entry_senses and knowledge.l0_translations in begin_activation of infrastructure/l0_repository.rs, after the version is found and before revalidation (FR-005). New test target knowledge_activation_statistics.rs: after import and activate as the import role, pg_stat_user_tables shows a last_analyze later than the import for both tables; an unknown label analyses nothing (AC-US1-001) (depends: T001) (validation: cargo-clippy; cargo-test:knowledge_activation_statistics; cargo-test:knowledge_revalidation_retention)
- [x] T003 [US1] Compare the unit key in the collation of the L0 column in UNITS_SQL of infrastructure/coverage_store.rs (FR-006, research R2). Extend knowledge_coverage.rs: with enable_seqscan off for the test database, a coverage run increases idx_scan of l0_entry_senses_lookup_idx, and the existing fixture prints the same report (AC-US1-002) (depends: none) (validation: cargo-clippy; cargo-test:knowledge_coverage)

## Phase 3: User Story 2 – Serbian rules apply to the whole meaning (P1)

Checkpoint: AC-US2-001 and AC-US2-002 pass.

- [ ] T004 [US2] Hold the Serbian rows of all lines in infrastructure/wiktextract/snapshot.rs and drop ekavian pairs per meaning over the whole snapshot with the existing pair rule of mapping.rs, before derived Latin rows are made (FR-001, research R4). Tests: `mlijeko` and `mleko` of one meaning in two lines drop `mlijeko` with sr_ekavian_pair 1; a dropped form gets no derived row; pairs within one line count as before (AC-US2-001) (depends: none) (validation: cargo-clippy; cargo-test:knowledge_wiktextract_mapping; cargo-test:knowledge_snapshot_import)
- [ ] T005 [US2] Keep the labels `Ekavian`, `Serbia` and `Serbian` after the script tags in variant_tags of Serbian rows in resolve_language of mapping.rs, and rename the rule to `wiktextract-mapping/3` there and in knowledge_wiktextract_mapping.rs and knowledge_snapshot_import.rs (FR-002, FR-003). Tests: each label is stored, concept keys equal those without labels, and the coverage fixture no longer counts a labelled form as unverified (depends: T004) (validation: cargo-clippy; cargo-test:knowledge_wiktextract_mapping; cargo-test:knowledge_snapshot_import; cargo-test:knowledge_coverage)
- [ ] T006 [US2] Rename `wiktextract-mapping/2` to `wiktextract-mapping/3` in lewo_tests/tests knowledge_domain.rs, knowledge_previous_image.rs, vocabulary_http.rs and learning_entries_rights.rs. No assertion changes beyond the rule name (depends: T005) (validation: cargo-test:knowledge_domain; cargo-test:knowledge_previous_image; cargo-test:vocabulary_http; cargo-test:learning_entries_rights)
- [ ] T007 [US2] Extend lewo_tests/tests/knowledge_serbian_import.rs: a meaning in two lines with an ijekavian and an ekavian form imports and activates with the ijekavian sense withdrawn and counted, labelled rows keep their labels, and concept keys of kept rows equal those of an import under rule 2 (AC-US2-001, AC-US2-002, DM-001, DM-002) (depends: T005) (validation: cargo-test:knowledge_serbian_import)

## Phase 4: User Story 3 – Search returns every meaning of the typed word (P2)

Checkpoint: AC-US3-001 and AC-US3-002 pass.

- [ ] T008 [US3] In lookup_form of application/lookup.rs, trust stored meanings only when answered_sources reports L1 records for every requested language of each enabled source supporting the typed language, and otherwise ask those sources for the languages without a record (FR-007, ADR 0001). knowledge_storage_first_reuse.rs: a key with one stored meaning covering all languages and a second meaning only in L0 returns both on the first lookup and calls no source on the second (AC-US3-001, AC-US3-002) (depends: none) (validation: cargo-clippy; cargo-test:knowledge_storage_first_reuse; cargo-test:knowledge_lookup)
- [ ] T009 [US3] Extend knowledge_storage_first_reuse.rs: a refused or failed source call returns the stored meanings and writes no L1 record; an expired L1 record and a newly activated version each cause exactly one more source call (spec Edge Cases, FM-002) (depends: T008) (validation: cargo-test:knowledge_storage_first_reuse)
- [ ] T010 [US3] Update existing lewo_tests assertions that expected no source call for a key whose stored meanings covered all languages but which had no L1 record, in knowledge_lookup.rs, knowledge_meaning_order.rs, knowledge_identity_preservation.rs and vocabulary_http.rs. Each changed assertion names feature 021 ADR 0001; no other assertion changes (depends: T009) (validation: cargo-test:knowledge_lookup; cargo-test:knowledge_meaning_order; cargo-test:knowledge_identity_preservation; cargo-test:vocabulary_http)

## Phase 5: Documentation

- [ ] T011 Update deploy/ansible/knowledge-import-runbook.md in Russian: activation analyses the L0 tables itself, the rule is `wiktextract-mapping/3`, and the rollback section starts the previous image's app without its migrate one-shot, because that migrate refuses migrations 6008 to 6010 (FR-008, research R6). Production steps keep their separate owner approval (depends: T002, T005) (validation: docker-compose-build-app)
