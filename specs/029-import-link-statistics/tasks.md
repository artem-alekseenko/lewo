# Tasks for Planner Statistics for the Link Checks of an Import

Implemented directly by the coordinating agent with the owner's approval of 2026-12-25.

## Phase 1: Fix

- [x] T001 In import_snapshot.rs and l0_repository.rs refresh the planner statistics of both L0 tables once before the first check of held rows, and refuse the import with a named error when the role lacks MAINTAIN. Tests in knowledge_activation_statistics.rs show that both tables are analysed and that a refused import leaves no version (FR-001, FR-002) (depends: none) (validation: cargo-clippy; cargo-test:knowledge_activation_statistics; cargo-test:knowledge_snapshot_import; cargo-test:knowledge_spelling_variants)
