---
description: "Task list for feature 024 queue build within 400 MB"
---

# Tasks for Queue Build Within 400 MB

Sources: [spec.md](spec.md), [plan.md](plan.md). Commit messages use `(LEWO-024-Txxx)`. The crate `knowledge` is not a declarable test
package, so its behavior is tested in `lewo_tests`. No task uses AI, touches production or asks a person to judge translations.

## Phase 1: User Story 2 – A zero page size is rejected (P2)

- [x] T001 [US2] Make the page size of build_queue_paged in application/build_queue.rs a NonZeroU32 and MEANING_PAGE_KEYS a NonZeroU32 constant; update the caller in knowledge_frequency_queue.rs (FR-001, AC-US2-001). Existing queue tests pass (depends: none) (validation: cargo-clippy; cargo-test:knowledge_frequency_queue)

## Phase 2: User Story 1 – Operator builds the queue within 400 MB (P1)

- [ ] T002 [US1] Replace headwords of the QueueStore port in application/build_queue.rs and infrastructure/frequency_store.rs by a paged read of whole keys ordered by key in byte order after a given key; write_units folds each page into the facts and keeps a display form only when it differs from the key (FR-002, FR-004). knowledge_frequency_queue.rs: builds with headword page sizes 1 and large store byte-equal units and ranks (AC-US1-001) (depends: T001) (validation: cargo-clippy; cargo-test:knowledge_frequency_queue; cargo-test:knowledge_frequency_currency)
- [ ] T003 [US1] Make build_queue in domain/frequency.rs take the facts map by value and move each key into its unit instead of cloning it; adapt write_units in application/build_queue.rs (FR-003). Existing ordering unit tests and knowledge_frequency_queue.rs pass unchanged (depends: T002) (validation: cargo-clippy; cargo-test:knowledge_frequency_queue)
