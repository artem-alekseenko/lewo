## Phase 7: PostgreSQL Migrations, Roles, and Migration Runner Binary

**Purpose**: Reviewed schemas plus an executable migration runner for Compose one-shot use.

- [x] T047 Author `backend/migrations/identity_access/` migrations for `policy_principals`, `account_policy_states`, `product_users`, `external_identity_mappings`, `deleted_identity_tombstones`, and `identity_audit_records` (refs: data-model identity_access, ADR-0002) (depends: T016, T035)
- [x] T048 [P] Author `backend/migrations/language_profile/` migrations for catalogue versions/options, profile head, language sets/targets, operations/tombstones, audits, and outbox (refs: data-model language_profile, ADR-0002) (depends: T016, T036)
- [x] T049 [P] Author `backend/migrations/onboarding/` migrations for sessions, document attempts, feature/experiment config, assignments, events, product facts, exposures, completions, analysis snapshots, and audits (refs: data-model onboarding, ADR-0002) (depends: T016, T037)
- [x] T050 Author `backend/migrations/_roles/4001_schema_roles.sql` as the globally unique Phase 7 version-band entry (`4001`) after `1xxx` identity_access, `2xxx` language_profile, and `3xxx` onboarding migrations, creating the three NOLOGIN capability roles `lewo_identity_access`, `lewo_language_profile`, and `lewo_onboarding`; granting each capability only the required privileges on its owning schema and explicitly reviewed tables/columns; revoking cross-schema access; preventing runtime capability roles from writing `public._sqlx_migrations`; revoking database temporary-object capability where required; and leaving deployment/test LOGIN role creation and membership assignment to deployment/test setup (does not create production LOGIN credentials) (refs: ADR-0002, quickstart §2) (depends: T047, T048, T049)
- [x] T051 Implement migration runner library in `backend/crates/api_runtime/src/composition/migrate.rs` that compile-time embeds the four reviewed migration directories, combines them into one globally ordered SQLx migration ledger, rejects duplicate migration versions, uses migration locking, preserves SQLx checksum enforcement, and returns credential-redacted errors (does not discover migrations from the runtime filesystem) (refs: ADR-0002, ADR-0006) (depends: T042, T050)
- [x] T052 Create executable migration binary `backend/crates/api_runtime/src/bin/migrate.rs` and register `[[bin]] name="migrate"` in `backend/crates/api_runtime/Cargo.toml`; the binary accepts the dedicated migration-owner connection URL through `LEWO_DATABASE_MIGRATION_URL`, invokes only the reviewed migration library, does not load ordinary runtime settings, does not start HTTP, workers, static assets, or full application composition, and reports deterministic first-run versus no-op rerun outcomes without exposing credentials (Compose one-shot wiring remains T285) (refs: ADR-0006, quickstart §2) (depends: T051)
- [x] T053 Implement `backend/crates/lewo_tests/tests/profile_migration_smoke.rs` as the Phase 7 PostgreSQL migration and role acceptance suite using `profile_postgres_*` test functions on PostgreSQL 18.4 through the migrate binary/library; covering fresh migration application, idempotent rerun, globally ordered migration versions, SQLx checksum mismatch rejection, duplicate-version rejection, transaction rollback through the test-only migration harness, migrate binary first-run/no-op behavior, credential-redacted binary/library/debug failures, expected schema/table inventory, reviewed relational and publication invariants, capability-role table/column privilege restrictions, cross-schema DML denial, temporary-object denial where required, and effective schema-scoped pool `search_path` on a live PostgreSQL connection (does not cover catalogue import, profile mutations, concurrency, rollback rehearsal, or seed migrations — those remain later tasks) (refs: Migration Requirements, quickstart §2) (depends: T026, T052)

**Checkpoint**: From `backend/`, the Phase 7 gate passes when:

```bash
cargo test --locked -p lewo_tests \
  --test profile_migration_smoke \
  profile_postgres_ \
  -- --nocapture
```

This exact test target proves reviewed migrations apply on PostgreSQL 18.4, rerun is idempotent, the migrate library/binary use the globally ordered ledger, schema and constraint invariants hold, capability roles enforce least privilege and deny cross-schema DML, the Phase 6 schema-scoped pool establishes the expected live `search_path`, and credential material is not exposed by migration errors. It does not prove catalogue import/bootstrap, feature or experiment seed data, Compose one-shot execution, production LOGIN-role provisioning, backup/restore, or migration rollback rehearsal — those remain later tasks.

---

