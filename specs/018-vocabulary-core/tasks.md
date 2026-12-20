---
description: "Task list for feature 018 vocabulary core"
---

# Tasks for Vocabulary Core

Sources: [spec.md](spec.md), [plan.md](plan.md), [research.md](research.md),
[data-model.md](data-model.md), [contracts/README.md](contracts/README.md),
[adrs/0001](adrs/0001-dictionary-snapshot-import.md), docs/adr/0001–0004.
Commit messages use `(LEWO-018-Txxx)`. Rust implementation tasks are validated by format,
check and clippy. The paired test task runs the new `lewo_tests` target. New crates
`knowledge` and `learning` are not declarable test packages, so their behavior is tested
in `lewo_tests`.

## Phase 1: Setup

- [x] T001 Create crates backend/crates/knowledge and backend/crates/learning (Cargo.toml, src/lib.rs with domain, application, infrastructure and interface modules) and add both to backend/Cargo.toml members (ADR 0002). The workspace builds and both crates appear in `cargo metadata` (depends: none) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [x] T002 Extend backend/crates/lewo_tests/tests/architecture_module_boundaries.rs, architecture_schema_sql_boundaries.rs and architecture_composition_boundaries.rs inventories to knowledge and learning (FR-021). The tests fail if learning names a knowledge table or schema, and pass on the skeleton (depends: T001) (validation: cargo-test:architecture_module_boundaries; cargo-test:architecture_schema_sql_boundaries; cargo-test:architecture_composition_boundaries)
- [x] T003 Author the TypeSpec project specs/018-vocabulary-core/contracts (package.json, tspconfig.yaml, main.tsp, v1/*.tsp) per contracts/README.md. Commit generated/ and add the project to scripts/contracts/verify-generated.sh. Add backend/crates/lewo_tests/tests/vocabulary_contract_fixtures.rs that parses each generated schema. Record passed and output_ref of verify-generated.sh (FR-023) (depends: none) (validation: cargo-test:vocabulary_contract_fixtures)
- [x] T004 Add specs/018-vocabulary-core/contracts/fixtures/v1 with manifest.json per contracts/README.md Fixtures (valid, schema-invalid and application-invalid classes, including RTL he). Extend vocabulary_contract_fixtures.rs so each fixture validates exactly as its class says (FR-023) (depends: T003) (validation: cargo-test:vocabulary_contract_fixtures)

## Phase 2: Foundational knowledge and learning core

Checkpoint: migrations replay; domain, quota, combining and snapshot import pass their
tests against the fixture snapshot.

- [x] T005 Add backend/migrations/knowledge/6001_knowledge_sources.sql. It creates schema knowledge, source_declarations seeded with wiktionary-en-wiktextract (CC-BY-SA-4.0, store, dictionary, local), source_versions, l0_entry_senses and l0_translations per data-model.md. Add lewo_tests/tests/knowledge_migrations.rs replaying on an empty database and on one with 001/004 data (depends: T001) (validation: cargo-test:knowledge_migrations)
- [x] T006 Add backend/migrations/knowledge/6002_knowledge_base.sql with lexemes, concepts, senses and provenance_entries and their natural-key unique constraints per data-model.md (Lexeme, Concept, Sense, Provenance). Extend knowledge_migrations.rs to assert the uniqueness of the Lexeme identity tuple (DM-001, DM-005) (depends: T005) (validation: cargo-test:knowledge_migrations)
- [x] T007 Add backend/migrations/knowledge/6003_knowledge_operations.sql with lookup_records, source_quota_ledger, sense_references and inbox_processed_events per data-model.md. Extend knowledge_migrations.rs to confirm that no table has a user id column (DM-006) (depends: T006) (validation: cargo-test:knowledge_migrations)
- [x] T008 Add backend/migrations/knowledge/6004_knowledge_roles.sql with NOLOGIN roles lewo_knowledge (read L0, write L1/L2/quota/references) and lewo_knowledge_import (write L0 and source versions, revalidate L2), using per-table grants after 6001–6003 create the tables (feature ADR 0001; the account_policy 5002 pattern). Register the knowledge band in reviewed_migrator in backend/crates/api_runtime/src/composition/migrate.rs. Add lewo_tests/tests/knowledge_role_grants.rs proving that the runtime role cannot write L0 (depends: T007) (validation: cargo-test:knowledge_role_grants; cargo-package-filter:api_runtime:reviewed_migrator)
- [x] T009 Add backend/migrations/learning/7001_learning.sql (learning_units unique on owner and concept_id, unit_selections, vocabulary_operations, learning_audit_records, learning_outbox) and backend/migrations/learning/7002_learning_roles.sql with per-table grants. Register the learning band in reviewed_migrator in backend/crates/api_runtime/src/composition/migrate.rs. Add lewo_tests/tests/learning_migrations.rs covering replay and the absence of grants on schema knowledge (depends: T008) (validation: cargo-test:learning_migrations; cargo-package-filter:api_runtime:reviewed_migrator)
- [x] T010 Implement lexeme-normalization/1 in backend/crates/knowledge/src/domain/normalization.rs per research R4: NFC, trim, case folding for en, fr, it, pt, ru and sr, tashkeel and niqqud stripped from the key only, sr transliterated to Latin for the key. Input of 1–100 scalars with no controls (FR-001, DM-005) (depends: T001) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [x] T011 Add lewo_tests/tests/knowledge_normalization.rs with per-language fixtures: NFC/NFD pairs, case, Arabic and Hebrew marks, sr Cyrl/Latn, control characters, 100/101 scalars. Each pair yields an equal or distinct key as R4 states (depends: T010) (validation: cargo-test:knowledge_normalization)
- [x] T012 Add domain types in backend/crates/knowledge/src/domain/{language.rs,lexeme.rs,concept.rs,sense.rs,provenance.rs} per data-model.md: LanguageTag, SubjectType, the closed LexicalCategory list with other, Sense status candidate or withdrawn, and data-model.md Sense.gloss of at most 1,000 characters. Constructors reject a Sense without a Lexeme or a Concept (DM-001, DM-007) (depends: T010) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [x] T013 Add lewo_tests/tests/knowledge_domain.rs covering DM-001 (one Lexeme and Concept per Sense, one Sense per Lexeme and Concept) and DM-007 (a record without provenance is withdrawn) with property cases (depends: T012) (validation: cargo-test:knowledge_domain)
- [x] T014 Implement LearningUnit in backend/crates/learning/src/domain/{learning_unit.rs,operation.rs} per data-model.md (LearningUnit.selections, UnitStatus, VocabularyOperation.expires_at). Status is derived Ready or Draft, there is at most one Sense per language, and transitions take a server timestamp (DM-002, DM-003, DM-004, DM-009) (depends: T001) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [x] T015 Add lewo_tests/tests/learning_domain.rs property tests for sets of 2–7 languages. Ready holds exactly when every language of the set version has a selection, and a selection for a language outside the set is rejected (AC-US4-001, DM-002, DM-003) (depends: T014) (validation: cargo-test:learning_domain)
- [x] T016 Add the KnowledgeSource port, SourceDeclaration and QuotaPolicy in backend/crates/knowledge/src/application/ports/source.rs, and the registry parsed from LEWO_KNOWLEDGE_SOURCES in application/registry.rs (ADR 0003 section 1). A machine_learned or transient source is refused at registry build. The default list is wiktionary-en-wiktextract (FR-011) (depends: T012) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [x] T017 Implement the quota ledger in backend/crates/knowledge/src/infrastructure/quota_ledger.rs per research R7. Reservation is one conditional update within floor(limit*margin), with data-model.md QuotaPolicy.margin defaulting to 0.9. Settle moves the reservation to used. A quota error sets exhausted_until to the period end. Periods use database now() (FR-011, FM-009) (depends: T008, T016) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [x] T018 Add lewo_tests/tests/knowledge_quota_guard.rs. 50 concurrent reservations against quota 10 never exceed the margin. A 429 marks the source exhausted until the period resets. A source without a quota skips the ledger (SC-005, FM-009) (depends: T017) (validation: cargo-test:knowledge_quota_guard)
- [x] T019 Implement knowledge-combining/1 in backend/crates/knowledge/src/application/combine.rs per ADR 0003 section 4. It matches by source sense key, then by category plus an equal normalized translation, then by back-translation. Equal translations are stored once with a support count. Conflicts stay separate (DM-008) (depends: T016) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [x] T020 Add lewo_tests/tests/knowledge_combining.rs with two in-test sources: agreeing results give support count 2, partial results merge languages, conflicting results stay separate, and repeated runs give identical output (DM-008) (depends: T019) (validation: cargo-test:knowledge_combining)
- [x] T021 Implement the Wiktextract line model and wiktextract-mapping/1 in backend/crates/knowledge/src/infrastructure/wiktextract/{model.rs,mapping.rs} per research R2 and R3. A line maps to filtered L0 rows with catalogue tags. An ambiguous untagged translation is dropped and counted. An unknown code or tag pair is counted and never guessed (FR-017) (depends: T012) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [x] T022 Add fixtures backend/crates/lewo_tests/fixtures/wiktextract/{v1.jsonl.gz,v1.sha256,v2.jsonl.gz,v2.sha256}. They cover every catalogue tag, dog, собака and a word without he in v1. v2 adds he, changes one gloss and removes one entry. Add knowledge_wiktextract_mapping.rs asserting the expected rows and counts (FR-017) (depends: T021) (validation: cargo-test:knowledge_wiktextract_mapping)
- [x] T023 Add flate2 with the miniz_oxide backend to the workspace and backend/deny.toml (feature ADR 0001). Implement backend/crates/knowledge/src/infrastructure/wiktextract/reader.rs as a streaming gzip JSON-lines reader that computes SHA-256 over compressed bytes and rejects lines over 1 MiB. Run cargo deny check and report its result (depends: T021) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [x] T024 Implement import_snapshot in backend/crates/knowledge/src/application/import_snapshot.rs and infrastructure/l0_repository.rs. It loads batches of 10,000 into a new source version with status imported, returns per-language counts and writes an audit record. A digest mismatch or malformed line leaves no visible version (FR-015, FR-025, FM-011) (depends: T008, T022, T023) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T025 Add backend/crates/api_runtime/src/bin/knowledge_import.rs and composition/knowledge_import.rs. The `import --file --sha256 --version-label` subcommand loads only LEWO_DATABASE_KNOWLEDGE_IMPORT_URL, starts no HTTP server and exits non-zero on failure (feature ADR 0001) (depends: T024) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T026 Implement activate_version in backend/crates/knowledge/src/application/activate_version.rs and add the `activate --version-label` subcommand to knowledge_import.rs. One transaction makes the version active and the previous one superseded with delete_after = now() + 5 days, and an audit record is written (FR-016, FR-025) (depends: T025) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T027 Add lewo_tests/tests/knowledge_snapshot_import.rs. Import and activation of fixture v1 succeed. A wrong digest and a corrupt line abort the import, and the active version and L2 stay byte-identical (AC-US5-002, FM-011) (depends: T026) (validation: cargo-test:knowledge_snapshot_import)
- [ ] T028 Implement the wiktionary-en-wiktextract KnowledgeSource in backend/crates/knowledge/src/infrastructure/wiktionary_source.rs. It reads the active L0 version by lookup key and by the reverse translation index, returns the requested languages only and makes no network call. With no active version it returns source_unavailable (FR-017, FR-018, FM-008) (depends: T016, T026) (validation: cargo-fmt-check; cargo-check; cargo-clippy)

## Phase 3: User Story 1 – Look up a word and add one meaning (P1)

Checkpoint: AC-US1-001..003 pass through the HTTP contract and the web screen on fixture v1
(MVP).

- [ ] T029 [US1] Implement the L2 repository in backend/crates/knowledge/src/infrastructure/knowledge_repository.rs. Natural-key upserts of Lexeme, Concept and Sense with provenance per source version, plus reads by lookup key and by concept. No user id is written (FR-012, FR-013, DM-006) (depends: T007, T012) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T030 [US1] Implement lookup in backend/crates/knowledge/src/application/lookup.rs per ADR 0003 section 3 and research R6. Steps: L2 first; then registry sources for missing languages, each under the quota guard with a 2 s timeout; then combine, upsert, write the L1 record under an advisory lock and reread. The result has ≤ 20 meanings, a native-language cue, preselection by support then source order, and missing languages (FR-002, FR-003, FR-004, FM-010, FM-013) (depends: T017, T019, T028, T029) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T031 [US1] Add lewo_tests/tests/knowledge_lookup.rs on fixture v1. English dog with set ru, en, fr yields the animal meaning with cue собака. Russian собака reaches the same Concept. Every SenseView carries an attribution entry URL and CC-BY-SA-4.0. Unknown forms give not_found (AC-US1-001, AC-US1-003) (depends: T027, T030) (validation: cargo-test:knowledge_lookup)
- [ ] T032 [US1] Add resolve_selection and senses_for_concept to the knowledge public interface in backend/crates/knowledge/src/interface/mod.rs. A sense of another concept or a withdrawn sense is reported as knowledge_changed (FR-004, FM-003) (depends: T030) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T033 [US1] Implement save_entry in backend/crates/learning/src/application/save_entry.rs with infrastructure repositories. It reads the LanguageSet version through the language_profile port and checks selections through T032. A replay returns the original result, a different payload gives operation_conflict, and a stale set gives language_set_changed. It returns no_translations, enforces the 10,000 limit, returns the existing unit for a duplicate concept and writes an audit record (FR-004..FR-006, FR-010, FR-025) (depends: T009, T014, T032) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T034 [US1] Emit LearningUnitCreatedV1 with sense ids into learning_outbox in the same transaction as save_entry, in backend/crates/learning/src/application/outbox.rs (research R8, FR-021) (depends: T033) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T035 [US1] Add lewo_tests/tests/learning_save_entry.rs. 100 retries of one operation id give one unit. A changed payload gives a conflict. language_set_changed, knowledge_changed, no_translations and the limit at 10,001 are rejected and store nothing. Saving the same concept again returns the existing unit. One outbox event exists per created unit (AC-US1-002, FM-002..FM-006) (depends: T034) (validation: cargo-test:learning_save_entry)
- [ ] T036 [US1] Add backend/crates/api_runtime/src/http/routes/vocabulary.rs with lookupVocabulary and createVocabularyEntry, mount it in router.rs only when LEWO_VOCABULARY_ENABLED (config/settings.rs, default false), apply CL-002 read and mutation limits and JSON Schema request validation, and map codes in error_map.rs (FR-001, R9) (depends: T004, T030, T033) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T037 [US1] Add lewo_tests/tests/vocabulary_http.rs. With the flag off, both routes return 404. An incomplete onboarding is refused. Lookup and create responses validate against the generated schemas, including the attribution fields. The 61st lookup in a minute returns rate_limited with retry-after (US1 scenario 5, AC-US1-003, FM-005) (depends: T036) (validation: cargo-test:vocabulary_http)
- [ ] T038 [US1] Add the spec Observability metrics (vocabulary_requests_total, vocabulary_request_duration_seconds, knowledge_lookup_total, knowledge_source_calls_total, knowledge_quota_used_ratio) and request logs without typed text in backend/crates/api_runtime/src/observability/signals.rs. Add alert thresholds to observability/alert_thresholds.rs: quota ratio at or above 0.9 for a whole period, and no active source version. Extend observability_metric_label_prohibition.rs to the new names (depends: T036) (validation: cargo-test:observability_metric_label_prohibition)
- [ ] T039 [P] [US1] Add web/src/features/vocabulary/{domain,infrastructure}/ with a vocabulary API client using generated contract types and ajv validation through web/src/shared/contracts (schemaIds.ts, loadSchemas.ts). A test in web/tests/contract checks that an invalid response is rejected (depends: T004) (validation: web-typecheck; web-test-unit)
- [ ] T040 [US1] Add vocabulary UI strings for all existing locales in web/src/shared/i18n: lookup, meanings, missing languages, attribution, errors and About the data. The locale completeness test passes (depends: T039) (validation: web-typecheck; web-test-unit)
- [ ] T041 [US1] Add web/src/features/vocabulary/interface/LookupView.vue. It has a language choice from the set, a form input with lang and dir, a meaning radio group with the native cue and an English gloss line marked lang=en, a per-language translation select with the preselected value, and attribution links next to dictionary text (FR-024, Clarifications) (depends: T040) (validation: web-typecheck; web-test-unit)
- [ ] T042 [US1] Add web/src/features/vocabulary/application/save_entry.ts. It creates a client operation id, extends the existing offline queue for save with replay in creation order, and on language_set_changed or knowledge_changed returns to lookup with a notice (spec Offline Behavior, FM-001..FM-003) (depends: T039) (validation: web-typecheck; web-test-unit)
- [ ] T043 [US1] Wire the vocabulary view into web/src/App.vue after completed onboarding, shown only when the vocabulary API is available (research R9, R10). Onboarding still renders first for incomplete users (depends: T041, T042) (validation: web-typecheck; web-test-unit; web-build)
- [ ] T044 [US1] Add web/tests/e2e/vocabulary_lookup.spec.ts and web/tests/accessibility/vocabulary_a11y.test.ts. The flow looks up dog, keeps the preselected translations and saves a Ready entry, using only the keyboard. RTL he renders with dir=rtl. axe reports no violations (AC-US1-001, SC-001 proxy) (depends: T043) (validation: web-browser; web-test-unit)

## Phase 4: User Story 2 – Reuse shared knowledge (P1)

Checkpoint: AC-US2-001..002 pass with a counting test source.

- [ ] T045 [US2] Add lewo_tests/tests/knowledge_storage_first_reuse.rs with a counting in-test source. For 50 forms × 3 sets, source calls equal the distinct missing pairs. A repeated not-found within 60 days makes no call. 100 parallel identical lookups give one stored result with identical ids (AC-US2-001, AC-US2-002) (depends: T031) (validation: cargo-test:knowledge_storage_first_reuse)

## Phase 5: User Story 4 – Incomplete translations (P2)

Checkpoint: AC-US4-001 holds, and the Draft entry completes after fixture v2 is activated.

- [ ] T046 [US4] Add fill_missing(ConceptId, languages) to the knowledge interface, reusing the lookup engine for a known concept, in backend/crates/knowledge/src/application/fill_missing.rs. It stores newly found senses with provenance (FR-019) (depends: T030) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T047 [US4] Implement confirm_sense in backend/crates/learning/src/application/confirm_sense.rs. It is idempotent by operation id, accepts only a missing language and a sense of the unit's concept, returns language_not_missing or knowledge_changed otherwise, writes an audit record and derives Ready when complete (FR-019, DM-009) (depends: T033, T046) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T048 [US4] Add confirmVocabularySense and getVocabularyEntry with availableForMissing to backend/crates/api_runtime/src/http/routes/vocabulary.rs per contracts/README.md (depends: T036, T047) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T049 [US4] Add lewo_tests/tests/learning_draft_completion.rs. With set en, ru, he on fixture v1 the save is Draft with he missing. After v2 is activated, detail offers the he sense and confirm makes the entry Ready (AC-US4-001, US4 scenarios 1–3) (depends: T027, T048) (validation: cargo-test:learning_draft_completion)
- [ ] T050 [US4] Show Draft status, missing languages, the confirm action and a notice for a withdrawn selected sense in web/src/features/vocabulary/interface/EntryDetail.vue. Confirm is queued offline with an operation id. A web unit test covers Draft to Ready (FR-019, FR-024) (depends: T043, T048) (validation: web-typecheck; web-test-unit)

## Phase 6: User Story 3 – See and manage my vocabulary (P2)

Checkpoint: AC-US3-001..002 and SC-004 pass, and export and deletion include learning.

- [ ] T051 [US3] Implement list_entries (newest first, cursor, ≤ 50), get_entry and delete_entry in backend/crates/learning/src/application/{list_entries.rs,delete_entry.rs}. Another owner's id gives not_found. Delete is idempotent, writes an audit record and emits LearningUnitDeletedV1 (FR-007..FR-009, FR-025) (depends: T034) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T052 [US3] Add listVocabularyEntries and deleteVocabularyEntry (Lewo-Operation-Id header) to backend/crates/api_runtime/src/http/routes/vocabulary.rs per contracts/README.md (depends: T048, T051) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T053 [US3] Add learning export and deletion contributions in backend/crates/learning/src/interface/{export.rs,deletion.rs}, following the language_profile interface/deletion.rs and interface/export.rs pattern. Orchestration stays out of scope (spec Scope). Deletion removes units, selections and operations, unlinks audit records and emits deleted events (FR-022) (depends: T051) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T054 [US3] Deliver learning outbox events to knowledge.sense_references through a worker in backend/crates/api_runtime/src/workers/learning_outbox_worker.rs and backend/crates/knowledge/src/application/references.rs. Delivery is idempotent per event id and unit id (research R8) (depends: T007, T051) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T055 [US3] Add lewo_tests/tests/learning_entries_rights.rs. 120 entries page once each newest first with 10 inserted mid-way. There is no cross-owner access. Delete and deletion contributions leave 0 learning rows for the user and an unchanged knowledge digest. Export contains 120 entries. References follow events (AC-US3-001, AC-US3-002, SC-004) (depends: T052, T053, T054) (validation: cargo-test:learning_entries_rights)
- [ ] T056 [US3] Add web/src/features/vocabulary/interface/VocabularyList.vue with newest-first paging and per-entry delete with keyboard-reachable confirmation, queued offline. A web unit test covers paging and delete (FR-024, spec Accessibility) (depends: T050, T052) (validation: web-typecheck; web-test-unit)
- [ ] T057 [US3] Add web/tests/e2e/vocabulary_list.spec.ts. Two saved words list newest first. Deleting one removes it after reload. Another seeded user's entries never appear (AC-US3-001) (depends: T056) (validation: web-browser)

## Phase 7: User Story 5 – Operate the dictionary source (P2)

Checkpoint: AC-US5-001 passes and retention deadlines hold under a controlled clock.

- [ ] T058 [US5] Implement revalidation in backend/crates/knowledge/src/application/revalidate.rs, run by activate_version as a resumable job. An unchanged record gets the new version and a changed one new provenance. A record without provenance becomes withdrawn, an unreferenced withdrawn record is deleted, and lookups switch only after commit (ADR 0003 section 8, FR-016, FM-012) (depends: T026, T054) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T059 [US5] Add knowledge retention to the existing backend/crates/api_runtime/src/workers/retention_worker.rs through backend/crates/knowledge/src/application/retention.rs. It deletes L1 records older than 60 days and L0 rows of versions past delete_after, and logs counts (FR-014, FR-016) (depends: T026) (validation: cargo-fmt-check; cargo-check; cargo-clippy)
- [ ] T060 [US5] Add lewo_tests/tests/knowledge_revalidation_retention.rs. v1 then v2 gives the expected unchanged, updated, withdrawn and new outcomes, and a withdrawn sense referenced by a unit is kept. A resumed interrupted activation never serves mixed versions. Under a controlled clock, L1 rows at 59 and 61 days and L0 at 4 and 6 days are removed exactly after the deadline (AC-US5-001, FM-012) (depends: T058, T059) (validation: cargo-test:knowledge_revalidation_retention)
- [ ] T061 [US5] Document the operator procedure in deploy/ansible/knowledge-import-runbook.md and add LEWO_DATABASE_KNOWLEDGE_IMPORT_URL and LEWO_VOCABULARY_ENABLED=false to deploy/compose.yaml. The runbook covers downloading and pinning the digest, import, report review, activation, enabling the flag, and the rule that production steps need separate owner approval (spec Migration Requirements) (depends: T026) (validation: docker-compose-build-app)

## Phase 8: User Story 6 – Know where the data comes from (P3)

Checkpoint: AC-US6-001 passes on HTTP and web.

- [ ] T062 [US6] Add data_sources to the knowledge interface and the listDataSources route in backend/crates/api_runtime/src/http/routes/vocabulary.rs. It returns enabled sources with active version label, activation time, licence and change notice. Extend vocabulary_http.rs to compare the response with the registry (FR-020, AC-US6-001) (depends: T036) (validation: cargo-test:vocabulary_http)
- [ ] T063 [US6] Add web/src/features/vocabulary/interface/AboutData.vue, reachable from the vocabulary view, listing each source name, version date, licence link and change notice. A web unit test checks the list against a fixture response (FR-020, AC-US6-001) (depends: T043, T062) (validation: web-typecheck; web-test-unit)

## Phase 9: Cross-story release validation

- [ ] T064 Update specs/004-registration-account-policy/drafts/privacy-notice.md and terms-of-service.md. Add dictionary lookups and the 60-day lookup record without a user link. State that dictionary text is CC BY-SA 4.0 from Wiktionary, that users may reuse it under that licence, and that no AI processes lookups (ADR 0004 licence obligations 3–4, ADR 0003 section 9). The existing draft-document tests in web/tests/account/isolated_draft_documents.test.ts still pass (depends: T045) (validation: web-test-unit; web-build)
- [ ] T065 Add deploy/k6/vocabulary_capacity.js and a run mode in deploy/scripts/run-k6.sh for SC-002: 25 users, 5 minutes, half the lookups repeating stored words, p95 under 500 ms for lookup and save, errors under 0.5%. Record the isolated-stand result in specs/018-vocabulary-core/evidence/load.md (depends: T044, T057) (validation: docker-compose-build-app)
- [ ] T066 Measure the pinned raw-wiktextract-data.jsonl.gz on the isolated stand: import duration, peak memory, L0 rows and bytes per language, dropped-row counts and the SC-003 coverage for the 1,000 most frequent English words with en, ru, fr. Record the results in specs/018-vocabulary-core/evidence/l0-measurement.md. Stop for an owner decision if the import exceeds 60 minutes or 3 GiB, or if SC-003 coverage is below 90% (research R5, SC-003) (depends: T060) (validation: docker-compose-build-app)
- [ ] T067 Run the full regression for release: workspace tests, contract drift, web build and browser tests, and the quickstart filters. Record the pass or fail of each gate against the spec Test Strategy in specs/018-vocabulary-core/evidence/release-check.md (depends: T061, T063, T064, T065, T066) (validation: cargo-workspace-test; web-build; web-browser; quickstart-run)

## Dependencies and incremental delivery

- **Setup.** T001 starts the work. Contracts T003→T004 can run in parallel with T001–T002.
- **Foundational.** Migrations run in order T005→T008. The domain tasks (T010–T015) and
  the mechanism tasks (T016–T020) follow. The snapshot import is T021→T028.
- **MVP = US1** (T029–T044). It needs the fixture snapshot from T027 and the contract
  from T004.
- **Later stories.**
  - US2 (T045) only verifies the storage-first behavior built in T030.
  - US4 needs the US1 save path.
  - US3 needs the save and outbox.
  - US5 revalidation needs references from T054.
  - US6 needs the routes.
- **Final phase.** T064–T067 run after the stories. T066 needs network access on the
  isolated stand and a 2.9 GB download. If the executor cannot reach the stand, it stops
  and reports instead of guessing.
- **Parallel work.** T039 can run beside the backend US1 tasks. The other tasks share
  vocabulary.rs, router or migration ordering and are serialized.
- **T066 network risk.** If the stand has no network, T066 stops, and the owner's agent
  runs the measurement manually.
- **Validation gaps.**
  - Contract drift has no ordinary identity. T003 records the passed status and
    output_ref of verify-generated.sh.
  - cargo deny has no identity. T023 reports its result.
  - The k6 test and the pinned-file measurement have no identity. T065 and T066 record
    evidence files and declare an image build as their ordinary check.
