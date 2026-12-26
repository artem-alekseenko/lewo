---
description: "Task list for feature 032 baseline gap fixes"
---

# Tasks for Three Fixes after the Current State Baseline

Sources: [spec.md](spec.md), [plan.md](plan.md). Commit messages use `(LEWO-032-Txxx)`. One task runs at a time. No task uses AI, a real
database, the test stand or `lewo.app`.

`cargo-clippy` only compiles the tests inside the crates `learning` and `knowledge`. A task that says "run the unit tests of the crate" means
`cargo test --locked --manifest-path backend/Cargo.toml -p <crate> --lib`; the executor runs it and states the result in its report.
Files under `specs/031-current-state-baseline/coverage` name tests as evidence: a test named there keeps its name.

## Phase 1: User Story 1 – A confirmed meaning stays (P1)

Goal and checkpoint: AC-US1-001 and AC-US1-002.

- [x] T001 [US1] Let knowledge add the reference of a meaning confirmed later: a third unit change in backend/crates/knowledge/src/application/references.rs and its storage in infrastructure/reference_store.rs. Consuming it adds one reference of the unit to that sense, also after repeated delivery and also when the created event comes later. A database test in lewo_tests/tests/knowledge_revalidation_retention.rs shows this and that a following deleted change leaves no reference of the unit. Run the unit tests of the crate knowledge; all pass (FR-002) (depends: none) (validation: cargo-clippy; cargo-test:knowledge_revalidation_retention)
- [x] T002 [US1] Let the outbox carry LearningUnitSenseConfirmedV1: the event and its LearningUnitEvent variant in backend/crates/learning/src/application/outbox.rs, decoding and the claim order of FR-003 in infrastructure/outbox_store.rs, its type in the check learning_outbox_event_type_chk of backend/migrations/learning/7001_learning.sql and the mapping to the change of T001 in backend/crates/api_runtime/src/workers/learning_outbox_worker.rs. Tests that insert the event into the outbox show that it is delivered to knowledge and that a deleted event of the unit waits for it. In lewo_tests/tests/initial_schema.rs only this check joins ALLOWED_DIFFERENCES, with a comment. Run the unit tests of the crate learning; all pass (FR-003, AC-US1-002) (depends: T001) (validation: cargo-clippy; cargo-test:learning_entries_rights; cargo-test:learning_migrations; cargo-test:initial_schema; cargo-test:architecture_schema_sql_boundaries; cargo-test:vocabulary_http)
- [x] T003 [US1] Append LearningUnitSenseConfirmedV1 in the transaction of a confirm that adds a selection: a port method in backend/crates/learning/src/application/ports.rs, its SQL in infrastructure/unit_store.rs, the call in application/confirm_sense.rs and the test fakes of the port. Tests show that an accepted confirm stores one event with only the confirmed sense, and that a repeated and a refused confirm store none. A test in lewo_tests/tests/learning_draft_completion.rs confirms a meaning, delivers the event, activates two versions that no longer hold this meaning and still loads the entry with it. Run the unit tests of the crate learning; all pass (FR-001, AC-US1-001) (depends: T002) (validation: cargo-clippy; cargo-test:learning_draft_completion; cargo-test:learning_save_entry; cargo-test:learning_entries_rights; cargo-test:vocabulary_http)

## Phase 2: User Story 2 – Sign-out leaves no vocabulary operation behind (P1)

Goal and checkpoint: AC-US2-001 to AC-US2-003.

- [x] T004 [US2] In web/src/features/vocabulary/application/save_entry.ts give the queue storage one atomic operation that deletes every record except that of a given account, or every record when none is given; it replaces the unused delete and purge. web/src/features/vocabulary/interface/VocabularyGate.vue calls it with its account before it creates the save service, and a failure does not stop the vocabulary from opening. A replay that ends after its record was deleted does not write a record again. Tests in vocabulary_save_entry.test.ts and vocabulary_account_session.test.ts cover the kept and deleted accounts, the late replay and a storage failure (FR-005, AC-US2-002, AC-US2-003) (depends: none) (validation: web-typecheck; web-test-unit)
- [ ] T005 [US2] Let web/src/features/account/AccountGate.vue emit one event when a signed-in person asks to sign out, and let web/src/App.vue answer it by deleting every vocabulary queue through a function of the vocabulary feature. The two features do not import each other. Tests show that sign-out empties the storage also when the vocabulary was never shown, that a failed deletion does not stop or delay the sign-out, and that a session lost for another reason emits nothing (FR-004, AC-US2-001, AC-US2-003) (depends: T004) (validation: web-typecheck; web-test-unit; web-browser)

## Phase 3: User Story 3 – The browser enforces a content policy (P2)

Goal and checkpoint: AC-US3-001; AC-US3-002 is the acceptance step of [plan.md](plan.md).

- [ ] T006 [US3] Add a Vite plugin in web/contract-validators-plugin.ts, used in web/vite.config.ts and included in web/tsconfig.json, that offers the virtual module virtual:contract-validators with one ready check per schema of web/src/shared/contracts/schemaIds.ts, written by ajv/dist/standalone with the ajv options of createContractAjv and createVocabularyContractAjv. Registration and options move from loadSchemas.ts to a module without import.meta.glob that plugin and loadSchemas.ts share. The generated code imports its helpers and holds no require call. A test runs every contract fixture of these schemas through both the ready check and the ajv instance and gets the same verdict and issues (FR-006) (depends: none) (validation: web-typecheck; web-test-unit; web-build)
- [ ] T007 [US3] Use the ready checks of virtual:contract-validators in web/src/shared/contracts/validate.ts and web/src/features/vocabulary/infrastructure/vocabulary_validate.ts in place of the ajv instances. No file under web/src that the entry reaches imports loadSchemas.ts, ajv or ajv-formats, except as a type. A test builds the client in memory and finds neither new Function nor eval in its JavaScript. The signatures and results of the parse functions do not change (FR-006, SC-001) (depends: T006) (validation: web-typecheck; web-test-unit; web-build; web-browser)
- [ ] T008 [US3] Let StaticAssetService in backend/crates/api_runtime/src/http/static_assets.rs take the policy text and set it as Content-Security-Policy on every delivered file, and build the text of FR-007 from the configured Firebase project in backend/crates/api_runtime/src/composition/guided_application.rs. A project identifier that is no valid host label stops the start with a named error. Tests in lewo_tests/tests/runtime_building_blocks.rs compare the whole header for the page, a script and sw.js, for GET and HEAD, and a test of the composition compares the text with the table of FR-007 (FR-007, AC-US3-001) (depends: T007) (validation: cargo-clippy; cargo-test:runtime_building_blocks; cargo-package-filter:api_runtime:static_assets; cargo-package-filter:api_runtime:guided_application)

## Phase 4: Present rules

- [ ] T009 State the new behaviour in docs/specification: LRN-019 and KNO-021 for the confirmed event, LRN-023 for the deleted queues, and WEB-011 with a new rule WEB-021 for the policy and the ready checks. Remove the two matching items, the vocabulary queue and the content policy, from Not built in docs/specification/README.md, and the references to D-005, D-012 and D-013 from these rules. No other rule changes its number (FR-008) (depends: T003, T005, T008) (validation: cargo-test:specification_coverage)
