---
description: "Task list for feature 022 lexical frequency storage and activation checks"
---

# Tasks for Lexical Frequency Storage and Activation Checks

Sources: [spec.md](spec.md), [plan.md](plan.md). Commit messages use `(LEWO-022-Txxx)`. The crate `knowledge` is not a declarable test
package, so its behavior is tested in `lewo_tests`. No task uses AI, touches production or asks a person to judge translations.

## Phase 1: Foundation

- [x] T001 Add backend/migrations/knowledge/6011_queue_truncate.sql granting TRUNCATE on knowledge.queue_units to lewo_knowledge_import, and add 6011 to the version lists of the migration tests. knowledge_role_grants proves the import role can truncate queue_units and lewo_knowledge cannot (FR-001) (depends: none) (validation: cargo-test:knowledge_migrations; cargo-test:profile_migration_smoke; cargo-test:knowledge_role_grants)

## Phase 2: User Story 1 – Queue storage stays flat across builds (P1)

Checkpoint: AC-US1-001 and AC-US1-002 pass.

- [x] T002 [US1] Empty knowledge.queue_units with TRUNCATE in replace_build of infrastructure/frequency_store.rs, after the lock and the active version are taken and before units are written (FR-002). knowledge_frequency_queue.rs: with enough units to fill many pages, two builds of equal inputs leave pg_total_relation_size of queue_units within one page per relation of the first, and a failed build keeps every previous unit (AC-US1-001, AC-US1-002) (depends: T001) (validation: cargo-clippy; cargo-test:knowledge_frequency_queue; cargo-test:knowledge_frequency_currency)

## Phase 3: User Story 2 – Activation refuses missing privileges (P2)

- [x] T003 [US2] Check with has_table_privilege that the current role has MAINTAIN on knowledge.l0_entry_senses and knowledge.l0_translations in begin_activation of infrastructure/l0_repository.rs before ANALYZE, and stop with a named error otherwise (FR-003). knowledge_activation_statistics.rs: with MAINTAIN revoked from the import role, activation fails with that error and the version stays imported (AC-US2-001) (depends: none) (validation: cargo-clippy; cargo-test:knowledge_activation_statistics)

## Phase 4: User Story 3 – Labels survive duplicates (P2)

- [ ] T004 [US3] Merge the confirming labels of duplicate Serbian rows (same meaning, language and match key) into the kept row, after its script tags, in mapping.rs within a line and in the Serbian rows snapshot.rs holds across lines (FR-004). Tests: an unlabelled row followed by an `Ekavian` duplicate in one line and in two lines stores one row with the label and counts one duplicate (AC-US3-001) (depends: none) (validation: cargo-clippy; cargo-test:knowledge_wiktextract_mapping; cargo-test:knowledge_snapshot_import)

## Phase 5: Documentation

- [ ] T005 Update deploy/ansible/knowledge-import-runbook.md in Russian: activation stops with a named error without MAINTAIN, rank needs migration 6011, and queue and coverage wait while rank runs (FR-005). Production steps keep their separate owner approval (depends: T002, T003) (validation: docker-compose-build-app)
