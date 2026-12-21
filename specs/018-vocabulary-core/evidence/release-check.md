# Release check

- Task: LEWO-018-T067
- Date: 2026-12-21, on `29a10d1` plus the changes of the T067 commit
- Host: the owner's WSL2 machine, with Docker and the pinned Playwright 1.66.1 browsers
- Status: **GATES GREEN.** SC-002 and SC-003 are not measured, see
  [Open before the flag is enabled](#open-before-the-flag-is-enabled).

The Temporal run of this task was blocked: the executor has no Docker, and the pinned
browsers were missing. The gates below ran directly on the host after the browsers were
installed.

## Gates

| Gate | Command | Result | Detail |
| --- | --- | --- | --- |
| Workspace tests | `cargo test --locked --workspace --no-fail-fast` | PASS | 2082 passed, 0 failed, 0 ignored. The four FR-018 tests were added during this run and passed separately |
| Contract drift | `scripts/contracts/verify-generated.sh` | PASS | |
| Web build | `npm --prefix web run build` | PASS | Includes `vue-tsc --noEmit` |
| Web unit | `npm --prefix web run test:unit` | PASS | 84 files, 762 tests |
| Web browser | `npm --prefix web run test:e2e` | PASS | 44 passed, 4 skipped, 0 failed in Chromium 1260, Firefox 1589 and WebKit 2413 |
| Quickstart filters, discovery | `deploy/scripts/verify-quickstart-filters.sh --list` | PASS | 23 filters |
| Quickstart filters, run | `deploy/scripts/verify-quickstart-filters.sh --run` | PASS | All 23 filters, 683 passed, 0 failed |
| Format and lint | `cargo fmt --all -- --check`; `cargo clippy --locked --workspace --all-targets -- -D warnings` | PASS | |

CI does not run the web browser gate, so it must be run by hand before a release.

## Defects found and fixed

- **Quickstart discovery.** Eleven test names added by 018 contained `contract_` or
  `retention_` without starting with it, which `backend/crates/lewo_tests/README.md`
  forbids. Only the function names changed.
- **Onboarding browser specs.** `localization`, `offline` and `onboarding-online` were
  written before the account gate of feature 004 and waited for a screen that never
  opened. On `main`, all three localization tests and the first offline test failed the
  same way. The specs now answer the account policy sync with the 004 `eligible` fixture
  (`web/tests/e2e/account-policy-fixture.ts`). All other requests reach `guided_server`, so
  consent itself is not covered by these specs.
- **FR-018 had no test.** `architecture_module_boundaries.rs` now fixes the dependency
  lists of `knowledge` and `learning` and rejects network clients in the lookup sources.
- **axe in all browsers.** T044 limited the axe check of `vocabulary_lookup.spec.ts` to
  Chromium after crashes in an outdated Firefox build. With the pinned builds it passed
  20 of 20 repeated runs in Firefox and WebKit, so the limit was removed.

## Test Strategy

| Spec row | Tests | Result |
| --- | --- | --- |
| DM-001..DM-009 | `knowledge_domain`, `learning_domain` | PASS |
| DM-005, FR-001 | `knowledge_normalization` | PASS |
| FR-017, Edge Cases | `knowledge_wiktextract_mapping` | PASS |
| FR-003, US2 | `knowledge_storage_first_reuse` | PASS |
| FR-011 quota guard, FM-009 | `knowledge_quota_guard` | PASS |
| FR-011 combining, DM-008 | `knowledge_combining` | PASS |
| FR-015/016, US5, FM-011/012 | `knowledge_snapshot_import`, `knowledge_revalidation_retention` | PASS |
| FR-014, FR-016 retention | `knowledge_revalidation_retention` | PASS |
| FR-005, US4 | `learning_draft_completion` | PASS |
| FR-006, AC-US1-002 | `learning_save_entry` | PASS |
| FR-009, US3 | `learning_entries_rights` | PASS |
| FR-022, AC-US3-002 | `learning_entries_rights` | PASS |
| FR-018, FR-021 | `architecture_*_boundaries` | PASS |
| FR-023 | Contract drift, `vocabulary_contract_fixtures` | PASS |
| FR-020, FR-024, web unit and accessibility | Web unit suite, with `vocabulary_a11y` and `vocabulary_about_data` | PASS |
| FR-020, FR-024, e2e | `vocabulary_lookup.spec.ts`, `vocabulary_list.spec.ts` | PASS |
| Migrations | `knowledge_migrations`, `learning_migrations` | PASS |
| SC-002 | `deploy/k6/vocabulary_capacity.js` | NOT MEASURED, see [load.md](load.md) |

## Open before the flag is enabled

- SC-002 is not measured ([load.md](load.md)).
- SC-003 and the import limits are not measured ([l0-measurement.md](l0-measurement.md)).
