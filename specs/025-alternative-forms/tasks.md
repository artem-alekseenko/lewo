---
description: "Task list for feature 025 translations through the full word"
---

# Tasks for Translations Through the Full Word

Sources: [spec.md](spec.md), [plan.md](plan.md). Commit messages use `(LEWO-025-Txxx)`. The crate `knowledge` is not a declarable test
package, so its behavior is tested in `lewo_tests`. No task uses AI, touches production or asks a person to judge translations.

## Phase 1: User Story 1 – A short form gives the translations of its full word (P1)

- [x] T001 [US1] Add backend/migrations/knowledge/6012_l0_alternative_of.sql with a nullable text column alternative_of on knowledge.l0_entry_senses, limited to 1 to 512 characters like base_form in 6006, and add 6012 to the expected version lists in migrate.rs, knowledge_migrations.rs and profile_migration_smoke.rs. Replay on an empty and on a filled database succeeds, and the previous image statements still pass (depends: none) (validation: cargo-clippy; cargo-test:knowledge_migrations; cargo-test:profile_migration_smoke; cargo-test:knowledge_previous_image; cargo-package-filter:api_runtime:reviewed_migrator)
- [x] T002 [US1] Decode alt_of and tags of a sense in wiktextract/model.rs and set a new field alternative_of of L0EntrySense in wiktextract/mapping.rs by the tag rule of FR-001; base_form stays unchanged. Rename the rule to wiktextract-mapping/4 in the code and in the test that asserts the constant (FR-003). knowledge_wiktextract_mapping.rs covers a clipping, an alternative spelling, each refused tag and a word that names itself (depends: T001) (validation: cargo-clippy; cargo-test:knowledge_wiktextract_mapping; cargo-test:knowledge_snapshot_import)
- [x] T003 [US1] Carry alternative_of through EntrySenseRow in import_snapshot.rs and wiktextract/snapshot.rs into the insert statement of l0_repository.rs. knowledge_snapshot_import.rs proves that an imported clipping stores its full word and an empty base_form; knowledge_frequency_queue.rs proves that setting alternative_of changes no unit or meaning rank (FR-002) (depends: T002) (validation: cargo-clippy; cargo-test:knowledge_snapshot_import; cargo-test:knowledge_frequency_queue)
- [x] T004 [US1] Add alternative_forms to the KnowledgeSource port in ports/source.rs with an empty default, returning for a language and lookup key the links as full word and gloss of the linking sense; implement it in wiktionary_source.rs for the active version, words named by most senses first, then by line in the file. knowledge_lookup.rs checks order and glosses for a form with two full words (FR-004) (depends: T003) (validation: cargo-clippy; cargo-test:knowledge_lookup)
- [x] T005 [US1] In application/lookup.rs try full words of the typed form after its base words when no native-language translation was found, at most three, and join the lists as FR-005 states: full word first, then the form's own meanings without link glosses, at most 20, outcome recomputed. A failed or slow read of links counts as no links (FM-001). knowledge_lookup.rs covers tarp with its verb kept, a full word without translation, two words naming each other and an unchanged result for a word with its own translation (AC-US1-001, 002, 004) (depends: T004) (validation: cargo-clippy; cargo-test:knowledge_lookup; cargo-test:knowledge_storage_first_reuse)
- [ ] T006 [US1] In application/lookup.rs try the full words of each base word when neither base words nor full words of the typed form gave a native-language translation; the joined list then holds the base word's own meanings after those of the full word. knowledge_lookup.rs covers tarps to tarp to tarpaulin (AC-US1-003), and the existing dogs and houndes cases pass unchanged (depends: T005) (validation: cargo-clippy; cargo-test:knowledge_lookup; cargo-test:vocabulary_http)

## Phase 2: User Story 2 – The page says which word a meaning belongs to (P1)

- [ ] T007 [US2] In LookupView.vue show the word of a meaning inside its radio label, with lang and dir of the lookup language, when the meanings belong to more than one word and this word is not the typed one; show the line above the list only when all meanings belong to one other word. Reword vocabulary.lookup.base_form in every locale of catalogs.ts so that it is true for inflections and short forms, and add the new text. Component tests cover a mixed result, a result of one other word and a result of the typed word (FR-006, AC-US2-001) (depends: none) (validation: web-typecheck; web-test-unit; web-build)

## Phase 3: Documentation

- [ ] T008 Add a section for mapping rule 4 to deploy/ansible/knowledge-import-runbook.md in Russian, after the section for rule 3: what the rule adds, that the pinned file is imported again under the label enwiktionary-2026-10-01-r4, activated and ranked, that concept keys and the queue do not change, and that lookup works as before until then (depends: T006) (validation: docker-compose-build-app)
