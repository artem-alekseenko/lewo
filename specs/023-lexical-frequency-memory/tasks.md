---
description: "Task list for feature 023 bounded memory queue build and rollback notes"
---

# Tasks for Bounded Memory Queue Build and Rollback Notes

Sources: [spec.md](spec.md), [plan.md](plan.md). Commit messages use `(LEWO-023-Txxx)`. The crate `knowledge` is not a declarable test
package, so its behavior is tested in `lewo_tests`. No task uses AI, touches production or asks a person to judge translations.

## Phase 1: User Story 1 – Operator builds the queue on the server (P1)

Checkpoint: AC-US1-001 passes.

- [x] T001 [US1] Replace english_meanings of the QueueStore port in application/build_queue.rs and infrastructure/frequency_store.rs by a paged read: meanings only of keys present in knowledge.sense_counts, whole keys ordered by key in byte order, after a given key, at most a given number of keys per page (FR-001). knowledge_frequency_queue.rs: pages of one key and of all keys return the same meanings in the same order, and a key with several meanings is never split (depends: none) (validation: cargo-clippy; cargo-test:knowledge_frequency_queue)
- [ ] T002 [US1] Reorder build_queue in application/build_queue.rs: write the build row and units first, drop Wordfreq rows and headwords, then compute and insert meaning ranks page by page with the paged read (FR-002). knowledge_frequency_queue.rs: builds with page size 1 and a large page size store byte-equal units and ranks, and the existing determinism and interruption tests pass (AC-US1-001) (depends: T001) (validation: cargo-clippy; cargo-test:knowledge_frequency_queue; cargo-test:knowledge_frequency_currency)

## Phase 2: User Story 2 – Reports never see a half-replaced queue (P2)

- [ ] T003 [US2] Take the transaction lock `knowledge.frequency` before the first read in read_queue of infrastructure/frequency_store.rs and in the report transaction of infrastructure/coverage_store.rs (FR-003). Tests in knowledge_frequency_queue.rs and knowledge_coverage.rs: a reader started while another transaction holds the lock waits, and after that transaction commits a new build the reader reports it (AC-US2-001) (depends: none) (validation: cargo-clippy; cargo-test:knowledge_frequency_queue; cargo-test:knowledge_coverage)

## Phase 3: Documentation

- [ ] T004 Update deploy/ansible/knowledge-import-runbook.md in Russian: the previous image answers `/ready` with 503 `migration_version_mismatch` while it serves requests; before the previous image activates a version, the migration owner runs ANALYZE on knowledge.l0_entry_senses and knowledge.l0_translations; rank needs about 400 MB, queue and coverage wait for rank (FR-004, AC-US3-001). Production steps keep their separate owner approval (depends: T002, T003) (validation: docker-compose-build-app)
