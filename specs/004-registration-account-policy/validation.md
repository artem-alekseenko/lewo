# Validation record: registration and account policy

Task T024. Commands below were run in this worktree on 2026-10-09 (UTC).
Toolchain: Rust 1.97.1, Node.js 24.18.0, Docker 29.8.1, PostgreSQL 18.4
testcontainers. Web and contract commands used
`/home/artem/.nvm/versions/node/v24.18.0/bin` on `PATH`.

This record covers the T024 suites: backend, web, architecture, migration
replay/restore, redaction, and the 25-session five-minute capacity/fault
check (FR-014, SC-001 through SC-005).

## Backend, architecture, replay, restore, and redaction

`cargo test --locked --workspace --all-features` (working directory `backend`)
exited 101. It compiled the workspace and ran until
`lewo_tests` `profile_catalogue_bootstrap`. Before that failure, the
account-policy and architecture results were:

| Suite | Result |
| --- | --- |
| `account_policy` library | 53 passed |
| `us1_access_consent_and_schema_fixtures` | 8 passed |
| `us2_concurrent_sync_crash_replay_and_propagation` | 2 passed in 303.51s |
| `us2_role_isolation_restore_rights_and_cli_redaction` | 3 passed |
| `architecture_composition_boundaries` | 17 passed |
| `architecture_module_boundaries` | 26 passed |
| `architecture_schema_sql_boundaries` | 64 passed |
| `capacity_backup_restore` | 1 passed |

The concurrent binary includes exact replay, every crash boundary, 100
same-principal syncs, and grant/revoke propagation inside 300 seconds
(SC-002, SC-003), plus the new five-minute capacity test (SC-005). The role
isolation binary includes migration reapply, owned-schema restore, privilege
denial, and CLI redaction (SC-004). Architecture binaries include the
account-policy module, schema, and composition boundaries.

The workspace command stopped on
`profile_postgres_catalogue_concurrent_different_versions_leave_one_active`
(`revision_counts` were `[14, 14]`, while the assertion still expected 12).
An isolated rerun of that test failed the same way (exit 101). The approved
catalogue in the same file already requires 14 options. The assertion now
compares each version's revision count with that catalogue's option count.
The continuation command below reran that binary (39 passed) and the
`lewo_tests` binaries the failed workspace run did not reach, including
`profile_migration_smoke` (38 passed) and `profile_migration_rollback`
(2 passed).

```text
cargo test --locked --package lewo_tests --all-features \
  --test profile_catalogue_bootstrap \
  --test profile_catalogue_support_change \
  --test profile_first_save \
  --test profile_migration_rollback \
  --test profile_migration_smoke \
  --test profile_outbox_t170 \
  --test profile_repository_t097 \
  --test profile_role_invariants \
  --test profile_sequential_10000 \
  --test profile_two_client_race_1000 \
  --test rate_limit_and_input_limits \
  --test retention_cleanup \
  --test runtime_building_blocks \
  --test screen_document_capability_and_forbidden \
  --test screen_document_feature_configuration \
  --test screen_document_oversized \
  --test screen_document_safe_fallback \
  --test security_deleted_identity_digest \
  --test session_document_repository_t119
```

Exit 0. Every listed binary passed.

`cargo test --locked --package onboarding --package shared_kernel --package test_support --all-features`
then exited 0: onboarding library 307 passed, `shared_kernel` 9 passed,
`test_support` 2 passed.

`cargo fmt --all -- --check` and
`cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`
exited 0 before the catalogue assertion edit, and clippy exited 0 again after
it. One intervening `cargo fmt --all -- --check` exited 1 on the unformatted
assertion; `cargo fmt --all` followed by `cargo fmt --all -- --check` then
exited 0.

## 25-session five-minute capacity and fault (SC-005)

Dedicated command, working directory `backend`:

```text
cargo test --locked --package account_policy --test us2_concurrent_sync_crash_replay_and_propagation -- --nocapture twenty_five_sessions_over_five_minutes_meet_display_and_sync_gates
```

Exit 0. One test passed in 302.96s. The same test also passed inside the
workspace run above. Measured steady state after connection warmup, excluding
external provider interaction:

```text
sc-005 sessions=25 window_ms=300300 display_n=22108 display_p95_ms=109 sync_n=22108 sync_p99_ms=164 fault=recovered
```

Requirements-display p95 was 109 ms and synchronization p99 was 164 ms, both
inside the 2 second gate. A parallel port fault returned unavailable and the
following synchronization recovered to eligible.

## Web (FR-014, SC-001, SC-004)

With Node.js 24.18.0:

| Command | Exit | Result |
| --- | --- | --- |
| `npm ci --prefix web` | 0 | 270 packages installed |
| `npm run typecheck --prefix web` | 0 | `vue-tsc --noEmit` completed |
| `npm run test:unit --prefix web` | 0 | 71 files, 692 tests passed |
| `npm run test:contract --prefix web` | 0 | 6 files, 122 tests passed |
| `npm run test:e2e --prefix web -- tests/e2e/account-keyboard.spec.ts` | 0 | 8 passed, 4 skipped |

Unit tests include access/consent fixtures, offline redaction, and account
collision coverage. The keyboard run passed on Chromium and Firefox. The 4
skips are the WebKit project, which the spec leaves as a documented follow-up
(FR-013). Playwright blocked service-worker registration for the run.

## Contracts

`bash scripts/contracts/verify-generated.sh` with Node.js 24.18.0 exited 0.
Language-profile and account-policy generation, path comparison, and
byte-hash comparison passed. `npm ci` inside that script printed the existing
TypeSpec tooling audit (4 high). The verifier still exited 0. This task did
not change those dependencies.

## Requirement coverage

- SC-001: access, consent, and time fixtures in `account_policy` library tests,
  `us1_access_consent_and_schema_fixtures`, and web unit/contract tests passed,
  including bare-token denial.
- SC-002 and SC-003: the crash, replay, 100-sync, and grant/revoke test passed.
- SC-004: CLI redaction, web offline redaction, and Chromium/Firefox keyboard
  flows passed. WebKit remains the documented follow-up.
- SC-005: 25 sessions over 300.3 seconds stayed within the latency gates, and
  the port fault failed closed then recovered.
- FR-014: the preserved backend, web, and architecture suites passed after the
  catalogue assertion correction above.
