//! Phase 7 PostgreSQL migration and role acceptance suite (`profile_postgres_*`).
//!
//! PostgreSQL 19.0. Covers reviewed-migration ledger mechanics plus the Phase 7 defect corrections:
//! irreversible catalogue publication, composite session/document/assignment/event/exposure
//! FKs, counted-exposure-to-counted-event binding, start/exit session requirements,
//! language_sets / onboarding append-only UPDATE denial with account-deletion DELETE
//! grants, column-level UPDATE grants (including blocked-until-only deleted-identity
//! re-arm and account-deletion de-identification column grants), the schema-scoped pool
//! search_path, and the full least-privilege role matrix.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use api_runtime::composition::migrate::{
    MigrationConnection, MigrationError, reviewed_migrator, run_reviewed_migrations, test_harness,
};
use api_runtime::config::database::{OwnedSchema, SchemaScopedPoolSet};
use api_runtime::config::settings::{MapSettingsSource, RuntimeSettings};
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use test_support::{IsolatedDatabase, PostgresTestEnv};
use url::Url;

const EXPECTED_TABLES: &[(&str, &str)] = &[
    ("identity_access", "account_policy_states"),
    ("identity_access", "deleted_identity_tombstones"),
    ("identity_access", "external_identity_mappings"),
    ("identity_access", "identity_audit_records"),
    ("identity_access", "policy_principals"),
    ("identity_access", "product_users"),
    ("language_profile", "language_catalogue_versions"),
    ("language_profile", "language_option_revisions"),
    ("language_profile", "language_profiles"),
    ("language_profile", "language_set_targets"),
    ("language_profile", "language_sets"),
    ("language_profile", "operation_nonreuse_tombstones"),
    ("language_profile", "profile_audit_records"),
    ("language_profile", "profile_operations"),
    ("language_profile", "profile_outbox"),
    ("onboarding", "counted_exposures"),
    ("onboarding", "experiment_analysis_snapshots"),
    ("onboarding", "experiment_assignments"),
    ("onboarding", "experiment_configurations"),
    ("onboarding", "onboarding_audit_records"),
    ("onboarding", "onboarding_event_ingestions"),
    ("onboarding", "onboarding_feature_configurations"),
    ("onboarding", "onboarding_product_facts"),
    ("onboarding", "onboarding_sessions"),
    ("onboarding", "profile_completion_projections"),
    ("onboarding", "screen_document_resolutions"),
    ("account_policy", "application_attempts"),
    ("account_policy", "beta_revisions"),
    ("account_policy", "decision_revisions"),
    ("account_policy", "documents"),
    ("account_policy", "entitlement_revisions"),
    ("account_policy", "evidence_events"),
];

const EXPECTED_REVIEWED_MIGRATION_VERSIONS: &[i64] = &[
    1001, 1002, 2001, 2002, 2003, 3001, 3002, 3003, 3004, 3005, 3006, 3007, 3008, 4001, 4002, 4003,
    4004, 4005, 4006, 4007, 4008, 4009, 4010, 4011, 4012, 5001, 5002, 5003, 6001, 6002, 6003, 6004,
    6005, 6006, 6007, 6008, 6009, 6010, 6011, 6012, 6013, 6014, 7001, 7002,
];

const REVIEWED_ONBOARDING_FEATURE_KEY: &str = "language-profile-onboarding-enabled";
const REVIEWED_ONBOARDING_FEATURE_DEFAULT_BEHAVIOR: &str = "guided";
const REVIEWED_ONBOARDING_FEATURE_CONFIGURATION_VERSION: &str = "v1";
const ONBOARDING_FEATURE_SEED_DRIFT: &str =
    "onboarding feature seed rejected: language-profile-onboarding-enabled configuration drift";
const REVIEWED_ONBOARDING_EXPERIMENT_ID: &str = "language-profile-onboarding-layout";
const REVIEWED_ONBOARDING_EXPERIMENT_ASSIGNMENT_RULE_VERSION: &str = "layout-v1";
const ONBOARDING_EXPERIMENT_SEED_DRIFT: &str =
    "onboarding experiment seed rejected: language-profile-onboarding-layout configuration drift";

const LANGUAGE_PROFILE_BINDING_PRECONDITION: &str =
    "account binding migration requires empty language_profiles";
const PROFILE_OPERATIONS_BINDING_PRECONDITION: &str =
    "account binding migration requires empty profile_operations";
const ONBOARDING_BINDING_PRECONDITION: &str =
    "account binding migration requires empty screen_document_resolutions";

fn unique_suffix() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos().to_string())
        .unwrap_or_else(|_| "0".into())
}

fn no_secrets(haystack: &str) -> bool {
    ![
        "postgres://",
        "postgresql://",
        "lewo_test",
        "top-secret",
        "super-secret",
        "password",
        "@127.",
        "fixture-secret",
    ]
    .iter()
    .any(|m| haystack.contains(m))
}

/// Deterministic UUID-formatted identifier for test fixtures. `group` keeps related rows
/// within one test readable/grep-able; `seq` distinguishes individual entities. Always
/// syntactically valid for PostgreSQL's `uuid` type.
fn tid(group: u32, seq: u32) -> String {
    format!("{group:08x}-0000-4000-8000-{seq:012x}")
}

async fn migrate(
    db: &IsolatedDatabase,
) -> Result<api_runtime::composition::migrate::MigrationReport> {
    let connection = MigrationConnection::new(db.database_url());
    run_reviewed_migrations(&connection)
        .await
        .context("run_reviewed_migrations")
}

async fn migrate_without(db: &IsolatedDatabase, excluded_versions: &[i64]) -> Result<()> {
    let reviewed = reviewed_migrator().context("reviewed_migrator")?;
    let migrations = reviewed
        .migrations
        .iter()
        .filter(|migration| !excluded_versions.contains(&migration.version))
        .cloned()
        .collect();
    let mut migrator = Migrator::with_migrations(migrations);
    migrator.set_ignore_missing(false);
    migrator.set_locking(true);
    let pool = db.connect_pool().await?;
    migrator
        .run(&pool)
        .await
        .context("run reviewed migrations without excluded version")
}

async fn profile_binding_schema_shape(
    pool: &PgPool,
) -> Result<Vec<(String, String, String, Option<String>)>> {
    sqlx::query_as(
        "SELECT table_name, column_name, is_nullable, column_default
           FROM information_schema.columns
          WHERE table_schema = 'language_profile'
            AND table_name IN ('language_profiles', 'profile_operations')
          ORDER BY table_name, ordinal_position",
    )
    .fetch_all(pool)
    .await
    .context("inspect profile binding schema shape")
}

async fn assert_binding_migration_fails_closed(
    pool: &PgPool,
    schema_before: &[(String, String, String, Option<String>)],
    expected_diagnostic: &str,
    forbidden_identifier: &str,
) -> Result<()> {
    let migrator = reviewed_migrator().context("reviewed_migrator")?;
    let error = migrator
        .run(pool)
        .await
        .expect_err("legacy rows must reject account binding migration");
    let diagnostic = error.to_string();
    assert!(
        diagnostic.contains(expected_diagnostic),
        "missing bounded precondition diagnostic: {diagnostic}"
    );
    assert!(diagnostic.len() <= 512, "diagnostic must remain bounded");
    assert!(
        !diagnostic.contains(forbidden_identifier),
        "diagnostic leaked a user-scoped identifier"
    );

    let schema_after = profile_binding_schema_shape(pool).await?;
    assert_eq!(
        schema_after, schema_before,
        "failed migration changed schema"
    );
    let binding_columns: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM information_schema.columns
          WHERE table_schema = 'language_profile'
            AND table_name IN ('language_profiles', 'profile_operations')
            AND column_name = 'account_binding_id'",
    )
    .fetch_one(pool)
    .await?;
    assert_eq!(binding_columns, 0);
    let migration_recorded: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM public._sqlx_migrations WHERE version = 2003)",
    )
    .fetch_one(pool)
    .await?;
    assert!(!migration_recorded);

    Ok(())
}

async fn onboarding_binding_schema_shape(
    pool: &PgPool,
) -> Result<Vec<(String, String, String, Option<String>)>> {
    sqlx::query_as(
        "SELECT table_name, column_name, is_nullable, column_default
           FROM information_schema.columns
          WHERE table_schema = 'onboarding'
            AND table_name = 'screen_document_resolutions'
          ORDER BY ordinal_position",
    )
    .fetch_all(pool)
    .await
    .context("inspect onboarding binding schema shape")
}

async fn assert_onboarding_binding_migration_fails_closed(
    pool: &PgPool,
    schema_before: &[(String, String, String, Option<String>)],
    forbidden_identifier: &str,
) -> Result<()> {
    let migrator = reviewed_migrator().context("reviewed_migrator")?;
    let error = migrator
        .run(pool)
        .await
        .expect_err("legacy rows must reject onboarding account binding migration");
    let diagnostic = error.to_string();
    assert!(
        diagnostic.contains(ONBOARDING_BINDING_PRECONDITION),
        "missing bounded precondition diagnostic: {diagnostic}"
    );
    assert!(diagnostic.len() <= 512, "diagnostic must remain bounded");
    assert!(
        !diagnostic.contains(forbidden_identifier),
        "diagnostic leaked a user-scoped identifier"
    );

    let schema_after = onboarding_binding_schema_shape(pool).await?;
    assert_eq!(
        schema_after, schema_before,
        "failed migration changed schema"
    );
    let binding_columns: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM information_schema.columns
          WHERE table_schema = 'onboarding'
            AND table_name = 'screen_document_resolutions'
            AND column_name = 'account_binding_id'",
    )
    .fetch_one(pool)
    .await?;
    assert_eq!(binding_columns, 0);
    let migration_recorded: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM public._sqlx_migrations WHERE version = 3003)",
    )
    .fetch_one(pool)
    .await?;
    assert!(!migration_recorded);
    let privilege_recorded: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM public._sqlx_migrations WHERE version = 4004)",
    )
    .fetch_one(pool)
    .await?;
    assert!(
        !privilege_recorded,
        "binding privilege 4004 must not apply when 3003 fail-closes"
    );

    Ok(())
}

async fn admin_exec(pool: &PgPool, sql: &str) -> Result<()> {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(pool)
        .await
        .with_context(|| "admin exec failed".to_string())?;
    Ok(())
}

async fn admin_exec_err(pool: &PgPool, sql: &str) -> bool {
    admin_exec(pool, sql).await.is_err()
}

/// Replace the reviewed version-1 seed (draft) with an active fixture used by
/// assignment/document/event suites. Those suites need an active row, not the
/// initial non-active seed.
async fn replace_seeded_experiment_v1_active(pool: &PgPool) -> Result<()> {
    admin_exec(
        pool,
        "DELETE FROM onboarding.experiment_configurations
          WHERE experiment_id = 'language-profile-onboarding-layout'
            AND experiment_version = 1",
    )
    .await?;
    admin_exec(
        pool,
        "INSERT INTO onboarding.experiment_configurations(
            experiment_id, experiment_version, status, guided_weight_bps, compact_weight_bps,
            assignment_rule_version, outcome_window, review_window, started_at, updated_at)
         VALUES ('language-profile-onboarding-layout', 1, 'active', 5000, 5000, 'v1',
                 interval '24 hours', interval '90 days', now(), now())",
    )
    .await?;
    Ok(())
}

async fn scalar_i64(pool: &PgPool, sql: &str) -> Result<i64> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_one(pool)
        .await
        .with_context(|| "scalar query failed".to_string())
}

fn role_url(base: &str, username: &str, password: &str) -> Result<String> {
    let mut url = Url::parse(base)?;
    let _ = url.set_username(username);
    let _ = url.set_password(Some(password));
    Ok(url.to_string())
}

async fn connect_as(url: &str) -> Result<PgPool> {
    Ok(PgPool::connect(url).await?)
}

/// Seeds a catalogue version through the required draft -> options -> active
/// lifecycle. Never inserts `status = 'active'` directly: the
/// `language_catalogue_versions_insert_draft_trg` trigger rejects any INSERT
/// that is not `status = 'draft'` with `published_at IS NULL`, and option
/// revisions may only be inserted while their catalogue is still a draft.
async fn seed_catalogue_with_options(pool: &PgPool, version: i64) -> Result<()> {
    let digest_byte = format!("{:02x}", (version % 200) as u8);
    admin_exec(
        pool,
        &format!(
            "INSERT INTO language_profile.language_catalogue_versions(
                catalogue_version, status, published_at, content_digest)
             VALUES ({version}, 'draft', NULL, decode(repeat('{digest_byte}', 32), 'hex'))"
        ),
    )
    .await?;
    for (id, tag) in [
        ("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa", "en"),
        ("bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb", "fr"),
        ("cccccccc-cccc-cccc-cccc-cccccccccccc", "de"),
        ("dddddddd-dddd-dddd-dddd-dddddddddddd", "es"),
        ("eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee", "it"),
        ("ffffffff-ffff-ffff-ffff-ffffffffffff", "pt"),
        ("99999999-9999-9999-9999-999999999999", "nl"),
    ] {
        admin_exec(
            pool,
            &format!(
                "INSERT INTO language_profile.language_option_revisions(
                    catalogue_version, language_option_id, language_subtag, script_subtag,
                    region_subtag, bcp47_tag, direction, native_supported, learning_supported,
                    target_supported, requires_script_selection, localized_name_key, autonym_nfc)
                 VALUES ({version}, '{id}', '{tag}', NULL, NULL, '{tag}', 'ltr',
                         true, true, true, false, 'name.{tag}', '{tag}')"
            ),
        )
        .await?;
    }
    admin_exec(
        pool,
        &format!(
            "UPDATE language_profile.language_catalogue_versions
             SET status = 'active', published_at = now()
             WHERE catalogue_version = {version}"
        ),
    )
    .await?;
    Ok(())
}

/// Deployment/test LOGIN roles that hold membership in the three NOLOGIN capability roles
/// (`lewo_identity_access`, `lewo_language_profile`, `lewo_onboarding`) with CONNECT granted
/// on the isolated test database. Passwords are unique-suffixed and never asserted upon.
struct CapabilityLogins {
    identity_login: String,
    identity_pw: String,
    profile_login: String,
    profile_pw: String,
    onboarding_login: String,
    onboarding_pw: String,
}

async fn create_capability_logins(admin: &PgPool, db_name: &str) -> Result<CapabilityLogins> {
    let suffix = unique_suffix();
    let identity_login = format!("identity_login_{suffix}");
    let profile_login = format!("profile_login_{suffix}");
    let onboarding_login = format!("onboarding_login_{suffix}");
    let identity_pw = format!("pw_id_{suffix}");
    let profile_pw = format!("pw_pf_{suffix}");
    let onboarding_pw = format!("pw_ob_{suffix}");

    for (role, pw, capability) in [
        (&identity_login, &identity_pw, "lewo_identity_access"),
        (&profile_login, &profile_pw, "lewo_language_profile"),
        (&onboarding_login, &onboarding_pw, "lewo_onboarding"),
    ] {
        admin_exec(
            admin,
            &format!("CREATE ROLE {role} LOGIN PASSWORD '{pw}' IN ROLE {capability}"),
        )
        .await?;
        admin_exec(
            admin,
            &format!("GRANT CONNECT ON DATABASE \"{db_name}\" TO {role}"),
        )
        .await?;
    }

    Ok(CapabilityLogins {
        identity_login,
        identity_pw,
        profile_login,
        profile_pw,
        onboarding_login,
        onboarding_pw,
    })
}

async fn seed_open_session(
    pool: &PgPool,
    session: &str,
    user: &str,
    correlation: &str,
) -> Result<()> {
    admin_exec(
        pool,
        &format!(
            "INSERT INTO onboarding.onboarding_sessions(
                onboarding_session_id, product_user_id, correlation_id, status, created_at, expires_at)
             VALUES ('{session}', '{user}', '{correlation}', 'open', now(), now() + interval '1 day')"
        ),
    )
    .await
}

async fn seed_draft_document(
    pool: &PgPool,
    document: &str,
    session: &str,
    user: &str,
    operation: &str,
    correlation: &str,
) -> Result<()> {
    admin_exec(
        pool,
        &format!(
            "INSERT INTO onboarding.screen_document_resolutions(
                document_id, onboarding_session_id, product_user_id, operation_id, correlation_id,
                capabilities_digest, capability_rule_version, resolution_state, created_at)
             VALUES ('{document}', '{session}', '{user}', '{operation}', '{correlation}',
                     decode(repeat('11', 32), 'hex'), 'v1', 'draft', now())"
        ),
    )
    .await
}

async fn seed_recorded_event(
    pool: &PgPool,
    event: &str,
    user: &str,
    session: &str,
    document: &str,
    correlation: &str,
    event_type: &str,
) -> Result<()> {
    admin_exec(
        pool,
        &format!(
            "INSERT INTO onboarding.onboarding_event_ingestions(
                event_id, product_user_id, onboarding_session_id, document_id, event_type,
                schema_version, correlation_id, platform, application_version,
                canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
                occurred_at, received_at, ingestion_result, created_at)
             VALUES ('{event}', '{user}', '{session}', '{document}', '{event_type}', 1, '{correlation}',
                     'web', '1.0.0', decode(repeat('66', 32), 'hex'), 'k1', 'v1',
                     now(), now(), 'recorded', now())"
        ),
    )
    .await
}

/// Insert a fully issued `screen_document_resolutions` row bound to a specific onboarding
/// session/correlation and to a specific experiment-assignment bundle.
#[allow(clippy::too_many_arguments)]
async fn seed_issued_document(
    pool: &PgPool,
    document: &str,
    session: &str,
    product_user: &str,
    operation: &str,
    correlation: &str,
    assignment: &str,
    experiment_version: i32,
    variant: &str,
    timing_anchor: &str,
) -> Result<()> {
    // Distinct from document_id while remaining a syntactically valid UUIDv4.
    let binding = format!("b{}", &document[1..]);
    admin_exec(
        pool,
        &format!(
            "INSERT INTO onboarding.screen_document_resolutions(
                document_id, onboarding_session_id, product_user_id, operation_id, correlation_id,
                account_binding_id, capabilities_digest, capability_rule_version, resolution_state,
                schema_version, document_version, catalogue_version, presentation_locale, direction,
                required_component_manifest, document_digest, assignment_id, experiment_version,
                variant, created_at, issued_at, expires_at,
                timing_anchor_id, timing_anchor_key_id, timing_anchor_at)
             VALUES ('{document}', '{session}', '{product_user}', '{operation}', '{correlation}',
                     '{binding}', decode(repeat('11', 32), 'hex'), 'v1', 'issued',
                     '1', 1, 1, 'en', 'ltr',
                     '{{}}'::jsonb, decode(repeat('22', 32), 'hex'), '{assignment}', {experiment_version},
                     '{variant}', now(), now(), now() + interval '1 hour',
                     '{timing_anchor}', 'k1', now())"
        ),
    )
    .await
}

#[tokio::test]
async fn profile_postgres_empty_database_migrates_exact_tables() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_empty").await?;
    let report = migrate(&db).await?;
    assert!(report.newly_applied > 0);
    assert_eq!(
        report.reviewed_count,
        reviewed_migrator()
            .expect("reviewed migrator")
            .migrations
            .len()
    );
    assert_eq!(
        report.reviewed_count,
        EXPECTED_REVIEWED_MIGRATION_VERSIONS.len()
    );
    assert_eq!(
        report.versions.as_slice(),
        EXPECTED_REVIEWED_MIGRATION_VERSIONS
    );

    let pool = db.connect_pool().await?;
    let tables: Vec<(String, String)> = sqlx::query_as(
        "SELECT table_schema, table_name
         FROM information_schema.tables
         WHERE table_schema IN (
             'identity_access', 'language_profile', 'onboarding', 'account_policy'
         )
         ORDER BY 1, 2",
    )
    .fetch_all(&pool)
    .await?;
    let actual: BTreeSet<_> = tables
        .iter()
        .map(|(s, t)| (s.as_str(), t.as_str()))
        .collect();
    let expected: BTreeSet<_> = EXPECTED_TABLES.iter().copied().collect();
    assert_eq!(actual, expected, "unexpected schema/table set");

    let seed_counts: Vec<i64> = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM identity_access.policy_principals
         UNION ALL SELECT COUNT(*)::bigint FROM identity_access.product_users
         UNION ALL SELECT COUNT(*)::bigint FROM language_profile.language_catalogue_versions
         UNION ALL SELECT COUNT(*)::bigint FROM language_profile.language_option_revisions
         UNION ALL SELECT COUNT(*)::bigint FROM onboarding.onboarding_feature_configurations
         UNION ALL SELECT COUNT(*)::bigint FROM onboarding.experiment_configurations
         UNION ALL SELECT COUNT(*)::bigint FROM account_policy.beta_revisions
         UNION ALL SELECT COUNT(*)::bigint FROM account_policy.documents
         UNION ALL SELECT COUNT(*)::bigint FROM account_policy.evidence_events
         UNION ALL SELECT COUNT(*)::bigint FROM account_policy.entitlement_revisions
         UNION ALL SELECT COUNT(*)::bigint FROM account_policy.decision_revisions
         UNION ALL SELECT COUNT(*)::bigint FROM account_policy.application_attempts",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(
        seed_counts.as_slice(),
        &[0, 0, 0, 0, 1, 1, 1, 0, 0, 0, 0, 0],
        "only the reviewed onboarding seeds and the audited initial beta revision may be present after migrate"
    );
    let beta_end: i64 = sqlx::query_scalar("SELECT ends_at FROM account_policy.beta_revisions")
        .fetch_one(&pool)
        .await?;
    assert_eq!(
        beta_end, 1_798_664_400_000_000,
        "FR-005 initial beta cutoff must be 2026-12-30T21:00:00Z as unix microseconds"
    );

    let policy_version_column: (String, String, Option<String>) = sqlx::query_as(
        "SELECT data_type, is_nullable, column_default
           FROM information_schema.columns
          WHERE table_schema = 'account_policy'
            AND table_name = 'decision_revisions'
            AND column_name = 'policy_version'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        policy_version_column,
        ("text".to_owned(), "NO".to_owned(), None),
        "FR-007 policy_version must be bounded application-issued text with no DEFAULT"
    );
    let policy_version_unique: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1
              FROM pg_catalog.pg_constraint
             WHERE conrelid = 'account_policy.decision_revisions'::regclass
               AND conname = 'decision_revisions_policy_version_key'
               AND contype = 'u')",
    )
    .fetch_one(&pool)
    .await?;
    assert!(
        policy_version_unique,
        "FR-007 requires a unique constraint on decision_revisions.policy_version"
    );
    let decided_at_unique: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1
              FROM pg_catalog.pg_constraint
             WHERE conrelid = 'account_policy.decision_revisions'::regclass
               AND contype = 'u'
               AND pg_get_constraintdef(oid) = 'UNIQUE (principal_key, decided_at)')",
    )
    .fetch_one(&pool)
    .await?;
    assert!(
        decided_at_unique,
        "FR-007 strictly-newer decided_at uniqueness must remain on decision_revisions"
    );
    let policy_version_len_chk: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1
              FROM pg_catalog.pg_constraint
             WHERE conrelid = 'account_policy.decision_revisions'::regclass
               AND conname = 'decision_revisions_policy_version_len_chk'
               AND contype = 'c')",
    )
    .fetch_one(&pool)
    .await?;
    assert!(
        policy_version_len_chk,
        "FR-007 policy_version must be bounded 1..128 characters"
    );
    let principal = format!("ap1:{}", "ab".repeat(32));
    let valid_insert = format!(
        "INSERT INTO account_policy.decision_revisions(
            principal_key, policy_version, product_access, required_consent,
            decided_at, valid_until)
         VALUES ('{principal}', 'account-policy-v1-1', 'denied', 'unsatisfied', 1, 240000001)"
    );
    admin_exec(&pool, &valid_insert).await?;
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO account_policy.decision_revisions(
                    principal_key, policy_version, product_access, required_consent,
                    decided_at, valid_until)
                 VALUES ('{principal}', 'account-policy-v1-1', 'denied', 'unsatisfied', 2, 240000002)"
            )
        )
        .await,
        "duplicate policy_version must be rejected independently of decided_at"
    );
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO account_policy.decision_revisions(
                    principal_key, policy_version, product_access, required_consent,
                    decided_at, valid_until)
                 VALUES ('{principal}', '', 'denied', 'unsatisfied', 3, 240000003)"
            )
        )
        .await,
        "empty policy_version must fail the bounded-length check"
    );
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO account_policy.decision_revisions(
                    principal_key, policy_version, product_access, required_consent,
                    decided_at, valid_until)
                 VALUES ('{principal}', '{oversized}', 'denied', 'unsatisfied', 4, 240000004)",
                oversized = "v".repeat(129)
            )
        )
        .await,
        "policy_version longer than 128 characters must fail the bounded-length check"
    );

    let feature_seed: (String, bool, String, String) = sqlx::query_as(
        "SELECT feature_key, enabled, default_behavior, configuration_version
           FROM onboarding.onboarding_feature_configurations",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        feature_seed,
        (
            REVIEWED_ONBOARDING_FEATURE_KEY.to_owned(),
            true,
            REVIEWED_ONBOARDING_FEATURE_DEFAULT_BEHAVIOR.to_owned(),
            REVIEWED_ONBOARDING_FEATURE_CONFIGURATION_VERSION.to_owned(),
        )
    );
    let experiment_seed: (String, i32, String, i32, i32, String, bool, bool, bool) =
        sqlx::query_as(
            "SELECT experiment_id,
                    experiment_version,
                    status,
                    guided_weight_bps,
                    compact_weight_bps,
                    assignment_rule_version,
                    outcome_window = INTERVAL '24 hours',
                    review_window = INTERVAL '90 days',
                    started_at IS NULL AND stopped_at IS NULL AND stop_reason IS NULL
               FROM onboarding.experiment_configurations",
        )
        .fetch_one(&pool)
        .await?;
    assert_eq!(
        experiment_seed,
        (
            REVIEWED_ONBOARDING_EXPERIMENT_ID.to_owned(),
            1,
            "draft".to_owned(),
            5000,
            5000,
            REVIEWED_ONBOARDING_EXPERIMENT_ASSIGNMENT_RULE_VERSION.to_owned(),
            true,
            true,
            true,
        )
    );

    let binding_columns: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT table_name, data_type, is_nullable, column_default
           FROM information_schema.columns
          WHERE table_schema = 'language_profile'
            AND column_name = 'account_binding_id'
          ORDER BY table_name",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(
        binding_columns,
        vec![
            (
                "language_profiles".to_owned(),
                "uuid".to_owned(),
                "NO".to_owned(),
                None,
            ),
            (
                "profile_operations".to_owned(),
                "uuid".to_owned(),
                "NO".to_owned(),
                None,
            ),
        ]
    );
    let binding_unique: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1
              FROM pg_catalog.pg_constraint
             WHERE conrelid = 'language_profile.language_profiles'::regclass
               AND conname = 'language_profiles_account_binding_id_key'
               AND contype = 'u')",
    )
    .fetch_one(&pool)
    .await?;
    assert!(binding_unique);

    let onboarding_binding: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT table_name, data_type, is_nullable, column_default
           FROM information_schema.columns
          WHERE table_schema = 'onboarding'
            AND column_name = 'account_binding_id'
          ORDER BY table_name",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(
        onboarding_binding,
        vec![(
            "screen_document_resolutions".to_owned(),
            "uuid".to_owned(),
            "YES".to_owned(),
            None,
        )]
    );
    let onboarding_binding_chk: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1
              FROM pg_catalog.pg_constraint
             WHERE conrelid = 'onboarding.screen_document_resolutions'::regclass
               AND conname = 'screen_document_resolutions_account_binding_state_chk'
               AND contype = 'c')",
    )
    .fetch_one(&pool)
    .await?;
    assert!(onboarding_binding_chk);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_feature_seed_preserves_matching_reviewed_configuration() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("mig_feature_seed_preserve")
        .await?;
    migrate_without(&db, &[3004]).await?;
    let pool = db.connect_pool().await?;
    admin_exec(
        &pool,
        "INSERT INTO onboarding.onboarding_feature_configurations(
            feature_key, enabled, default_behavior, configuration_version, updated_at)
         VALUES (
            'language-profile-onboarding-enabled',
            true,
            'guided',
            'v1',
            TIMESTAMPTZ '2000-01-01 00:00:00+00')",
    )
    .await?;

    let report = migrate(&db).await?;
    assert_eq!(report.newly_applied, 1);
    let preserved: bool = sqlx::query_scalar(
        "SELECT updated_at = TIMESTAMPTZ '2000-01-01 00:00:00+00'
           FROM onboarding.onboarding_feature_configurations
          WHERE feature_key = 'language-profile-onboarding-enabled'",
    )
    .fetch_one(&pool)
    .await?;
    assert!(
        preserved,
        "matching reviewed feature configuration must keep its original updated_at"
    );
    let seeded: (bool, String, String) = sqlx::query_as(
        "SELECT enabled, default_behavior, configuration_version
           FROM onboarding.onboarding_feature_configurations
          WHERE feature_key = 'language-profile-onboarding-enabled'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        seeded,
        (
            true,
            REVIEWED_ONBOARDING_FEATURE_DEFAULT_BEHAVIOR.to_owned(),
            REVIEWED_ONBOARDING_FEATURE_CONFIGURATION_VERSION.to_owned(),
        )
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_feature_seed_rejects_incompatible_configuration_unchanged() -> Result<()>
{
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("mig_feature_seed_drift")
        .await?;
    migrate_without(&db, &[3004]).await?;
    let pool = db.connect_pool().await?;
    admin_exec(
        &pool,
        "INSERT INTO onboarding.onboarding_feature_configurations(
            feature_key, enabled, default_behavior, configuration_version, updated_at)
         VALUES (
            'language-profile-onboarding-enabled',
            false,
            'guided',
            'operator-v2',
            TIMESTAMPTZ '2001-02-03 04:05:06+00')",
    )
    .await?;

    let migrator = reviewed_migrator().context("reviewed_migrator")?;
    let error = migrator
        .run(&pool)
        .await
        .expect_err("incompatible feature configuration must fail closed");
    let diagnostic = error.to_string();
    assert!(
        diagnostic.contains(ONBOARDING_FEATURE_SEED_DRIFT),
        "missing bounded drift diagnostic: {diagnostic}"
    );
    assert!(diagnostic.len() <= 512, "diagnostic must remain bounded");
    assert!(no_secrets(&diagnostic));

    let unchanged: (bool, String, String, bool) = sqlx::query_as(
        "SELECT enabled,
                default_behavior,
                configuration_version,
                updated_at = TIMESTAMPTZ '2001-02-03 04:05:06+00'
           FROM onboarding.onboarding_feature_configurations
          WHERE feature_key = 'language-profile-onboarding-enabled'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        unchanged,
        (false, "guided".to_owned(), "operator-v2".to_owned(), true),
        "drifted feature configuration must not be overwritten"
    );
    let seed_recorded: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM public._sqlx_migrations WHERE version = 3004)",
    )
    .fetch_one(&pool)
    .await?;
    assert!(!seed_recorded, "failed feature seed must not record 3004");

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_experiment_seed_preserves_matching_reviewed_configuration() -> Result<()>
{
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("mig_experiment_seed_preserve")
        .await?;
    migrate_without(&db, &[3005]).await?;
    let pool = db.connect_pool().await?;
    admin_exec(
        &pool,
        "INSERT INTO onboarding.experiment_configurations(
            experiment_id, experiment_version, status, guided_weight_bps, compact_weight_bps,
            assignment_rule_version, outcome_window, review_window, updated_at)
         VALUES (
            'language-profile-onboarding-layout',
            1,
            'draft',
            5000,
            5000,
            'layout-v1',
            INTERVAL '24 hours',
            INTERVAL '90 days',
            TIMESTAMPTZ '2000-01-01 00:00:00+00')",
    )
    .await?;

    let report = migrate(&db).await?;
    assert_eq!(report.newly_applied, 1);
    let preserved: bool = sqlx::query_scalar(
        "SELECT updated_at = TIMESTAMPTZ '2000-01-01 00:00:00+00'
           FROM onboarding.experiment_configurations
          WHERE experiment_id = 'language-profile-onboarding-layout'
            AND experiment_version = 1",
    )
    .fetch_one(&pool)
    .await?;
    assert!(
        preserved,
        "matching reviewed experiment configuration must keep its original updated_at"
    );
    let seeded: (String, i32, i32, String) = sqlx::query_as(
        "SELECT status, guided_weight_bps, compact_weight_bps, assignment_rule_version
           FROM onboarding.experiment_configurations
          WHERE experiment_id = 'language-profile-onboarding-layout'
            AND experiment_version = 1",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        seeded,
        (
            "draft".to_owned(),
            5000,
            5000,
            REVIEWED_ONBOARDING_EXPERIMENT_ASSIGNMENT_RULE_VERSION.to_owned(),
        )
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_experiment_seed_rejects_incompatible_configuration_unchanged()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("mig_experiment_seed_drift")
        .await?;
    migrate_without(&db, &[3005]).await?;
    let pool = db.connect_pool().await?;
    admin_exec(
        &pool,
        "INSERT INTO onboarding.experiment_configurations(
            experiment_id, experiment_version, status, guided_weight_bps, compact_weight_bps,
            assignment_rule_version, outcome_window, review_window, started_at, updated_at)
         VALUES (
            'language-profile-onboarding-layout',
            1,
            'active',
            6000,
            4000,
            'operator-v2',
            INTERVAL '24 hours',
            INTERVAL '90 days',
            TIMESTAMPTZ '2001-02-03 04:05:06+00',
            TIMESTAMPTZ '2001-02-03 04:05:06+00')",
    )
    .await?;

    let migrator = reviewed_migrator().context("reviewed_migrator")?;
    let error = migrator
        .run(&pool)
        .await
        .expect_err("incompatible experiment configuration must fail closed");
    let diagnostic = error.to_string();
    assert!(
        diagnostic.contains(ONBOARDING_EXPERIMENT_SEED_DRIFT),
        "missing bounded drift diagnostic: {diagnostic}"
    );
    assert!(diagnostic.len() <= 512, "diagnostic must remain bounded");
    assert!(no_secrets(&diagnostic));

    let unchanged: (String, i32, i32, String, bool) = sqlx::query_as(
        "SELECT status,
                guided_weight_bps,
                compact_weight_bps,
                assignment_rule_version,
                updated_at = TIMESTAMPTZ '2001-02-03 04:05:06+00'
           FROM onboarding.experiment_configurations
          WHERE experiment_id = 'language-profile-onboarding-layout'
            AND experiment_version = 1",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        unchanged,
        (
            "active".to_owned(),
            6000,
            4000,
            "operator-v2".to_owned(),
            true
        ),
        "drifted experiment configuration must not be overwritten"
    );
    let seed_recorded: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM public._sqlx_migrations WHERE version = 3005)",
    )
    .fetch_one(&pool)
    .await?;
    assert!(
        !seed_recorded,
        "failed experiment seed must not record 3005"
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_second_unchanged_run_is_noop() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_noop").await?;
    let first = migrate(&db).await?;
    let second = migrate(&db).await?;
    assert!(first.newly_applied > 0);
    assert_eq!(second.newly_applied, 0);
    assert_eq!(first.reviewed_count, second.reviewed_count);
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_binding_migration_applies_to_clean_reviewed_ledger() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("mig_binding_clean_ledger")
        .await?;
    migrate_without(&db, &[2003]).await?;

    let first = migrate(&db).await?;
    assert_eq!(first.newly_applied, 1);
    let second = migrate(&db).await?;
    assert_eq!(second.newly_applied, 0);
    let pool = db.connect_pool().await?;
    let binding_columns: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM information_schema.columns
          WHERE table_schema = 'language_profile'
            AND table_name IN ('language_profiles', 'profile_operations')
            AND column_name = 'account_binding_id'
            AND is_nullable = 'NO'
            AND column_default IS NULL",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(binding_columns, 2);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_binding_migration_rejects_legacy_profile_head_unchanged() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("mig_binding_profile_legacy")
        .await?;
    migrate_without(&db, &[2003]).await?;
    let pool = db.connect_pool().await?;
    let schema_before = profile_binding_schema_shape(&pool).await?;
    let legacy_user = "a1000000-0000-4000-8000-000000000001";
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO language_profile.language_profiles(
                product_user_id, active_language_set_id, active_version, updated_at)
             VALUES ('{legacy_user}', NULL, 0, now())"
        ),
    )
    .await?;

    assert_binding_migration_fails_closed(
        &pool,
        &schema_before,
        LANGUAGE_PROFILE_BINDING_PRECONDITION,
        legacy_user,
    )
    .await?;
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT COUNT(*)::bigint FROM language_profile.language_profiles",
        )
        .await?,
        1
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_binding_migration_rejects_legacy_operation_unchanged() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("mig_binding_operation_legacy")
        .await?;
    migrate_without(&db, &[2003]).await?;
    let pool = db.connect_pool().await?;
    let schema_before = profile_binding_schema_shape(&pool).await?;
    let legacy_user = "a2000000-0000-4000-8000-000000000001";
    let legacy_operation = "a2000000-0000-4000-8000-000000000002";
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO language_profile.profile_operations(
                operation_id, product_user_id, onboarding_session_id, document_id,
                correlation_id, authorized_at, expires_at, state)
             VALUES (
                '{legacy_operation}', '{legacy_user}',
                'a2000000-0000-4000-8000-000000000003',
                'a2000000-0000-4000-8000-000000000004',
                'a2000000-0000-4000-8000-000000000005',
                now(), now() + interval '1 hour', 'authorized')"
        ),
    )
    .await?;

    assert_binding_migration_fails_closed(
        &pool,
        &schema_before,
        PROFILE_OPERATIONS_BINDING_PRECONDITION,
        legacy_user,
    )
    .await?;
    let retained: (i64, i64) = sqlx::query_as(
        "SELECT COUNT(*)::bigint,
                COUNT(canonical_payload_hmac)::bigint
           FROM language_profile.profile_operations",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(retained, (1, 0), "legacy operation or digest was rewritten");

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_onboarding_binding_migration_applies_to_clean_reviewed_ledger()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("mig_onboarding_binding_clean")
        .await?;
    migrate_without(&db, &[3003, 4004]).await?;

    let first = migrate(&db).await?;
    assert_eq!(first.newly_applied, 2);
    let second = migrate(&db).await?;
    assert_eq!(second.newly_applied, 0);
    let pool = db.connect_pool().await?;
    let binding_columns: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM information_schema.columns
          WHERE table_schema = 'onboarding'
            AND table_name = 'screen_document_resolutions'
            AND column_name = 'account_binding_id'
            AND is_nullable = 'YES'
            AND column_default IS NULL",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(binding_columns, 1);
    let applied_pair: (bool, bool) = sqlx::query_as(
        "SELECT EXISTS(SELECT 1 FROM public._sqlx_migrations WHERE version = 3003),
                EXISTS(SELECT 1 FROM public._sqlx_migrations WHERE version = 4004)",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(applied_pair, (true, true));
    let binding_update: bool = sqlx::query_scalar(
        "SELECT has_column_privilege(
            'lewo_onboarding',
            'onboarding.screen_document_resolutions',
            'account_binding_id',
            'UPDATE')",
    )
    .fetch_one(&pool)
    .await?;
    assert!(
        binding_update,
        "lewo_onboarding must UPDATE account_binding_id after 4004"
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_onboarding_binding_migration_rejects_legacy_draft_unchanged() -> Result<()>
{
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("mig_onboarding_binding_draft")
        .await?;
    migrate_without(&db, &[3003, 4004]).await?;
    let pool = db.connect_pool().await?;
    let schema_before = onboarding_binding_schema_shape(&pool).await?;
    let legacy_user = "c1000000-0000-4000-8000-000000000001";
    let legacy_session = "c1000000-0000-4000-8000-000000000002";
    let legacy_correlation = "c1000000-0000-4000-8000-000000000003";
    let legacy_document = "c1000000-0000-4000-8000-000000000004";
    let legacy_operation = "c1000000-0000-4000-8000-000000000005";
    seed_open_session(&pool, legacy_session, legacy_user, legacy_correlation).await?;
    seed_draft_document(
        &pool,
        legacy_document,
        legacy_session,
        legacy_user,
        legacy_operation,
        legacy_correlation,
    )
    .await?;

    assert_onboarding_binding_migration_fails_closed(&pool, &schema_before, legacy_user).await?;
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT COUNT(*)::bigint FROM onboarding.screen_document_resolutions",
        )
        .await?,
        1
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_onboarding_binding_migration_rejects_legacy_issued_unchanged()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("mig_onboarding_binding_issued")
        .await?;
    migrate_without(&db, &[3003, 4004]).await?;
    let pool = db.connect_pool().await?;
    let schema_before = onboarding_binding_schema_shape(&pool).await?;
    let legacy_user = "c2000000-0000-4000-8000-000000000001";
    let legacy_session = "c2000000-0000-4000-8000-000000000002";
    let legacy_correlation = "c2000000-0000-4000-8000-000000000003";
    let legacy_document = "c2000000-0000-4000-8000-000000000004";
    let legacy_operation = "c2000000-0000-4000-8000-000000000005";
    seed_open_session(&pool, legacy_session, legacy_user, legacy_correlation).await?;
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO onboarding.screen_document_resolutions(
                document_id, onboarding_session_id, product_user_id, operation_id, correlation_id,
                capabilities_digest, capability_rule_version, resolution_state,
                schema_version, document_version, catalogue_version, presentation_locale, direction,
                required_component_manifest, document_digest, created_at, issued_at, expires_at)
             VALUES ('{legacy_document}', '{legacy_session}', '{legacy_user}', '{legacy_operation}',
                     '{legacy_correlation}', decode(repeat('11', 32), 'hex'), 'v1', 'issued',
                     '1', 1, 1, 'en', 'ltr', '{{}}'::jsonb, decode(repeat('22', 32), 'hex'),
                     now(), now(), now() + interval '1 hour')"
        ),
    )
    .await?;

    assert_onboarding_binding_migration_fails_closed(&pool, &schema_before, legacy_user).await?;
    assert_eq!(
        scalar_i64(
            &pool,
            "SELECT COUNT(*)::bigint FROM onboarding.screen_document_resolutions",
        )
        .await?,
        1
    );
    let binding_columns: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
           FROM information_schema.columns
          WHERE table_schema = 'onboarding'
            AND table_name = 'screen_document_resolutions'
            AND column_name = 'account_binding_id'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(binding_columns, 0);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_migration_versions_are_globally_unique_and_ordered() {
    let migrator = reviewed_migrator().expect("reviewed migrator");
    let mut seen = BTreeSet::new();
    let mut previous = None::<i64>;
    for migration in migrator.migrations.iter() {
        assert!(seen.insert(migration.version));
        if let Some(prev) = previous {
            assert!(migration.version > prev);
        }
        previous = Some(migration.version);
    }
    assert!(seen.iter().any(|v| *v / 1000 == 1));
    assert!(seen.iter().any(|v| *v / 1000 == 2));
    assert!(seen.iter().any(|v| *v / 1000 == 3));
    assert!(seen.iter().any(|v| *v / 1000 == 4));
    let observed_versions: Vec<_> = seen.into_iter().collect();
    assert_eq!(
        observed_versions.as_slice(),
        EXPECTED_REVIEWED_MIGRATION_VERSIONS
    );
}

#[tokio::test]
async fn profile_postgres_checksum_mismatch_is_rejected() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_cksum").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    admin_exec(
        &pool,
        "UPDATE public._sqlx_migrations
         SET checksum = decode(repeat('ab', 48), 'hex')
         WHERE version = (
             SELECT MIN(version) FROM public._sqlx_migrations
         )",
    )
    .await?;
    let err = migrate(&db).await.expect_err("checksum mismatch");
    let full = format!("{err:#}");
    assert!(
        full.to_ascii_lowercase().contains("checksum"),
        "expected checksum failure, got: {full}"
    );
    assert!(no_secrets(&full));
    assert!(
        err.downcast_ref::<MigrationError>()
            .is_some_and(|e| matches!(e, MigrationError::ChecksumMismatch))
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_synthetic_migration_failure_rolls_back() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_partial").await?;
    migrate(&db).await?;
    let connection = MigrationConnection::new(db.database_url());
    let err = test_harness::run_synthetic_simple_migration(
        &connection,
        900_001,
        "failing synthetic",
        "CREATE TABLE identity_access.should_not_persist(id int);\nSELECT 1/0;",
    )
    .await
    .expect_err("synthetic must fail");
    assert!(matches!(
        err,
        MigrationError::Apply | MigrationError::ChecksumMismatch
    ));
    let pool = db.connect_pool().await?;
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM information_schema.tables
             WHERE table_schema = 'identity_access'
               AND table_name = 'should_not_persist'
         )",
    )
    .fetch_one(&pool)
    .await?;
    assert!(!exists, "failed migration must not leave objects");
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_migrate_binary_first_and_second_run_messages() -> Result<()> {
    let status = Command::new("cargo")
        .args(["build", "--locked", "-p", "api_runtime", "--bin", "migrate"])
        .current_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .status()?;
    assert!(status.success());

    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_bin").await?;
    let url = db.database_url();
    let run = |url: &str| {
        Command::new("cargo")
            .args(["run", "--locked", "-p", "api_runtime", "--bin", "migrate"])
            .current_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .env("LEWO_DATABASE_MIGRATION_URL", url)
            .output()
    };
    let first = run(&url)?;
    let first_out = format!(
        "{}{}",
        String::from_utf8_lossy(&first.stdout),
        String::from_utf8_lossy(&first.stderr)
    );
    assert!(first.status.success(), "{first_out}");
    assert!(first_out.contains("newly applied"));
    assert!(no_secrets(&first_out));

    let second = run(&url)?;
    let second_out = format!(
        "{}{}",
        String::from_utf8_lossy(&second.stdout),
        String::from_utf8_lossy(&second.stderr)
    );
    assert!(second.status.success(), "{second_out}");
    assert!(second_out.contains("reviewed migrations verified"));
    assert!(!second_out.contains("newly applied"));
    assert!(no_secrets(&second_out));
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_binary_failure_redacts_credentials() -> Result<()> {
    let output = Command::new("cargo")
        .args(["run", "--locked", "-p", "api_runtime", "--bin", "migrate"])
        .current_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .env(
            "LEWO_DATABASE_MIGRATION_URL",
            "postgresql://migrate_owner:top-secret@127.0.0.1:1/does_not_exist",
        )
        .output()?;
    assert!(!output.status.success());
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(combined.contains("migrate failed"));
    assert!(!combined.contains("top-secret"));
    assert!(!combined.contains("migrate_owner"));
    assert!(!combined.contains("127.0.0.1"));
    Ok(())
}

#[tokio::test]
async fn profile_postgres_migration_connection_debug_redacts_markers() {
    let connection = MigrationConnection::new(
        "postgresql+redact://migrate_owner:super-secret@db-host.invalid:5432/lewo",
    );
    let debug = format!("{connection:?}");
    assert!(debug.contains("REDACTED"));
    assert!(!debug.contains("super-secret"));
    assert!(!debug.contains("migrate_owner"));
    assert!(!debug.contains("db-host.invalid"));
}

#[tokio::test]
async fn profile_postgres_library_errors_redact_credentials() -> Result<()> {
    let connection = MigrationConnection::new(
        "postgresql://migrate_owner:top-secret@127.0.0.1:1/does_not_exist",
    );
    let err = run_reviewed_migrations(&connection)
        .await
        .expect_err("bad connection");
    let msg = err.to_string();
    assert!(!msg.contains("top-secret"));
    assert!(!msg.contains("migrate_owner"));
    assert!(!msg.contains("127.0.0.1"));
    assert!(!msg.contains("postgres"));
    Ok(())
}

#[tokio::test]
async fn profile_postgres_adult_evidence_consistency() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_adult").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    admin_exec(
        &pool,
        "INSERT INTO identity_access.policy_principals(
            policy_principal_id, issuer, subject, source_version, created_at, updated_at)
         VALUES ('22222222-2222-2222-2222-222222222222',
                 'https://securetoken.google.com/demo', 'subject-a', 'v1', now(), now())",
    )
    .await?;
    assert!(
        admin_exec_err(
            &pool,
            "INSERT INTO identity_access.account_policy_states(
                policy_principal_id, lifecycle_status, product_access, required_consent,
                adult_experiment_eligibility, adult_evidence_kind, adult_evidence_version,
                policy_version, decided_at, valid_until, updated_at)
             VALUES ('22222222-2222-2222-2222-222222222222',
                     'active', 'allowed', 'satisfied', 'confirmed', NULL, 'v1',
                     'v1', now(), now(), now())"
        )
        .await
    );
    assert!(
        admin_exec_err(
            &pool,
            "INSERT INTO identity_access.account_policy_states(
                policy_principal_id, lifecycle_status, product_access, required_consent,
                adult_experiment_eligibility, adult_evidence_kind, adult_evidence_version,
                policy_version, decided_at, valid_until, updated_at)
             VALUES ('22222222-2222-2222-2222-222222222222',
                     'active', 'allowed', 'satisfied', 'unknown', 'kind', NULL,
                     'v1', now(), now(), now())"
        )
        .await
    );
    admin_exec(
        &pool,
        "INSERT INTO identity_access.account_policy_states(
            policy_principal_id, lifecycle_status, product_access, required_consent,
            adult_experiment_eligibility, adult_evidence_kind, adult_evidence_version,
            policy_version, decided_at, valid_until, updated_at)
         VALUES ('22222222-2222-2222-2222-222222222222',
                 'active', 'allowed', 'satisfied', 'confirmed', 'internal_age', 'v1',
                 'v1', now(), now(), now())",
    )
    .await?;
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_profile_head_owner_binding_and_targets() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_head").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    seed_catalogue_with_options(&pool, 1).await?;

    admin_exec(
        &pool,
        "INSERT INTO language_profile.language_profiles(
            product_user_id, account_binding_id, active_language_set_id, active_version, updated_at)
         VALUES ('11111111-1111-1111-1111-111111111111',
                 'a3000000-0000-4000-8000-000000000001', NULL, 0, now()),
                ('22222222-2222-2222-2222-222222222222',
                 'a3000000-0000-4000-8000-000000000002', NULL, 0, now())",
    )
    .await?;

    // Zero targets rejected
    assert!(
        admin_exec_err(
            &pool,
            "INSERT INTO language_profile.language_sets(
                language_set_id, product_user_id, version, native_option_id, learning_option_id,
                catalogue_version, normalization_rule_version, accepted_operation_id, created_at)
             VALUES ('55555555-5555-5555-5555-555555555555',
                     '11111111-1111-1111-1111-111111111111', 1,
                     'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',
                     'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb',
                     1, 'v1', '66666666-6666-6666-6666-666666666666', now())"
        )
        .await
    );

    // One target accepted
    admin_exec(
        &pool,
        "BEGIN;
         INSERT INTO language_profile.language_sets(
            language_set_id, product_user_id, version, native_option_id, learning_option_id,
            catalogue_version, normalization_rule_version, accepted_operation_id, created_at)
         VALUES ('55555555-5555-5555-5555-555555555551',
                 '11111111-1111-1111-1111-111111111111', 1,
                 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',
                 'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb',
                 1, 'v1', '66666666-6666-6666-6666-666666666661', now());
         INSERT INTO language_profile.language_set_targets(language_set_id, target_option_id)
         VALUES ('55555555-5555-5555-5555-555555555551',
                 'cccccccc-cccc-cccc-cccc-cccccccccccc');
         COMMIT;",
    )
    .await?;

    // Cross-owner head rejected
    assert!(
        admin_exec_err(
            &pool,
            "UPDATE language_profile.language_profiles
             SET active_language_set_id = '55555555-5555-5555-5555-555555555551',
                 active_version = 1
             WHERE product_user_id = '22222222-2222-2222-2222-222222222222'"
        )
        .await
    );

    // Own head accepted
    admin_exec(
        &pool,
        "UPDATE language_profile.language_profiles
         SET active_language_set_id = '55555555-5555-5555-5555-555555555551',
             active_version = 1
         WHERE product_user_id = '11111111-1111-1111-1111-111111111111'",
    )
    .await?;

    // Five targets accepted
    admin_exec(
        &pool,
        "BEGIN;
         INSERT INTO language_profile.language_sets(
            language_set_id, product_user_id, version, native_option_id, learning_option_id,
            catalogue_version, normalization_rule_version, accepted_operation_id, created_at)
         VALUES ('55555555-5555-5555-5555-555555555555',
                 '11111111-1111-1111-1111-111111111111', 2,
                 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',
                 'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb',
                 1, 'v1', '66666666-6666-6666-6666-666666666665', now());
         INSERT INTO language_profile.language_set_targets(language_set_id, target_option_id) VALUES
           ('55555555-5555-5555-5555-555555555555', 'cccccccc-cccc-cccc-cccc-cccccccccccc'),
           ('55555555-5555-5555-5555-555555555555', 'dddddddd-dddd-dddd-dddd-dddddddddddd'),
           ('55555555-5555-5555-5555-555555555555', 'eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee'),
           ('55555555-5555-5555-5555-555555555555', 'ffffffff-ffff-ffff-ffff-ffffffffffff'),
           ('55555555-5555-5555-5555-555555555555', '99999999-9999-9999-9999-999999999999');
         COMMIT;",
    )
    .await?;

    // Six targets rejected
    assert!(
        admin_exec_err(
            &pool,
            "BEGIN;
             INSERT INTO language_profile.language_sets(
                language_set_id, product_user_id, version, native_option_id, learning_option_id,
                catalogue_version, normalization_rule_version, accepted_operation_id, created_at)
             VALUES ('55555555-5555-5555-5555-555555555556',
                     '11111111-1111-1111-1111-111111111111', 3,
                     'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',
                     'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb',
                     1, 'v1', '66666666-6666-6666-6666-666666666666', now());
             INSERT INTO language_profile.language_set_targets(language_set_id, target_option_id) VALUES
               ('55555555-5555-5555-5555-555555555556', 'cccccccc-cccc-cccc-cccc-cccccccccccc'),
               ('55555555-5555-5555-5555-555555555556', 'dddddddd-dddd-dddd-dddd-dddddddddddd'),
               ('55555555-5555-5555-5555-555555555556', 'eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee'),
               ('55555555-5555-5555-5555-555555555556', 'ffffffff-ffff-ffff-ffff-ffffffffffff'),
               ('55555555-5555-5555-5555-555555555556', '99999999-9999-9999-9999-999999999999'),
               ('55555555-5555-5555-5555-555555555556', 'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb');
             COMMIT;"
        )
        .await
    );

    // Native as target rejected
    assert!(
        admin_exec_err(
            &pool,
            "BEGIN;
             INSERT INTO language_profile.language_sets(
                language_set_id, product_user_id, version, native_option_id, learning_option_id,
                catalogue_version, normalization_rule_version, accepted_operation_id, created_at)
             VALUES ('55555555-5555-5555-5555-555555555557',
                     '11111111-1111-1111-1111-111111111111', 4,
                     'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',
                     'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb',
                     1, 'v1', '66666666-6666-6666-6666-666666666667', now());
             INSERT INTO language_profile.language_set_targets(language_set_id, target_option_id)
             VALUES ('55555555-5555-5555-5555-555555555557',
                     'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa');
             COMMIT;"
        )
        .await
    );

    // Clear the FK from the active head so the first language set becomes deletable.
    admin_exec(
        &pool,
        "UPDATE language_profile.language_profiles
         SET active_language_set_id = NULL, active_version = 0
         WHERE product_user_id = '11111111-1111-1111-1111-111111111111'",
    )
    .await?;

    // Migration owner CAN delete a non-referenced language_set; targets cascade cleanly
    // (the deferred CONSTRAINT TRIGGER on language_set_targets only blocks direct DELETE
    // while the parent row still exists).
    admin_exec(
        &pool,
        "DELETE FROM language_profile.language_sets
         WHERE language_set_id = '55555555-5555-5555-5555-555555555551'",
    )
    .await?;
    let remaining_set: i64 = scalar_i64(
        &pool,
        "SELECT COUNT(*)::bigint FROM language_profile.language_sets
         WHERE language_set_id = '55555555-5555-5555-5555-555555555551'",
    )
    .await?;
    assert_eq!(remaining_set, 0);
    let remaining_targets: i64 = scalar_i64(
        &pool,
        "SELECT COUNT(*)::bigint FROM language_profile.language_set_targets
         WHERE language_set_id = '55555555-5555-5555-5555-555555555551'",
    )
    .await?;
    assert_eq!(remaining_targets, 0);

    // Direct DELETE of language_set_targets while the parent still exists is rejected.
    assert!(
        admin_exec_err(
            &pool,
            "DELETE FROM language_profile.language_set_targets
             WHERE language_set_id = '55555555-5555-5555-5555-555555555555'"
        )
        .await
    );

    // Immutable language set history (UPDATE, not DELETE, is what is forbidden).
    assert!(
        admin_exec_err(
            &pool,
            "UPDATE language_profile.language_sets SET version = 99
             WHERE language_set_id = '55555555-5555-5555-5555-555555555555'"
        )
        .await
    );

    // Immutable published catalogue option
    assert!(
        admin_exec_err(
            &pool,
            "UPDATE language_profile.language_option_revisions
             SET autonym_nfc = 'nope'
             WHERE catalogue_version = 1"
        )
        .await
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_publication_is_irreversible() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_catalogue").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;

    // v_lower stays a draft below the eventually-published version; v_upper walks the full
    // draft -> active -> retired lifecycle so every rejected reverse transition can be
    // exercised against it.
    const V_LOWER: i64 = 9001;
    const V_UPPER: i64 = 9002;
    const V_DIRECT: i64 = 9003;

    for (version, digest_byte) in [(V_LOWER, "d1"), (V_UPPER, "d2")] {
        admin_exec(
            &pool,
            &format!(
                "INSERT INTO language_profile.language_catalogue_versions(
                    catalogue_version, status, published_at, content_digest)
                 VALUES ({version}, 'draft', NULL, decode(repeat('{digest_byte}', 32), 'hex'))"
            ),
        )
        .await?;
        admin_exec(
            &pool,
            &format!(
                "INSERT INTO language_profile.language_option_revisions(
                    catalogue_version, language_option_id, language_subtag, script_subtag,
                    region_subtag, bcp47_tag, direction, native_supported, learning_supported,
                    target_supported, requires_script_selection, localized_name_key, autonym_nfc)
                 VALUES ({version}, 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa', 'en', NULL, NULL, 'en',
                         'ltr', true, true, true, false, 'name.en', 'en')"
            ),
        )
        .await?;
    }

    // Direct INSERT as active is rejected; catalogues must always start as draft.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO language_profile.language_catalogue_versions(
                    catalogue_version, status, published_at, content_digest)
                 VALUES ({V_DIRECT}, 'active', now(), decode(repeat('d3', 32), 'hex'))"
            )
        )
        .await
    );

    // Direct INSERT as retired is rejected for the same reason.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO language_profile.language_catalogue_versions(
                    catalogue_version, status, published_at, content_digest)
                 VALUES ({V_DIRECT}, 'retired', now(), decode(repeat('d4', 32), 'hex'))"
            )
        )
        .await
    );

    // Draft option correction (UPDATE) still works before activation.
    admin_exec(
        &pool,
        &format!(
            "UPDATE language_profile.language_option_revisions
             SET autonym_nfc = 'en-corrected'
             WHERE catalogue_version = {V_UPPER}
               AND language_option_id = 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa'"
        ),
    )
    .await?;

    // Draft option deletion still works before activation.
    admin_exec(
        &pool,
        &format!(
            "DELETE FROM language_profile.language_option_revisions
             WHERE catalogue_version = {V_UPPER}
               AND language_option_id = 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa'"
        ),
    )
    .await?;

    // Re-insert the option (still draft insert) so v_upper has a published
    // option row to exercise the post-activation / post-retirement checks.
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO language_profile.language_option_revisions(
                catalogue_version, language_option_id, language_subtag, script_subtag,
                region_subtag, bcp47_tag, direction, native_supported, learning_supported,
                target_supported, requires_script_selection, localized_name_key, autonym_nfc)
             VALUES ({V_UPPER}, 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa', 'en', NULL, NULL, 'en',
                     'ltr', true, true, true, false, 'name.en', 'en')"
        ),
    )
    .await?;

    // draft -> active OK
    admin_exec(
        &pool,
        &format!(
            "UPDATE language_profile.language_catalogue_versions
             SET status = 'active', published_at = now()
             WHERE catalogue_version = {V_UPPER}"
        ),
    )
    .await?;

    // Option INSERT after activation is rejected.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO language_profile.language_option_revisions(
                    catalogue_version, language_option_id, language_subtag, script_subtag,
                    region_subtag, bcp47_tag, direction, native_supported, learning_supported,
                    target_supported, requires_script_selection, localized_name_key, autonym_nfc)
                 VALUES ({V_UPPER}, 'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb', 'fr', NULL, NULL, 'fr',
                         'ltr', true, true, true, false, 'name.fr', 'fr')"
            )
        )
        .await
    );

    // active -> draft rejected
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "UPDATE language_profile.language_catalogue_versions
                 SET status = 'draft'
                 WHERE catalogue_version = {V_UPPER}"
            )
        )
        .await
    );

    // published digest change rejected
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "UPDATE language_profile.language_catalogue_versions
                 SET content_digest = decode(repeat('ff', 32), 'hex')
                 WHERE catalogue_version = {V_UPPER}"
            )
        )
        .await
    );

    // published_at change rejected
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "UPDATE language_profile.language_catalogue_versions
                 SET published_at = now() + interval '1 day'
                 WHERE catalogue_version = {V_UPPER}"
            )
        )
        .await
    );

    // published option UPDATE rejected
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "UPDATE language_profile.language_option_revisions
                 SET autonym_nfc = 'changed'
                 WHERE catalogue_version = {V_UPPER}"
            )
        )
        .await
    );

    // published option DELETE rejected
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "DELETE FROM language_profile.language_option_revisions
                 WHERE catalogue_version = {V_UPPER}"
            )
        )
        .await
    );

    // active -> retired OK
    admin_exec(
        &pool,
        &format!(
            "UPDATE language_profile.language_catalogue_versions
             SET status = 'retired'
             WHERE catalogue_version = {V_UPPER}"
        ),
    )
    .await?;

    // retired -> draft rejected
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "UPDATE language_profile.language_catalogue_versions
                 SET status = 'draft'
                 WHERE catalogue_version = {V_UPPER}"
            )
        )
        .await
    );

    // retired -> active rejected
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "UPDATE language_profile.language_catalogue_versions
                 SET status = 'active'
                 WHERE catalogue_version = {V_UPPER}"
            )
        )
        .await
    );

    // Option protections hold after retirement too: INSERT/UPDATE/DELETE all rejected.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO language_profile.language_option_revisions(
                    catalogue_version, language_option_id, language_subtag, script_subtag,
                    region_subtag, bcp47_tag, direction, native_supported, learning_supported,
                    target_supported, requires_script_selection, localized_name_key, autonym_nfc)
                 VALUES ({V_UPPER}, 'cccccccc-cccc-cccc-cccc-cccccccccccc', 'de', NULL, NULL, 'de',
                         'ltr', true, true, true, false, 'name.de', 'de')"
            )
        )
        .await
    );
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "UPDATE language_profile.language_option_revisions
                 SET autonym_nfc = 'retired-change'
                 WHERE catalogue_version = {V_UPPER}"
            )
        )
        .await
    );
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "DELETE FROM language_profile.language_option_revisions
                 WHERE catalogue_version = {V_UPPER}"
            )
        )
        .await
    );

    // Activating a draft below an already-published (now retired) version is rejected.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "UPDATE language_profile.language_catalogue_versions
                 SET status = 'active', published_at = now()
                 WHERE catalogue_version = {V_LOWER}"
            )
        )
        .await
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_catalogue_requires_draft_before_publication() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("mig_catalogue_draft_req")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;

    const V_DRAFT: i64 = 9101;
    const V_DIRECT_ACTIVE: i64 = 9102;
    const V_DIRECT_RETIRED: i64 = 9103;
    const V_LOWER: i64 = 9104;

    // Draft insert OK.
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO language_profile.language_catalogue_versions(
                catalogue_version, status, published_at, content_digest)
             VALUES ({V_DRAFT}, 'draft', NULL, decode(repeat('e1', 32), 'hex'))"
        ),
    )
    .await?;

    // Active insert fails.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO language_profile.language_catalogue_versions(
                    catalogue_version, status, published_at, content_digest)
                 VALUES ({V_DIRECT_ACTIVE}, 'active', now(), decode(repeat('e2', 32), 'hex'))"
            )
        )
        .await
    );

    // Retired insert fails.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO language_profile.language_catalogue_versions(
                    catalogue_version, status, published_at, content_digest)
                 VALUES ({V_DIRECT_RETIRED}, 'retired', now(), decode(repeat('e3', 32), 'hex'))"
            )
        )
        .await
    );

    // Draft + options + activate OK.
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO language_profile.language_option_revisions(
                catalogue_version, language_option_id, language_subtag, script_subtag,
                region_subtag, bcp47_tag, direction, native_supported, learning_supported,
                target_supported, requires_script_selection, localized_name_key, autonym_nfc)
             VALUES ({V_DRAFT}, 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa', 'en', NULL, NULL, 'en',
                     'ltr', true, true, true, false, 'name.en', 'en')"
        ),
    )
    .await?;
    admin_exec(
        &pool,
        &format!(
            "UPDATE language_profile.language_catalogue_versions
             SET status = 'active', published_at = now()
             WHERE catalogue_version = {V_DRAFT}"
        ),
    )
    .await?;

    // Activate below already-published version fails: v_lower is a fresh draft with a
    // catalogue_version strictly less than the just-published v_draft.
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO language_profile.language_catalogue_versions(
                catalogue_version, status, published_at, content_digest)
             VALUES ({V_LOWER}, 'draft', NULL, decode(repeat('e4', 32), 'hex'))"
        ),
    )
    .await?;
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "UPDATE language_profile.language_catalogue_versions
                 SET status = 'active', published_at = now()
                 WHERE catalogue_version = {V_LOWER}"
            )
        )
        .await
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_published_catalogue_rejects_new_option_insert() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("mig_catalogue_opt_lock")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;

    const VERSION: i64 = 9201;
    const OPTION_A: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    const OPTION_B: &str = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";

    admin_exec(
        &pool,
        &format!(
            "INSERT INTO language_profile.language_catalogue_versions(
                catalogue_version, status, published_at, content_digest)
             VALUES ({VERSION}, 'draft', NULL, decode(repeat('f1', 32), 'hex'))"
        ),
    )
    .await?;

    // Draft option insert OK.
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO language_profile.language_option_revisions(
                catalogue_version, language_option_id, language_subtag, script_subtag,
                region_subtag, bcp47_tag, direction, native_supported, learning_supported,
                target_supported, requires_script_selection, localized_name_key, autonym_nfc)
             VALUES ({VERSION}, '{OPTION_A}', 'en', NULL, NULL, 'en',
                     'ltr', true, true, true, false, 'name.en', 'en')"
        ),
    )
    .await?;

    // Draft option UPDATE OK.
    admin_exec(
        &pool,
        &format!(
            "UPDATE language_profile.language_option_revisions
             SET autonym_nfc = 'en-draft-fix'
             WHERE catalogue_version = {VERSION} AND language_option_id = '{OPTION_A}'"
        ),
    )
    .await?;

    // Draft option DELETE OK.
    admin_exec(
        &pool,
        &format!(
            "DELETE FROM language_profile.language_option_revisions
             WHERE catalogue_version = {VERSION} AND language_option_id = '{OPTION_A}'"
        ),
    )
    .await?;

    // Re-insert so activation has a published option to protect below.
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO language_profile.language_option_revisions(
                catalogue_version, language_option_id, language_subtag, script_subtag,
                region_subtag, bcp47_tag, direction, native_supported, learning_supported,
                target_supported, requires_script_selection, localized_name_key, autonym_nfc)
             VALUES ({VERSION}, '{OPTION_A}', 'en', NULL, NULL, 'en',
                     'ltr', true, true, true, false, 'name.en', 'en')"
        ),
    )
    .await?;

    admin_exec(
        &pool,
        &format!(
            "UPDATE language_profile.language_catalogue_versions
             SET status = 'active', published_at = now()
             WHERE catalogue_version = {VERSION}"
        ),
    )
    .await?;

    // After activate: INSERT option fails.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO language_profile.language_option_revisions(
                    catalogue_version, language_option_id, language_subtag, script_subtag,
                    region_subtag, bcp47_tag, direction, native_supported, learning_supported,
                    target_supported, requires_script_selection, localized_name_key, autonym_nfc)
                 VALUES ({VERSION}, '{OPTION_B}', 'fr', NULL, NULL, 'fr',
                         'ltr', true, true, true, false, 'name.fr', 'fr')"
            )
        )
        .await
    );

    // UPDATE published option fails.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "UPDATE language_profile.language_option_revisions
                 SET autonym_nfc = 'active-change'
                 WHERE catalogue_version = {VERSION} AND language_option_id = '{OPTION_A}'"
            )
        )
        .await
    );

    // DELETE published option fails.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "DELETE FROM language_profile.language_option_revisions
                 WHERE catalogue_version = {VERSION} AND language_option_id = '{OPTION_A}'"
            )
        )
        .await
    );

    admin_exec(
        &pool,
        &format!(
            "UPDATE language_profile.language_catalogue_versions
             SET status = 'retired'
             WHERE catalogue_version = {VERSION}"
        ),
    )
    .await?;

    // After retire: same INSERT/UPDATE/DELETE failures.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO language_profile.language_option_revisions(
                    catalogue_version, language_option_id, language_subtag, script_subtag,
                    region_subtag, bcp47_tag, direction, native_supported, learning_supported,
                    target_supported, requires_script_selection, localized_name_key, autonym_nfc)
                 VALUES ({VERSION}, '{OPTION_B}', 'fr', NULL, NULL, 'fr',
                         'ltr', true, true, true, false, 'name.fr', 'fr')"
            )
        )
        .await
    );
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "UPDATE language_profile.language_option_revisions
                 SET autonym_nfc = 'retired-change'
                 WHERE catalogue_version = {VERSION} AND language_option_id = '{OPTION_A}'"
            )
        )
        .await
    );
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "DELETE FROM language_profile.language_option_revisions
                 WHERE catalogue_version = {VERSION} AND language_option_id = '{OPTION_A}'"
            )
        )
        .await
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_onboarding_session_document_assignment_bindings() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_bindings").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;

    const GROUP: u32 = 0x13;
    let user_a = tid(GROUP, 1);
    let user_b = tid(GROUP, 2);
    let session = tid(GROUP, 3);
    let correlation = tid(GROUP, 4);
    let other_correlation = tid(GROUP, 5);
    let assignment_a = tid(GROUP, 6);
    let assignment_b = tid(GROUP, 7);

    admin_exec(
        &pool,
        &format!(
            "INSERT INTO onboarding.onboarding_sessions(
                onboarding_session_id, product_user_id, correlation_id, status, created_at, expires_at)
             VALUES ('{session}', '{user_a}', '{correlation}', 'open', now(), now() + interval '1 day')"
        ),
    )
    .await?;

    replace_seeded_experiment_v1_active(&pool).await?;

    admin_exec(
        &pool,
        &format!(
            "INSERT INTO onboarding.experiment_assignments(
                assignment_id, product_user_id, experiment_id, experiment_version, variant,
                bucket, assignment_rule_version, eligibility_policy_version, assigned_at)
             VALUES ('{assignment_a}', '{user_a}', 'language-profile-onboarding-layout', 1, 'guided',
                     1, 'v1', 'v1', now())"
        ),
    )
    .await?;
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO onboarding.experiment_assignments(
                assignment_id, product_user_id, experiment_id, experiment_version, variant,
                bucket, assignment_rule_version, eligibility_policy_version, assigned_at)
             VALUES ('{assignment_b}', '{user_b}', 'language-profile-onboarding-layout', 1, 'compact',
                     2, 'v1', 'v1', now())"
        ),
    )
    .await?;

    // Baseline: fully matching issued document succeeds.
    seed_issued_document(
        &pool,
        &tid(GROUP, 100),
        &session,
        &user_a,
        &tid(GROUP, 200),
        &correlation,
        &assignment_a,
        1,
        "guided",
        &tid(GROUP, 300),
    )
    .await?;

    // Document with wrong product_user_id vs session rejected.
    assert!(
        seed_issued_document(
            &pool,
            &tid(GROUP, 101),
            &session,
            &user_b,
            &tid(GROUP, 201),
            &correlation,
            &assignment_b,
            1,
            "compact",
            &tid(GROUP, 301),
        )
        .await
        .is_err()
    );

    // Document with wrong correlation_id rejected.
    assert!(
        seed_issued_document(
            &pool,
            &tid(GROUP, 102),
            &session,
            &user_a,
            &tid(GROUP, 202),
            &other_correlation,
            &assignment_a,
            1,
            "guided",
            &tid(GROUP, 302),
        )
        .await
        .is_err()
    );

    // Document assignment belonging to another user rejected (session/correlation match
    // user_a, but the assignment referenced was issued to user_b).
    assert!(
        seed_issued_document(
            &pool,
            &tid(GROUP, 103),
            &session,
            &user_a,
            &tid(GROUP, 203),
            &correlation,
            &assignment_b,
            1,
            "compact",
            &tid(GROUP, 303),
        )
        .await
        .is_err()
    );

    // Document assignment with a mismatched experiment_version rejected.
    assert!(
        seed_issued_document(
            &pool,
            &tid(GROUP, 104),
            &session,
            &user_a,
            &tid(GROUP, 204),
            &correlation,
            &assignment_a,
            2,
            "guided",
            &tid(GROUP, 304),
        )
        .await
        .is_err()
    );

    // Document assignment with a mismatched variant rejected.
    assert!(
        seed_issued_document(
            &pool,
            &tid(GROUP, 105),
            &session,
            &user_a,
            &tid(GROUP, 205),
            &correlation,
            &assignment_a,
            1,
            "compact",
            &tid(GROUP, 305),
        )
        .await
        .is_err()
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_event_assignment_matches_resolved_document() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_event_assignment").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;

    const GROUP: u32 = 0x18;
    const EXPERIMENT_ID: &str = "language-profile-onboarding-layout";

    let user_a = tid(GROUP, 1);
    let user_b = tid(GROUP, 2);
    let session = tid(GROUP, 3);
    let correlation = tid(GROUP, 4);
    let operation_assigned = tid(GROUP, 5);
    let operation_unassigned = tid(GROUP, 6);
    // assignment_a: user_a @ experiment v1 (matches the issued document below).
    let assignment_a = tid(GROUP, 7);
    // assignment_b: user_b @ experiment v1 (a real assignment, but the wrong owner).
    let assignment_b = tid(GROUP, 8);
    // assignment_c: user_a @ experiment v2 (a real assignment, but the wrong version).
    let assignment_c = tid(GROUP, 9);
    let timing_anchor = tid(GROUP, 10);
    let document_assigned = tid(GROUP, 11);
    let document_unassigned = tid(GROUP, 12);

    replace_seeded_experiment_v1_active(&pool).await?;
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO onboarding.experiment_configurations(
                experiment_id, experiment_version, status, guided_weight_bps, compact_weight_bps,
                assignment_rule_version, outcome_window, review_window, updated_at)
             VALUES ('{EXPERIMENT_ID}', 2, 'draft', 5000, 5000, 'v1',
                     interval '24 hours', interval '90 days', now())"
        ),
    )
    .await?;

    seed_open_session(&pool, &session, &user_a, &correlation).await?;

    for (assignment, owner, version, bucket) in [
        (&assignment_a, &user_a, 1, 1),
        (&assignment_b, &user_b, 1, 2),
        (&assignment_c, &user_a, 2, 3),
    ] {
        admin_exec(
            &pool,
            &format!(
                "INSERT INTO onboarding.experiment_assignments(
                    assignment_id, product_user_id, experiment_id, experiment_version, variant,
                    bucket, assignment_rule_version, eligibility_policy_version, assigned_at)
                 VALUES ('{assignment}', '{owner}', '{EXPERIMENT_ID}', {version}, 'guided',
                         {bucket}, 'v1', 'v1', now())"
            ),
        )
        .await?;
    }

    // The resolved document actually held by the session: issued to user_a, bound to
    // assignment_a / experiment_version 1.
    seed_issued_document(
        &pool,
        &document_assigned,
        &session,
        &user_a,
        &operation_assigned,
        &correlation,
        &assignment_a,
        1,
        "guided",
        &timing_anchor,
    )
    .await?;

    // An issued document with no experiment assignment at all (e.g. the default guided
    // path when no experiment is running): assignment/timing columns are all NULL per the
    // `screen_document_resolutions_assignment_bundle_chk` CHECK.
    // Distinct from document_id while remaining a syntactically valid UUIDv4.
    let binding_unassigned = format!("b{}", &document_unassigned[1..]);
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO onboarding.screen_document_resolutions(
                document_id, onboarding_session_id, product_user_id, operation_id, correlation_id,
                account_binding_id, capabilities_digest, capability_rule_version, resolution_state,
                schema_version, document_version, catalogue_version, presentation_locale, direction,
                required_component_manifest, document_digest, created_at, issued_at, expires_at)
             VALUES ('{document_unassigned}', '{session}', '{user_a}', '{operation_unassigned}', '{correlation}',
                     '{binding_unassigned}', decode(repeat('11', 32), 'hex'), 'v1', 'issued',
                     '1', 1, 1, 'en', 'ltr',
                     '{{}}'::jsonb, decode(repeat('22', 32), 'hex'), now(), now(), now() + interval '1 hour')"
        ),
    )
    .await?;

    // Assigned event for the unassigned issued document is rejected: the composite
    // document-assignment FK has no row keyed by (document, session, user, correlation,
    // assignment_a, 1) because document_unassigned's own key uses NULLs there.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.onboarding_event_ingestions(
                    event_id, product_user_id, onboarding_session_id, document_id, event_type,
                    schema_version, correlation_id, platform, application_version,
                    canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
                    occurred_at, received_at, assignment_id, experiment_id, experiment_version,
                    ingestion_result, created_at)
                 VALUES ('{}', '{user_a}', '{session}', '{document_unassigned}',
                         'experiment_variant_rendered', 1, '{correlation}', 'web', '1.0.0',
                         decode(repeat('66', 32), 'hex'), 'k1', 'v1', now(), now(),
                         '{assignment_a}', '{EXPERIMENT_ID}', 1, 'recorded', now())",
                tid(GROUP, 20)
            )
        )
        .await
    );

    // Event assignment different from the document's assignment is rejected: assignment_b
    // is a real assignment, but it belongs to user_b, not user_a.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.onboarding_event_ingestions(
                    event_id, product_user_id, onboarding_session_id, document_id, event_type,
                    schema_version, correlation_id, platform, application_version,
                    canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
                    occurred_at, received_at, assignment_id, experiment_id, experiment_version,
                    ingestion_result, created_at)
                 VALUES ('{}', '{user_a}', '{session}', '{document_assigned}',
                         'experiment_variant_rendered', 1, '{correlation}', 'web', '1.0.0',
                         decode(repeat('66', 32), 'hex'), 'k1', 'v1', now(), now(),
                         '{assignment_b}', '{EXPERIMENT_ID}', 1, 'recorded', now())",
                tid(GROUP, 21)
            )
        )
        .await
    );

    // Event experiment_version different from the document's is rejected: assignment_c is
    // a real assignment for user_a at version 2, but document_assigned was issued at
    // version 1, so the composite document-assignment FK has no matching row.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.onboarding_event_ingestions(
                    event_id, product_user_id, onboarding_session_id, document_id, event_type,
                    schema_version, correlation_id, platform, application_version,
                    canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
                    occurred_at, received_at, assignment_id, experiment_id, experiment_version,
                    ingestion_result, created_at)
                 VALUES ('{}', '{user_a}', '{session}', '{document_assigned}',
                         'experiment_variant_rendered', 1, '{correlation}', 'web', '1.0.0',
                         decode(repeat('66', 32), 'hex'), 'k1', 'v1', now(), now(),
                         '{assignment_c}', '{EXPERIMENT_ID}', 2, 'recorded', now())",
                tid(GROUP, 22)
            )
        )
        .await
    );

    // Event owner/session/correlation mismatch against the resolved document is rejected.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.onboarding_event_ingestions(
                    event_id, product_user_id, onboarding_session_id, document_id, event_type,
                    schema_version, correlation_id, platform, application_version,
                    canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
                    occurred_at, received_at, ingestion_result, created_at)
                 VALUES ('{}', '{user_b}', '{session}', '{document_assigned}',
                         'experiment_variant_rendered', 1, '{correlation}', 'web', '1.0.0',
                         decode(repeat('66', 32), 'hex'), 'k1', 'v1', now(), now(),
                         'recorded', now())",
                tid(GROUP, 23)
            )
        )
        .await
    );

    // Correctly matching issued document + assigned event succeeds.
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO onboarding.onboarding_event_ingestions(
                event_id, product_user_id, onboarding_session_id, document_id, event_type,
                schema_version, correlation_id, platform, application_version,
                canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
                occurred_at, received_at, assignment_id, experiment_id, experiment_version,
                ingestion_result, created_at)
             VALUES ('{}', '{user_a}', '{session}', '{document_assigned}',
                     'experiment_variant_rendered', 1, '{correlation}', 'web', '1.0.0',
                     decode(repeat('66', 32), 'hex'), 'k1', 'v1', now(), now(),
                     '{assignment_a}', '{EXPERIMENT_ID}', 1, 'recorded', now())",
            tid(GROUP, 24)
        ),
    )
    .await?;

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_counted_event_exposure_consistency() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_exposure").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;

    const GROUP: u32 = 0x14;
    const EXPERIMENT_ID: &str = "language-profile-onboarding-layout";
    const CANONICAL_AT: &str = "2030-01-01 00:00:00+00";
    const OTHER_CANONICAL_AT: &str = "2030-01-02 00:00:00+00";

    let user = tid(GROUP, 1);
    let session = tid(GROUP, 2);
    let other_session = tid(GROUP, 3);
    let correlation = tid(GROUP, 4);
    let document = tid(GROUP, 5);
    let other_document = tid(GROUP, 6);
    let operation = tid(GROUP, 7);
    let assignment = tid(GROUP, 8);
    let timing_anchor = tid(GROUP, 9);
    let event = tid(GROUP, 10);
    let event_recorded = tid(GROUP, 11);
    let event_bad_binding = tid(GROUP, 12);
    let exposure_ok = tid(GROUP, 13);

    replace_seeded_experiment_v1_active(&pool).await?;

    admin_exec(
        &pool,
        &format!(
            "INSERT INTO onboarding.onboarding_sessions(
                onboarding_session_id, product_user_id, correlation_id, status, created_at, expires_at)
             VALUES ('{session}', '{user}', '{correlation}', 'open', now(), now() + interval '1 day')"
        ),
    )
    .await?;

    admin_exec(
        &pool,
        &format!(
            "INSERT INTO onboarding.experiment_assignments(
                assignment_id, product_user_id, experiment_id, experiment_version, variant,
                bucket, assignment_rule_version, eligibility_policy_version, assigned_at)
             VALUES ('{assignment}', '{user}', '{EXPERIMENT_ID}', 1, 'guided', 1, 'v1', 'v1', now())"
        ),
    )
    .await?;

    seed_issued_document(
        &pool,
        &document,
        &session,
        &user,
        &operation,
        &correlation,
        &assignment,
        1,
        "guided",
        &timing_anchor,
    )
    .await?;

    // Build the counted event and its matching counted exposure atomically.
    admin_exec(
        &pool,
        &format!(
            "BEGIN;
             INSERT INTO onboarding.onboarding_event_ingestions(
                 event_id, product_user_id, onboarding_session_id, document_id, event_type,
                 schema_version, correlation_id, platform, application_version,
                 canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
                 occurred_at, received_at, assignment_id, experiment_id, experiment_version,
                 ingestion_result, canonical_exposure_at, created_at)
             VALUES ('{event}', '{user}', '{session}', '{document}', 'experiment_variant_rendered',
                     1, '{correlation}', 'web', '1.0.0', decode(repeat('66', 32), 'hex'), 'k1', 'v1',
                     now(), now(), '{assignment}', '{EXPERIMENT_ID}', 1,
                     'counted', '{CANONICAL_AT}'::timestamptz, now());
             INSERT INTO onboarding.counted_exposures(
                 counted_exposure_id, product_user_id, experiment_id, experiment_version,
                 assignment_id, event_id, onboarding_session_id, document_id, variant,
                 canonical_exposure_at, received_at, timing_mode, timing_rule_version)
             VALUES ('{exposure_ok}', '{user}', '{EXPERIMENT_ID}', 1,
                     '{assignment}', '{event}', '{session}', '{document}', 'guided',
                     '{CANONICAL_AT}'::timestamptz, now(), 'online_received', 'v1');
             COMMIT;"
        ),
    )
    .await?;

    // A recorded (non-counted) event with the same identity bundle but no
    // canonical_exposure_at can never satisfy the composite exposure FK.
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO onboarding.onboarding_event_ingestions(
                event_id, product_user_id, onboarding_session_id, document_id, event_type,
                schema_version, correlation_id, platform, application_version,
                canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
                occurred_at, received_at, assignment_id, experiment_id, experiment_version,
                ingestion_result, created_at)
             VALUES ('{event_recorded}', '{user}', '{session}', '{document}',
                     'experiment_variant_rendered', 1, '{correlation}', 'web', '1.0.0',
                     decode(repeat('66', 32), 'hex'), 'k1', 'v1',
                     now(), now(), '{assignment}', '{EXPERIMENT_ID}', 1, 'recorded', now())"
        ),
    )
    .await?;

    // Reject: exposure referencing a recorded (not counted) event.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.counted_exposures(
                    counted_exposure_id, product_user_id, experiment_id, experiment_version,
                    assignment_id, event_id, onboarding_session_id, document_id, variant,
                    canonical_exposure_at, received_at, timing_mode, timing_rule_version)
                 VALUES ('{}', '{user}', '{EXPERIMENT_ID}', 1,
                         '{assignment}', '{event_recorded}', '{session}', '{document}', 'guided',
                         '{CANONICAL_AT}'::timestamptz, now(), 'online_received', 'v1')",
                tid(GROUP, 14)
            )
        )
        .await
    );

    // Reject: exposure with a different document than the matching counted event.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.counted_exposures(
                    counted_exposure_id, product_user_id, experiment_id, experiment_version,
                    assignment_id, event_id, onboarding_session_id, document_id, variant,
                    canonical_exposure_at, received_at, timing_mode, timing_rule_version)
                 VALUES ('{}', '{user}', '{EXPERIMENT_ID}', 1,
                         '{assignment}', '{event}', '{session}', '{other_document}', 'guided',
                         '{CANONICAL_AT}'::timestamptz, now(), 'online_received', 'v1')",
                tid(GROUP, 15)
            )
        )
        .await
    );

    // Reject: exposure with a different session than the matching counted event.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.counted_exposures(
                    counted_exposure_id, product_user_id, experiment_id, experiment_version,
                    assignment_id, event_id, onboarding_session_id, document_id, variant,
                    canonical_exposure_at, received_at, timing_mode, timing_rule_version)
                 VALUES ('{}', '{user}', '{EXPERIMENT_ID}', 1,
                         '{assignment}', '{event}', '{other_session}', '{document}', 'guided',
                         '{CANONICAL_AT}'::timestamptz, now(), 'online_received', 'v1')",
                tid(GROUP, 16)
            )
        )
        .await
    );

    // Reject: exposure with a different canonical_exposure_at than the matching event.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.counted_exposures(
                    counted_exposure_id, product_user_id, experiment_id, experiment_version,
                    assignment_id, event_id, onboarding_session_id, document_id, variant,
                    canonical_exposure_at, received_at, timing_mode, timing_rule_version)
                 VALUES ('{}', '{user}', '{EXPERIMENT_ID}', 1,
                         '{assignment}', '{event}', '{session}', '{document}', 'guided',
                         '{OTHER_CANONICAL_AT}'::timestamptz, now(), 'online_received', 'v1')",
                tid(GROUP, 17)
            )
        )
        .await
    );

    // Reject: event with an owner/session mismatch against the resolved document.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.onboarding_event_ingestions(
                    event_id, product_user_id, onboarding_session_id, document_id, event_type,
                    schema_version, correlation_id, platform, application_version,
                    canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
                    occurred_at, received_at, ingestion_result, created_at)
                 VALUES ('{event_bad_binding}', '{other_document}', '{session}', '{document}',
                         'experiment_variant_rendered', 1, '{correlation}', 'web', '1.0.0',
                         decode(repeat('66', 32), 'hex'), 'k1', 'v1', now(), now(), 'recorded', now())"
            )
        )
        .await
    );

    db.cleanup().await?;
    Ok(())
}

/// Shared fixture for the counted-event/counted-exposure bidirectional-atomicity suite:
/// an open session, an active experiment configuration/assignment, and an issued document
/// bound to that assignment. Returns the identifiers the caller needs to build the event
/// and exposure rows themselves (so each test can choose insertion order and success vs.
/// failure independently).
struct CountedFixture {
    user: String,
    session: String,
    correlation: String,
    document: String,
    assignment: String,
}

async fn seed_counted_fixture(pool: &PgPool, group: u32) -> Result<CountedFixture> {
    const EXPERIMENT_ID: &str = "language-profile-onboarding-layout";
    let user = tid(group, 1);
    let session = tid(group, 2);
    let correlation = tid(group, 3);
    let document = tid(group, 4);
    let operation = tid(group, 5);
    let assignment = tid(group, 6);
    let timing_anchor = tid(group, 7);

    replace_seeded_experiment_v1_active(pool).await?;

    seed_open_session(pool, &session, &user, &correlation).await?;

    admin_exec(
        pool,
        &format!(
            "INSERT INTO onboarding.experiment_assignments(
                assignment_id, product_user_id, experiment_id, experiment_version, variant,
                bucket, assignment_rule_version, eligibility_policy_version, assigned_at)
             VALUES ('{assignment}', '{user}', '{EXPERIMENT_ID}', 1, 'guided', 1, 'v1', 'v1', now())"
        ),
    )
    .await?;

    seed_issued_document(
        pool,
        &document,
        &session,
        &user,
        &operation,
        &correlation,
        &assignment,
        1,
        "guided",
        &timing_anchor,
    )
    .await?;

    Ok(CountedFixture {
        user,
        session,
        correlation,
        document,
        assignment,
    })
}

#[tokio::test]
async fn profile_postgres_counted_event_and_exposure_commit_together() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_counted_together").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;

    const GROUP: u32 = 0x19;
    const EXPERIMENT_ID: &str = "language-profile-onboarding-layout";
    const CANONICAL_AT: &str = "2030-02-01 00:00:00+00";

    let fixture = seed_counted_fixture(&pool, GROUP).await?;
    let event = tid(GROUP, 10);
    let exposure = tid(GROUP, 11);
    let CountedFixture {
        user,
        session,
        correlation,
        document,
        assignment,
    } = fixture;

    // BEGIN; INSERT counted event; INSERT matching exposure; COMMIT succeeds regardless of
    // insertion order, because both cross-checking triggers/FKs are DEFERRABLE INITIALLY
    // DEFERRED and only run at COMMIT.
    admin_exec(
        &pool,
        &format!(
            "BEGIN;
             INSERT INTO onboarding.onboarding_event_ingestions(
                 event_id, product_user_id, onboarding_session_id, document_id, event_type,
                 schema_version, correlation_id, platform, application_version,
                 canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
                 occurred_at, received_at, assignment_id, experiment_id, experiment_version,
                 ingestion_result, canonical_exposure_at, created_at)
             VALUES ('{event}', '{user}', '{session}', '{document}', 'experiment_variant_rendered',
                     1, '{correlation}', 'web', '1.0.0', decode(repeat('66', 32), 'hex'), 'k1', 'v1',
                     now(), now(), '{assignment}', '{EXPERIMENT_ID}', 1,
                     'counted', '{CANONICAL_AT}'::timestamptz, now());
             INSERT INTO onboarding.counted_exposures(
                 counted_exposure_id, product_user_id, experiment_id, experiment_version,
                 assignment_id, event_id, onboarding_session_id, document_id, variant,
                 canonical_exposure_at, received_at, timing_mode, timing_rule_version)
             VALUES ('{exposure}', '{user}', '{EXPERIMENT_ID}', 1,
                     '{assignment}', '{event}', '{session}', '{document}', 'guided',
                     '{CANONICAL_AT}'::timestamptz, now(), 'online_received', 'v1');
             COMMIT;"
        ),
    )
    .await?;

    let event_count: i64 = scalar_i64(
        &pool,
        &format!(
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_event_ingestions
             WHERE event_id = '{event}'"
        ),
    )
    .await?;
    assert_eq!(event_count, 1);
    let exposure_count: i64 = scalar_i64(
        &pool,
        &format!(
            "SELECT COUNT(*)::bigint FROM onboarding.counted_exposures
             WHERE counted_exposure_id = '{exposure}'"
        ),
    )
    .await?;
    assert_eq!(exposure_count, 1);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_counted_event_without_exposure_is_rejected() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("mig_counted_event_only")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;

    const GROUP: u32 = 0x1a;
    const EXPERIMENT_ID: &str = "language-profile-onboarding-layout";
    const CANONICAL_AT: &str = "2030-02-02 00:00:00+00";

    let fixture = seed_counted_fixture(&pool, GROUP).await?;
    let event = tid(GROUP, 10);
    let CountedFixture {
        user,
        session,
        correlation,
        document,
        assignment,
    } = fixture;

    // BEGIN; INSERT counted event only; COMMIT fails: the deferred
    // `onboarding_event_ingestions_counted_exposure_trg` requires exactly one matching
    // counted_exposure row, and none exists in this transaction.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "BEGIN;
                 INSERT INTO onboarding.onboarding_event_ingestions(
                     event_id, product_user_id, onboarding_session_id, document_id, event_type,
                     schema_version, correlation_id, platform, application_version,
                     canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
                     occurred_at, received_at, assignment_id, experiment_id, experiment_version,
                     ingestion_result, canonical_exposure_at, created_at)
                 VALUES ('{event}', '{user}', '{session}', '{document}', 'experiment_variant_rendered',
                         1, '{correlation}', 'web', '1.0.0', decode(repeat('66', 32), 'hex'), 'k1', 'v1',
                         now(), now(), '{assignment}', '{EXPERIMENT_ID}', 1,
                         'counted', '{CANONICAL_AT}'::timestamptz, now());
                 COMMIT;"
            )
        )
        .await
    );

    // The whole transaction rolled back: the counted event never persisted.
    let event_count: i64 = scalar_i64(
        &pool,
        &format!(
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_event_ingestions
             WHERE event_id = '{event}'"
        ),
    )
    .await?;
    assert_eq!(event_count, 0);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_counted_exposure_before_event_is_supported() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("mig_counted_exposure_first")
        .await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;

    const GROUP: u32 = 0x1b;
    const EXPERIMENT_ID: &str = "language-profile-onboarding-layout";
    const CANONICAL_AT: &str = "2030-02-03 00:00:00+00";

    let fixture = seed_counted_fixture(&pool, GROUP).await?;
    let event = tid(GROUP, 10);
    let exposure = tid(GROUP, 11);
    let CountedFixture {
        user,
        session,
        correlation,
        document,
        assignment,
    } = fixture;

    // BEGIN; INSERT counted exposure; INSERT matching counted event; COMMIT succeeds: the
    // exposure's own FK to onboarding_event_ingestions and the event's deferred trigger
    // requiring a matching exposure are both DEFERRABLE INITIALLY DEFERRED, so the
    // exposure-first ordering is supported symmetrically with the event-first ordering.
    admin_exec(
        &pool,
        &format!(
            "BEGIN;
             INSERT INTO onboarding.counted_exposures(
                 counted_exposure_id, product_user_id, experiment_id, experiment_version,
                 assignment_id, event_id, onboarding_session_id, document_id, variant,
                 canonical_exposure_at, received_at, timing_mode, timing_rule_version)
             VALUES ('{exposure}', '{user}', '{EXPERIMENT_ID}', 1,
                     '{assignment}', '{event}', '{session}', '{document}', 'guided',
                     '{CANONICAL_AT}'::timestamptz, now(), 'online_received', 'v1');
             INSERT INTO onboarding.onboarding_event_ingestions(
                 event_id, product_user_id, onboarding_session_id, document_id, event_type,
                 schema_version, correlation_id, platform, application_version,
                 canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
                 occurred_at, received_at, assignment_id, experiment_id, experiment_version,
                 ingestion_result, canonical_exposure_at, created_at)
             VALUES ('{event}', '{user}', '{session}', '{document}', 'experiment_variant_rendered',
                     1, '{correlation}', 'web', '1.0.0', decode(repeat('66', 32), 'hex'), 'k1', 'v1',
                     now(), now(), '{assignment}', '{EXPERIMENT_ID}', 1,
                     'counted', '{CANONICAL_AT}'::timestamptz, now());
             COMMIT;"
        ),
    )
    .await?;

    let event_count: i64 = scalar_i64(
        &pool,
        &format!(
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_event_ingestions
             WHERE event_id = '{event}'"
        ),
    )
    .await?;
    assert_eq!(event_count, 1);
    let exposure_count: i64 = scalar_i64(
        &pool,
        &format!(
            "SELECT COUNT(*)::bigint FROM onboarding.counted_exposures
             WHERE counted_exposure_id = '{exposure}'"
        ),
    )
    .await?;
    assert_eq!(exposure_count, 1);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_start_exit_session_requirement() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_start_exit").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;

    const GROUP: u32 = 0x15;
    let user = tid(GROUP, 1);
    let session = tid(GROUP, 2);
    let correlation = tid(GROUP, 3);
    let document = tid(GROUP, 4);
    let operation = tid(GROUP, 5);

    seed_open_session(&pool, &session, &user, &correlation).await?;
    seed_draft_document(&pool, &document, &session, &user, &operation, &correlation).await?;

    let event_start = tid(GROUP, 10);
    let event_start_2 = tid(GROUP, 11);
    let event_exit = tid(GROUP, 12);
    let event_exit_2 = tid(GROUP, 13);
    let event_val_1 = tid(GROUP, 14);
    let event_val_2 = tid(GROUP, 15);

    for (event, event_type) in [
        (&event_start, "onboarding_started"),
        (&event_start_2, "onboarding_started"),
        (&event_exit, "onboarding_exited"),
        (&event_exit_2, "onboarding_exited"),
        (&event_val_1, "validation_error"),
        (&event_val_2, "validation_error"),
    ] {
        seed_recorded_event(
            &pool,
            event,
            &user,
            &session,
            &document,
            &correlation,
            event_type,
        )
        .await?;
    }

    // Start with null session rejected.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.onboarding_product_facts(
                    fact_id, fact_type, natural_key_digest, product_user_id, event_id,
                    onboarding_session_id, occurred_at, received_at)
                 VALUES ('{}', 'start', decode(repeat('a1', 32), 'hex'), '{user}', '{event_start}',
                         NULL, now(), now())",
                tid(GROUP, 20)
            )
        )
        .await
    );

    // Exit with null session rejected.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.onboarding_product_facts(
                    fact_id, fact_type, natural_key_digest, product_user_id, event_id,
                    onboarding_session_id, occurred_at, received_at)
                 VALUES ('{}', 'exit', decode(repeat('a2', 32), 'hex'), '{user}', '{event_exit}',
                         NULL, now(), now())",
                tid(GROUP, 21)
            )
        )
        .await
    );

    // One start + one exit accepted.
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO onboarding.onboarding_product_facts(
                fact_id, fact_type, natural_key_digest, product_user_id, event_id,
                onboarding_session_id, occurred_at, received_at)
             VALUES ('{}', 'start', decode(repeat('a3', 32), 'hex'), '{user}', '{event_start}',
                     '{session}', now(), now())",
            tid(GROUP, 22)
        ),
    )
    .await?;
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO onboarding.onboarding_product_facts(
                fact_id, fact_type, natural_key_digest, product_user_id, event_id,
                onboarding_session_id, occurred_at, received_at)
             VALUES ('{}', 'exit', decode(repeat('a4', 32), 'hex'), '{user}', '{event_exit}',
                     '{session}', now(), now())",
            tid(GROUP, 23)
        ),
    )
    .await?;

    // Duplicate start rejected.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.onboarding_product_facts(
                    fact_id, fact_type, natural_key_digest, product_user_id, event_id,
                    onboarding_session_id, occurred_at, received_at)
                 VALUES ('{}', 'start', decode(repeat('a5', 32), 'hex'), '{user}', '{event_start_2}',
                         '{session}', now(), now())",
                tid(GROUP, 24)
            )
        )
        .await
    );

    // Duplicate exit rejected.
    assert!(
        admin_exec_err(
            &pool,
            &format!(
                "INSERT INTO onboarding.onboarding_product_facts(
                    fact_id, fact_type, natural_key_digest, product_user_id, event_id,
                    onboarding_session_id, occurred_at, received_at)
                 VALUES ('{}', 'exit', decode(repeat('a6', 32), 'hex'), '{user}', '{event_exit_2}',
                         '{session}', now(), now())",
                tid(GROUP, 25)
            )
        )
        .await
    );

    // Multiple validation facts with distinct event_ids accepted.
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO onboarding.onboarding_product_facts(
                fact_id, fact_type, natural_key_digest, product_user_id, event_id,
                onboarding_session_id, occurred_at, received_at)
             VALUES ('{}', 'validation', decode(repeat('a7', 32), 'hex'), '{user}', '{event_val_1}',
                     '{session}', now(), now())",
            tid(GROUP, 26)
        ),
    )
    .await?;
    admin_exec(
        &pool,
        &format!(
            "INSERT INTO onboarding.onboarding_product_facts(
                fact_id, fact_type, natural_key_digest, product_user_id, event_id,
                onboarding_session_id, occurred_at, received_at)
             VALUES ('{}', 'validation', decode(repeat('a8', 32), 'hex'), '{user}', '{event_val_2}',
                     '{session}', now(), now())",
            tid(GROUP, 27)
        ),
    )
    .await?;

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_deletion_and_lifecycle_compatible() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_retention").await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    seed_catalogue_with_options(&admin, 1).await?;

    const GROUP: u32 = 0x16;
    let user = tid(GROUP, 1);
    let language_set = tid(GROUP, 2);
    let operation = tid(GROUP, 3);
    let session = tid(GROUP, 4);
    let correlation = tid(GROUP, 5);
    let document = tid(GROUP, 6);
    let doc_operation = tid(GROUP, 7);
    let event = tid(GROUP, 8);
    let fact = tid(GROUP, 9);

    admin_exec(
        &admin,
        &format!(
            "INSERT INTO language_profile.language_profiles(
                product_user_id, account_binding_id, active_language_set_id,
                active_version, updated_at)
             VALUES ('{user}', '{}', NULL, 0, now())",
            tid(GROUP, 50)
        ),
    )
    .await?;
    admin_exec(
        &admin,
        &format!(
            "BEGIN;
             INSERT INTO language_profile.language_sets(
                language_set_id, product_user_id, version, native_option_id, learning_option_id,
                catalogue_version, normalization_rule_version, accepted_operation_id, created_at)
             VALUES ('{language_set}', '{user}', 1,
                     'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',
                     'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb',
                     1, 'v1', '{operation}', now());
             INSERT INTO language_profile.language_set_targets(language_set_id, target_option_id)
             VALUES ('{language_set}', 'cccccccc-cccc-cccc-cccc-cccccccccccc');
             COMMIT;"
        ),
    )
    .await?;

    seed_open_session(&admin, &session, &user, &correlation).await?;
    seed_draft_document(
        &admin,
        &document,
        &session,
        &user,
        &doc_operation,
        &correlation,
    )
    .await?;
    seed_recorded_event(
        &admin,
        &event,
        &user,
        &session,
        &document,
        &correlation,
        "onboarding_started",
    )
    .await?;
    admin_exec(
        &admin,
        &format!(
            "INSERT INTO onboarding.onboarding_product_facts(
                fact_id, fact_type, natural_key_digest, product_user_id, event_id,
                onboarding_session_id, occurred_at, received_at)
             VALUES ('{fact}', 'start', decode(repeat('b1', 32), 'hex'), '{user}', '{event}',
                     '{session}', now(), now())"
        ),
    )
    .await?;

    let logins = create_capability_logins(&admin, db.name()).await?;
    let profile = connect_as(&role_url(
        &db.database_url(),
        &logins.profile_login,
        &logins.profile_pw,
    )?)
    .await?;
    let onboarding = connect_as(&role_url(
        &db.database_url(),
        &logins.onboarding_login,
        &logins.onboarding_pw,
    )?)
    .await?;

    // Runtime profile role cannot UPDATE immutable language_sets. DELETE is granted for
    // owner account deletion (T257); this fixture row is left in place so the migration
    // owner can still demonstrate cascade cleanup below.
    assert!(
        admin_exec_err(
            &profile,
            &format!(
                "UPDATE language_profile.language_sets SET version = 99 WHERE language_set_id = '{language_set}'"
            )
        )
        .await
    );

    // Runtime onboarding role cannot UPDATE append-only event/fact columns.
    // DELETE of owner personal-data rows is granted for account deletion (T261);
    // this fixture leaves the rows so the migration owner can still demonstrate
    // FK-ordered cleanup below.
    assert!(
        admin_exec_err(
            &onboarding,
            &format!(
                "UPDATE onboarding.onboarding_event_ingestions SET diagnostic_reason = 'x' WHERE event_id = '{event}'"
            )
        )
        .await
    );
    assert!(
        admin_exec_err(
            &onboarding,
            &format!(
                "UPDATE onboarding.onboarding_product_facts SET fact_type = 'exit' WHERE fact_id = '{fact}'"
            )
        )
        .await
    );

    // Migration owner deletes a non-active, non-referenced language set; targets cascade.
    admin_exec(
        &admin,
        &format!(
            "DELETE FROM language_profile.language_sets WHERE language_set_id = '{language_set}'"
        ),
    )
    .await?;
    let remaining_targets = scalar_i64(
        &admin,
        &format!(
            "SELECT COUNT(*)::bigint FROM language_profile.language_set_targets
             WHERE language_set_id = '{language_set}'"
        ),
    )
    .await?;
    assert_eq!(remaining_targets, 0);

    // Migration owner deletes representative onboarding history (fact before event, per
    // the FK RESTRICT ordering). Catalogue publication history is never touched here.
    admin_exec(
        &admin,
        &format!("DELETE FROM onboarding.onboarding_product_facts WHERE fact_id = '{fact}'"),
    )
    .await?;
    admin_exec(
        &admin,
        &format!("DELETE FROM onboarding.onboarding_event_ingestions WHERE event_id = '{event}'"),
    )
    .await?;

    let remaining_catalogue = scalar_i64(
        &admin,
        "SELECT COUNT(*)::bigint FROM language_profile.language_catalogue_versions",
    )
    .await?;
    assert!(remaining_catalogue > 0);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_column_level_update_denial() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_column_grants").await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;

    const GROUP: u32 = 0x17;
    let principal = tid(GROUP, 1);
    let user = tid(GROUP, 2);
    let operation = tid(GROUP, 3);
    let session = tid(GROUP, 4);
    let correlation = tid(GROUP, 5);
    let document = tid(GROUP, 6);
    let other_user = tid(GROUP, 7);
    let other_operation = tid(GROUP, 8);
    let other_document = tid(GROUP, 9);
    let other_correlation = tid(GROUP, 10);
    let other_binding = tid(GROUP, 11);
    let audit = tid(GROUP, 12);
    let profile_audit = tid(GROUP, 13);

    admin_exec(
        &admin,
        &format!(
            "INSERT INTO identity_access.policy_principals(
                policy_principal_id, issuer, subject, source_version, created_at, updated_at)
             VALUES ('{principal}', 'https://securetoken.google.com/demo', 'subject-col', 'v1', now(), now())"
        ),
    )
    .await?;
    admin_exec(
        &admin,
        &format!(
            "INSERT INTO identity_access.account_policy_states(
                policy_principal_id, lifecycle_status, product_access, required_consent,
                adult_experiment_eligibility, policy_version, decided_at, valid_until, updated_at)
             VALUES ('{principal}', 'active', 'allowed', 'satisfied', 'unknown', 'policy-v1',
                     now(), now() + interval '1 day', now())"
        ),
    )
    .await?;
    admin_exec(
        &admin,
        &format!(
            "INSERT INTO identity_access.product_users(product_user_id, created_at)
             VALUES ('{user}', now())"
        ),
    )
    .await?;
    admin_exec(
        &admin,
        &format!(
            "INSERT INTO identity_access.external_identity_mappings(
                mapping_id, policy_principal_id, product_user_id, created_at, mapping_rule_version)
             VALUES ('{other_user}', '{principal}', '{user}', now(), 'mapping-v1')"
        ),
    )
    .await?;
    admin_exec(
        &admin,
        &format!(
            "INSERT INTO identity_access.identity_audit_records(
                audit_id, occurred_at, category, outcome, reason, product_user_id,
                actor_kind, rule_version, details)
             VALUES ('{other_operation}', now(), 'mapping_creation', 'created', 'first_access',
                     '{user}', 'system', 'identity-audit-v1', '{{}}'::jsonb)"
        ),
    )
    .await?;

    admin_exec(
        &admin,
        "INSERT INTO identity_access.deleted_identity_tombstones(
            identity_digest, digest_key_id, blocked_until, created_at)
         VALUES (
            decode(repeat('17', 32), 'hex'),
            'synthetic-rearm-key-v1',
            TIMESTAMPTZ '2026-01-02 00:00:00+00',
            TIMESTAMPTZ '2026-01-01 00:00:00+00')",
    )
    .await?;

    admin_exec(
        &admin,
        &format!(
            "INSERT INTO language_profile.language_profiles(
                product_user_id, account_binding_id, active_language_set_id,
                active_version, updated_at)
             VALUES ('{user}', '{}', NULL, 0, now())",
            tid(GROUP, 50)
        ),
    )
    .await?;

    admin_exec(
        &admin,
        &format!(
            "INSERT INTO language_profile.profile_operations(
                operation_id, product_user_id, account_binding_id, onboarding_session_id,
                document_id, correlation_id, authorized_at, expires_at, state)
             VALUES ('{operation}', '{user}', '{}', '{session}', '{document}', '{correlation}',
                     now(), now() + interval '1 hour', 'authorized')",
            tid(GROUP, 50)
        ),
    )
    .await?;
    admin_exec(
        &admin,
        &format!(
            "INSERT INTO language_profile.profile_audit_records(
                audit_id, occurred_at, category, outcome, reason, product_user_id,
                operation_id, correlation_id, rule_version, details)
             VALUES ('{profile_audit}', now(), 'profile_change', 'accepted', 'profile_mutated',
                     '{user}', '{operation}', '{correlation}', 'profile-audit-v1', '{{}}'::jsonb)"
        ),
    )
    .await?;
    admin_exec(
        &admin,
        &format!(
            "INSERT INTO language_profile.operation_nonreuse_tombstones(
                operation_id, product_user_id, expired_at)
             VALUES ('{other_operation}', '{user}', now())"
        ),
    )
    .await?;

    admin_exec(
        &admin,
        &format!(
            "INSERT INTO onboarding.onboarding_sessions(
                onboarding_session_id, product_user_id, correlation_id, status, created_at, expires_at)
             VALUES ('{session}', '{user}', '{correlation}', 'open', now(), now() + interval '1 day')"
        ),
    )
    .await?;

    admin_exec(
        &admin,
        &format!(
            "INSERT INTO onboarding.screen_document_resolutions(
                document_id, onboarding_session_id, product_user_id, operation_id, correlation_id,
                capabilities_digest, capability_rule_version, resolution_state, created_at)
             VALUES ('{document}', '{session}', '{user}', '{operation}', '{correlation}',
                     decode(repeat('11', 32), 'hex'), 'v1', 'draft', now())"
        ),
    )
    .await?;
    admin_exec(
        &admin,
        &format!(
            "INSERT INTO onboarding.onboarding_audit_records(
                audit_id, occurred_at, category, outcome, reason, product_user_id,
                document_id, correlation_id, rule_version, details)
             VALUES ('{audit}', now(), 'data_deletion', 'completed', 'owner_deletion',
                     '{user}', '{document}', '{correlation}', 'onboarding-audit-v1', '{{}}'::jsonb)"
        ),
    )
    .await?;

    let logins = create_capability_logins(&admin, db.name()).await?;
    let identity = connect_as(&role_url(
        &db.database_url(),
        &logins.identity_login,
        &logins.identity_pw,
    )?)
    .await?;
    let profile = connect_as(&role_url(
        &db.database_url(),
        &logins.profile_login,
        &logins.profile_pw,
    )?)
    .await?;
    let onboarding = connect_as(&role_url(
        &db.database_url(),
        &logins.onboarding_login,
        &logins.onboarding_pw,
    )?)
    .await?;

    // identity: account-deletion de-identification columns are granted; PK remains forbidden.
    admin_exec(
        &identity,
        &format!(
            "UPDATE identity_access.policy_principals
                SET issuer = 'lewo.deleted-identity:{principal}',
                    subject = 'deidentified'
              WHERE policy_principal_id = '{principal}'"
        ),
    )
    .await?;
    assert!(
        admin_exec_err(
            &identity,
            &format!(
                "UPDATE identity_access.policy_principals SET policy_principal_id = '{other_user}' WHERE policy_principal_id = '{principal}'"
            )
        )
        .await
    );
    // identity: allowed column succeeds.
    admin_exec(
        &identity,
        &format!(
            "UPDATE identity_access.policy_principals SET source_version = 'v2' WHERE policy_principal_id = '{principal}'"
        ),
    )
    .await?;
    admin_exec(
        &identity,
        &format!(
            "DELETE FROM identity_access.external_identity_mappings WHERE product_user_id = '{user}'"
        ),
    )
    .await?;
    admin_exec(
        &identity,
        &format!(
            "UPDATE identity_access.identity_audit_records SET product_user_id = NULL WHERE product_user_id = '{user}'"
        ),
    )
    .await?;
    assert!(
        admin_exec_err(
            &identity,
            "UPDATE identity_access.identity_audit_records SET reason = 'x'",
        )
        .await,
        "identity runtime role must not update non-link audit columns"
    );
    admin_exec(
        &identity,
        "DELETE FROM identity_access.identity_audit_records",
    )
    .await?;
    assert!(
        admin_exec_err(
            &identity,
            &format!("DELETE FROM identity_access.product_users WHERE product_user_id = '{user}'"),
        )
        .await,
        "identity runtime role must not delete product_users"
    );

    // identity tombstone: only the authoritative protection boundary may be advanced.
    admin_exec(
        &identity,
        "UPDATE identity_access.deleted_identity_tombstones
            SET blocked_until = TIMESTAMPTZ '2026-01-03 00:00:00+00'
          WHERE identity_digest = decode(repeat('17', 32), 'hex')",
    )
    .await?;
    assert!(
        admin_exec_err(
            &identity,
            "UPDATE identity_access.deleted_identity_tombstones
                SET created_at = TIMESTAMPTZ '2025-12-31 00:00:00+00'
              WHERE identity_digest = decode(repeat('17', 32), 'hex')",
        )
        .await,
        "identity runtime role must not update tombstone created_at"
    );
    assert!(
        admin_exec_err(
            &identity,
            "UPDATE identity_access.deleted_identity_tombstones
                SET identity_digest = decode(repeat('18', 32), 'hex')
              WHERE identity_digest = decode(repeat('17', 32), 'hex')",
        )
        .await,
        "identity runtime role must not update tombstone identity_digest"
    );
    assert!(
        admin_exec_err(
            &identity,
            "UPDATE identity_access.deleted_identity_tombstones
                SET digest_key_id = 'synthetic-rearm-key-v2'
              WHERE identity_digest = decode(repeat('17', 32), 'hex')",
        )
        .await,
        "identity runtime role must not update tombstone digest_key_id"
    );
    let tombstone: (String, String, i64, i64) = sqlx::query_as(
        "SELECT encode(identity_digest, 'hex'),
                digest_key_id,
                (EXTRACT(EPOCH FROM blocked_until) * 1000000)::bigint,
                (EXTRACT(EPOCH FROM created_at) * 1000000)::bigint
           FROM identity_access.deleted_identity_tombstones
          WHERE identity_digest = decode(repeat('17', 32), 'hex')",
    )
    .fetch_one(&admin)
    .await?;
    assert_eq!(tombstone.0, "17".repeat(32));
    assert_eq!(tombstone.1, "synthetic-rearm-key-v1");
    assert_eq!(tombstone.2, 1_767_398_400_000_000);
    assert_eq!(tombstone.3, 1_767_225_600_000_000);

    admin_exec(
        &identity,
        "DELETE FROM identity_access.deleted_identity_tombstones
          WHERE identity_digest = decode(repeat('17', 32), 'hex')",
    )
    .await?;
    let remaining_tombstones = scalar_i64(
        &admin,
        "SELECT COUNT(*)::bigint FROM identity_access.deleted_identity_tombstones
          WHERE identity_digest = decode(repeat('17', 32), 'hex')",
    )
    .await?;
    assert_eq!(remaining_tombstones, 0);

    let column_privileges: (bool, bool, bool, bool, bool) = sqlx::query_as(
        "SELECT
            has_column_privilege(
                'lewo_identity_access',
                'identity_access.deleted_identity_tombstones',
                'blocked_until',
                'UPDATE'),
            has_column_privilege(
                'lewo_identity_access',
                'identity_access.deleted_identity_tombstones',
                'created_at',
                'UPDATE'),
            has_column_privilege(
                'lewo_identity_access',
                'identity_access.deleted_identity_tombstones',
                'identity_digest',
                'UPDATE'),
            has_column_privilege(
                'lewo_identity_access',
                'identity_access.deleted_identity_tombstones',
                'digest_key_id',
                'UPDATE'),
            has_table_privilege(
                'lewo_identity_access',
                'identity_access.deleted_identity_tombstones',
                'DELETE')",
    )
    .fetch_one(&admin)
    .await?;
    assert_eq!(column_privileges, (true, false, false, false, true));

    let deletion_privileges: (bool, bool, bool, bool, bool, bool, bool) = sqlx::query_as(
        "SELECT
            has_column_privilege(
                'lewo_identity_access',
                'identity_access.policy_principals',
                'issuer',
                'UPDATE'),
            has_column_privilege(
                'lewo_identity_access',
                'identity_access.policy_principals',
                'subject',
                'UPDATE'),
            has_column_privilege(
                'lewo_identity_access',
                'identity_access.policy_principals',
                'policy_principal_id',
                'UPDATE'),
            has_table_privilege(
                'lewo_identity_access',
                'identity_access.external_identity_mappings',
                'DELETE'),
            has_column_privilege(
                'lewo_identity_access',
                'identity_access.identity_audit_records',
                'product_user_id',
                'UPDATE'),
            has_table_privilege(
                'lewo_identity_access',
                'identity_access.identity_audit_records',
                'DELETE'),
            has_table_privilege(
                'lewo_identity_access',
                'identity_access.product_users',
                'DELETE')",
    )
    .fetch_one(&admin)
    .await?;
    assert_eq!(
        deletion_privileges,
        (true, true, false, true, true, true, false)
    );

    let profile_deletion_privileges: (bool, bool, bool, bool, bool, bool, bool, bool) =
        sqlx::query_as(
            "SELECT
            has_table_privilege(
                'lewo_language_profile',
                'language_profile.language_profiles',
                'DELETE'),
            has_table_privilege(
                'lewo_language_profile',
                'language_profile.language_sets',
                'DELETE'),
            has_table_privilege(
                'lewo_language_profile',
                'language_profile.profile_outbox',
                'DELETE'),
            has_column_privilege(
                'lewo_language_profile',
                'language_profile.profile_audit_records',
                'product_user_id',
                'UPDATE'),
            has_table_privilege(
                'lewo_language_profile',
                'language_profile.operation_nonreuse_tombstones',
                'DELETE'),
            has_column_privilege(
                'lewo_language_profile',
                'language_profile.language_profiles',
                'account_binding_id',
                'UPDATE'),
            has_table_privilege(
                'lewo_language_profile',
                'language_profile.profile_audit_records',
                'DELETE'),
            has_column_privilege(
                'lewo_language_profile',
                'language_profile.profile_operations',
                'account_binding_id',
                'UPDATE')",
        )
        .fetch_one(&admin)
        .await?;
    assert_eq!(
        profile_deletion_privileges,
        (true, true, true, true, false, false, true, false)
    );

    let onboarding_deletion_privileges: (
        bool,
        bool,
        bool,
        bool,
        bool,
        bool,
        bool,
        bool,
        bool,
        bool,
        bool,
        bool,
    ) = sqlx::query_as(
        "SELECT
            has_table_privilege(
                'lewo_onboarding',
                'onboarding.screen_document_resolutions',
                'DELETE'),
            has_table_privilege(
                'lewo_onboarding',
                'onboarding.onboarding_sessions',
                'DELETE'),
            has_table_privilege(
                'lewo_onboarding',
                'onboarding.experiment_assignments',
                'DELETE'),
            has_table_privilege(
                'lewo_onboarding',
                'onboarding.onboarding_event_ingestions',
                'DELETE'),
            has_table_privilege(
                'lewo_onboarding',
                'onboarding.onboarding_product_facts',
                'DELETE'),
            has_table_privilege(
                'lewo_onboarding',
                'onboarding.counted_exposures',
                'DELETE'),
            has_table_privilege(
                'lewo_onboarding',
                'onboarding.profile_completion_projections',
                'DELETE'),
            has_column_privilege(
                'lewo_onboarding',
                'onboarding.onboarding_audit_records',
                'product_user_id',
                'UPDATE'),
            has_table_privilege(
                'lewo_onboarding',
                'onboarding.onboarding_audit_records',
                'DELETE'),
            has_table_privilege(
                'lewo_onboarding',
                'onboarding.experiment_configurations',
                'DELETE'),
            has_table_privilege(
                'lewo_onboarding',
                'onboarding.experiment_analysis_snapshots',
                'DELETE'),
            has_column_privilege(
                'lewo_onboarding',
                'onboarding.screen_document_resolutions',
                'account_binding_id',
                'UPDATE')",
    )
    .fetch_one(&admin)
    .await?;
    assert_eq!(
        onboarding_deletion_privileges,
        (
            true, true, true, true, true, true, true, true, true, false, true, true
        )
    );

    // profile: forbidden columns on language_profiles / profile_operations.
    assert!(
        admin_exec_err(
            &profile,
            &format!(
                "UPDATE language_profile.language_profiles SET product_user_id = '{other_user}' WHERE product_user_id = '{user}'"
            )
        )
        .await
    );
    assert!(
        admin_exec_err(
            &profile,
            &format!(
                "UPDATE language_profile.language_profiles SET account_binding_id = '{other_binding}' WHERE product_user_id = '{user}'"
            )
        )
        .await
    );
    assert!(
        admin_exec_err(
            &profile,
            &format!(
                "UPDATE language_profile.profile_operations SET operation_id = '{other_operation}' WHERE operation_id = '{operation}'"
            )
        )
        .await
    );
    assert!(
        admin_exec_err(
            &profile,
            &format!(
                "UPDATE language_profile.profile_operations SET product_user_id = '{other_user}' WHERE operation_id = '{operation}'"
            )
        )
        .await
    );
    assert!(
        admin_exec_err(
            &profile,
            &format!(
                "UPDATE language_profile.profile_operations SET account_binding_id = '{other_binding}' WHERE operation_id = '{operation}'"
            )
        )
        .await
    );
    // profile: allowed columns succeed.
    admin_exec(
        &profile,
        &format!("UPDATE language_profile.language_profiles SET updated_at = now() WHERE product_user_id = '{user}'"),
    )
    .await?;
    admin_exec(
        &profile,
        &format!("UPDATE language_profile.profile_operations SET current_version = 5 WHERE operation_id = '{operation}'"),
    )
    .await?;
    admin_exec(
        &profile,
        &format!(
            "DELETE FROM language_profile.profile_audit_records WHERE audit_id = '{profile_audit}'"
        ),
    )
    .await?;
    assert!(
        admin_exec_err(
            &profile,
            &format!(
                "DELETE FROM language_profile.operation_nonreuse_tombstones WHERE operation_id = '{other_operation}'"
            ),
        )
        .await,
        "language_profile runtime role must not delete FR-OFF-011 tombstones"
    );

    // onboarding: forbidden columns on onboarding_sessions / screen_document_resolutions.
    assert!(
        admin_exec_err(
            &onboarding,
            &format!(
                "UPDATE onboarding.onboarding_sessions SET product_user_id = '{other_user}' WHERE onboarding_session_id = '{session}'"
            )
        )
        .await
    );
    assert!(
        admin_exec_err(
            &onboarding,
            &format!(
                "UPDATE onboarding.onboarding_sessions SET correlation_id = '{other_correlation}' WHERE onboarding_session_id = '{session}'"
            )
        )
        .await
    );
    assert!(
        admin_exec_err(
            &onboarding,
            &format!(
                "UPDATE onboarding.onboarding_sessions SET created_at = now() WHERE onboarding_session_id = '{session}'"
            )
        )
        .await
    );
    assert!(
        admin_exec_err(
            &onboarding,
            &format!(
                "UPDATE onboarding.screen_document_resolutions SET document_id = '{other_document}' WHERE document_id = '{document}'"
            )
        )
        .await
    );
    assert!(
        admin_exec_err(
            &onboarding,
            &format!(
                "UPDATE onboarding.screen_document_resolutions SET created_at = now() WHERE document_id = '{document}'"
            )
        )
        .await
    );
    // onboarding: allowed columns succeed.
    admin_exec(
        &onboarding,
        &format!(
            "UPDATE onboarding.onboarding_sessions SET status = 'completed', completed_at = now() WHERE onboarding_session_id = '{session}'"
        ),
    )
    .await?;
    admin_exec(
        &onboarding,
        &format!(
            "UPDATE onboarding.screen_document_resolutions SET resolution_state = 'draft' WHERE document_id = '{document}'"
        ),
    )
    .await?;
    let onboarding_binding_update: bool = sqlx::query_scalar(
        "SELECT has_column_privilege(
            'lewo_onboarding',
            'onboarding.screen_document_resolutions',
            'account_binding_id',
            'UPDATE')",
    )
    .fetch_one(&admin)
    .await?;
    assert!(
        onboarding_binding_update,
        "lewo_onboarding must UPDATE account_binding_id for draft→issued finalization"
    );
    admin_exec(
        &onboarding,
        &format!(
            "UPDATE onboarding.onboarding_audit_records
                SET product_user_id = NULL
              WHERE product_user_id = '{user}'"
        ),
    )
    .await?;
    assert!(
        admin_exec_err(
            &onboarding,
            "UPDATE onboarding.onboarding_audit_records SET reason = 'x'",
        )
        .await,
        "onboarding runtime role must not update non-link audit columns"
    );
    admin_exec(
        &onboarding,
        &format!(
            "DELETE FROM onboarding.screen_document_resolutions WHERE document_id = '{document}'"
        ),
    )
    .await?;
    admin_exec(
        &onboarding,
        &format!(
            "DELETE FROM onboarding.onboarding_sessions WHERE onboarding_session_id = '{session}'"
        ),
    )
    .await?;
    admin_exec(
        &onboarding,
        "DELETE FROM onboarding.onboarding_audit_records",
    )
    .await?;
    admin_exec(
        &onboarding,
        "DELETE FROM onboarding.experiment_analysis_snapshots",
    )
    .await?;

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_schema_scoped_pool_search_path() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_search_path").await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    let logins = create_capability_logins(&admin, db.name()).await?;

    let identity_url = role_url(
        &db.database_url(),
        &logins.identity_login,
        &logins.identity_pw,
    )?;
    let profile_url = role_url(
        &db.database_url(),
        &logins.profile_login,
        &logins.profile_pw,
    )?;
    let onboarding_url = role_url(
        &db.database_url(),
        &logins.onboarding_login,
        &logins.onboarding_pw,
    )?;
    let suffix = unique_suffix();
    let account_policy_login = format!("account_policy_login_{suffix}");
    let account_policy_pw = format!("pw_ap_{suffix}");
    admin_exec(
        &admin,
        &format!(
            "CREATE ROLE {account_policy_login} LOGIN PASSWORD '{account_policy_pw}' IN ROLE lewo_account_policy_runtime"
        ),
    )
    .await?;
    admin_exec(
        &admin,
        &format!(
            "GRANT CONNECT ON DATABASE \"{}\" TO {account_policy_login}",
            db.name()
        ),
    )
    .await?;
    let account_policy_url = role_url(
        &db.database_url(),
        &account_policy_login,
        &account_policy_pw,
    )?;

    let mut source: MapSettingsSource = test_support::runtime_settings_fixture();
    source = source
        .with("LEWO_DATABASE_IDENTITY_ACCESS_URL", identity_url)
        .with("LEWO_DATABASE_LANGUAGE_PROFILE_URL", profile_url)
        .with("LEWO_DATABASE_ONBOARDING_URL", onboarding_url)
        .with("LEWO_DATABASE_ACCOUNT_POLICY_URL", account_policy_url);

    let settings = RuntimeSettings::load(&source).map_err(|err| anyhow::anyhow!("{err}"))?;
    let pools =
        SchemaScopedPoolSet::from_settings(&settings).map_err(|err| anyhow::anyhow!("{err}"))?;
    pools.ping().await.map_err(|err| anyhow::anyhow!("{err}"))?;

    for (pool, schema) in [
        (pools.identity_access.pool(), OwnedSchema::IdentityAccess),
        (pools.language_profile.pool(), OwnedSchema::LanguageProfile),
        (pools.onboarding.pool(), OwnedSchema::Onboarding),
        (pools.account_policy.pool(), OwnedSchema::AccountPolicy),
    ] {
        let observed: String = sqlx::query_scalar("SHOW search_path")
            .fetch_one(pool)
            .await?;
        let expected = schema
            .search_path_statement()
            .trim_start_matches("SET search_path TO ");
        assert_eq!(observed, expected, "unexpected search_path for {schema:?}");
    }

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_full_role_matrix_and_temp_denial() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_roles").await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    let logins = create_capability_logins(&admin, db.name()).await?;

    let identity = connect_as(&role_url(
        &db.database_url(),
        &logins.identity_login,
        &logins.identity_pw,
    )?)
    .await?;
    let profile = connect_as(&role_url(
        &db.database_url(),
        &logins.profile_login,
        &logins.profile_pw,
    )?)
    .await?;
    let onboarding = connect_as(&role_url(
        &db.database_url(),
        &logins.onboarding_login,
        &logins.onboarding_pw,
    )?)
    .await?;

    // Owning-schema allowed ops.
    sqlx::query(
        "INSERT INTO identity_access.product_users(product_user_id, created_at)
         VALUES ('00000000-0000-0000-0000-000000000010'::uuid, now())",
    )
    .execute(&identity)
    .await?;
    sqlx::query(
        "INSERT INTO identity_access.identity_audit_records(
            audit_id, occurred_at, category, outcome, reason, actor_kind, rule_version, details)
         VALUES ('00000000-0000-0000-0000-000000000011'::uuid, now(),
                 'mapping', 'created', 'ok', 'system', 'v1', '{}'::jsonb)",
    )
    .execute(&identity)
    .await?;
    assert!(
        sqlx::query("UPDATE identity_access.identity_audit_records SET reason = 'x'")
            .execute(&identity)
            .await
            .is_err()
    );
    sqlx::query("DELETE FROM identity_access.identity_audit_records")
        .execute(&identity)
        .await?;

    // Catalogue / config tables are read-only for runtime capability roles.
    assert!(
        sqlx::query(
            "INSERT INTO language_profile.language_catalogue_versions(
                catalogue_version, status, published_at, content_digest)
             VALUES (99, 'draft', NULL, decode(repeat('99', 32), 'hex'))"
        )
        .execute(&profile)
        .await
        .is_err()
    );
    assert!(
        sqlx::query(
            "INSERT INTO onboarding.onboarding_feature_configurations(
                feature_key, enabled, default_behavior, configuration_version, updated_at)
             VALUES ('language-profile-onboarding-enabled', true, 'guided', 'v1', now())"
        )
        .execute(&onboarding)
        .await
        .is_err()
    );

    // Full 3-role x 2-foreign-schema x 4-verb denial matrix (24 independent assertions).
    struct SchemaProbe {
        label: &'static str,
        select_sql: &'static str,
        insert_sql: &'static str,
        update_sql: &'static str,
        delete_sql: &'static str,
    }

    let identity_probe = SchemaProbe {
        label: "identity_access",
        select_sql: "SELECT 1 FROM identity_access.product_users LIMIT 1",
        insert_sql: "INSERT INTO identity_access.product_users(product_user_id, created_at)
                     VALUES ('19191919-1111-1111-1111-111111111111'::uuid, now())",
        update_sql: "UPDATE identity_access.product_users SET created_at = now()",
        delete_sql: "DELETE FROM identity_access.product_users",
    };
    let profile_probe = SchemaProbe {
        label: "language_profile",
        select_sql: "SELECT 1 FROM language_profile.language_profiles LIMIT 1",
        insert_sql: "INSERT INTO language_profile.language_profiles(
                         product_user_id, account_binding_id, active_language_set_id,
                         active_version, updated_at)
                     VALUES ('19191919-2222-2222-2222-222222222222'::uuid,
                             'a4000000-0000-4000-8000-000000000001'::uuid, NULL, 0, now())",
        update_sql: "UPDATE language_profile.language_profiles SET updated_at = now()",
        delete_sql: "DELETE FROM language_profile.language_profiles",
    };
    let onboarding_probe = SchemaProbe {
        label: "onboarding",
        select_sql: "SELECT 1 FROM onboarding.onboarding_sessions LIMIT 1",
        insert_sql: "INSERT INTO onboarding.onboarding_sessions(
                         onboarding_session_id, product_user_id, correlation_id, status, created_at, expires_at)
                     VALUES ('19191919-3333-3333-3333-333333333333'::uuid,
                             '19191919-4444-4444-4444-444444444444'::uuid,
                             '19191919-5555-5555-5555-555555555555'::uuid,
                             'open', now(), now() + interval '1 day')",
        update_sql: "UPDATE onboarding.onboarding_sessions SET status = 'open'",
        delete_sql: "DELETE FROM onboarding.onboarding_sessions",
    };

    for (role_pool, own_label) in [
        (&identity, identity_probe.label),
        (&profile, profile_probe.label),
        (&onboarding, onboarding_probe.label),
    ] {
        for foreign in [&identity_probe, &profile_probe, &onboarding_probe] {
            if foreign.label == own_label {
                continue;
            }
            assert!(
                admin_exec_err(role_pool, foreign.select_sql).await,
                "{own_label} SELECT on {} should be denied",
                foreign.label
            );
            assert!(
                admin_exec_err(role_pool, foreign.insert_sql).await,
                "{own_label} INSERT on {} should be denied",
                foreign.label
            );
            assert!(
                admin_exec_err(role_pool, foreign.update_sql).await,
                "{own_label} UPDATE on {} should be denied",
                foreign.label
            );
            assert!(
                admin_exec_err(role_pool, foreign.delete_sql).await,
                "{own_label} DELETE on {} should be denied",
                foreign.label
            );
        }
    }

    // Each role is denied broad cluster/database-level privileges and direct ledger writes.
    for (pool, own_schema) in [
        (&identity, "identity_access"),
        (&profile, "language_profile"),
        (&onboarding, "onboarding"),
    ] {
        assert!(admin_exec_err(pool, "CREATE TEMP TABLE temp_should_fail(id int)").await);
        assert!(admin_exec_err(pool, "CREATE SCHEMA forbidden_schema").await);
        assert!(admin_exec_err(pool, "CREATE DATABASE forbidden_database").await);
        assert!(admin_exec_err(pool, "CREATE EXTENSION IF NOT EXISTS pgcrypto").await);
        assert!(admin_exec_err(pool, "CREATE ROLE should_fail_role NOLOGIN").await);
        assert!(
            admin_exec_err(
                pool,
                &format!("CREATE TABLE {own_schema}.should_not_exist(id int)")
            )
            .await
        );
        assert!(
            admin_exec_err(
                pool,
                "INSERT INTO public._sqlx_migrations(
                    version, description, installed_on, success, checksum, execution_time)
                 VALUES (999999, 'x', now(), true, '\\x00', 1)"
            )
            .await
        );
        assert!(
            admin_exec_err(
                pool,
                "UPDATE public._sqlx_migrations SET success = false WHERE version = 1001"
            )
            .await
        );
        assert!(
            admin_exec_err(
                pool,
                "DELETE FROM public._sqlx_migrations WHERE version = 1001"
            )
            .await
        );
        assert!(admin_exec_err(pool, "CREATE TABLE public.should_not_exist(id int)").await);
    }

    // /ready probes the ledger through the identity_access pool (T275/T297).
    let ledger_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*)::bigint FROM public._sqlx_migrations")
            .fetch_one(&identity)
            .await?;
    assert!(
        ledger_count > 0,
        "identity_access must SELECT the SQLx ledger"
    );
    assert!(
        admin_exec_err(&profile, "SELECT COUNT(*) FROM public._sqlx_migrations").await,
        "language_profile must not SELECT the SQLx ledger"
    );
    assert!(
        admin_exec_err(&onboarding, "SELECT COUNT(*) FROM public._sqlx_migrations").await,
        "onboarding must not SELECT the SQLx ledger"
    );

    // PUBLIC has no access at all: a login with no capability membership.
    let public_suffix = unique_suffix();
    let public_login = format!("public_probe_login_{public_suffix}");
    let public_pw = format!("pw_pub_{public_suffix}");
    admin_exec(
        &admin,
        &format!("CREATE ROLE {public_login} LOGIN PASSWORD '{public_pw}'"),
    )
    .await?;
    admin_exec(
        &admin,
        &format!(
            "GRANT CONNECT ON DATABASE \"{}\" TO {public_login}",
            db.name()
        ),
    )
    .await?;
    let public_probe =
        connect_as(&role_url(&db.database_url(), &public_login, &public_pw)?).await?;
    for probe in [&identity_probe, &profile_probe, &onboarding_probe] {
        assert!(admin_exec_err(&public_probe, probe.select_sql).await);
        assert!(admin_exec_err(&public_probe, probe.insert_sql).await);
    }

    let usage: bool =
        sqlx::query_scalar("SELECT has_schema_privilege('public', 'identity_access', 'USAGE')")
            .fetch_one(&admin)
            .await?;
    assert!(!usage);

    // Migration owner can re-verify.
    let report = migrate(&db).await?;
    assert_eq!(report.newly_applied, 0);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn profile_postgres_no_cross_schema_foreign_keys() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_fk").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;
    let cross: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
         FROM pg_constraint c
         JOIN pg_class rel ON rel.oid = c.conrelid
         JOIN pg_namespace nsp ON nsp.oid = rel.relnamespace
         JOIN pg_class frel ON frel.oid = c.confrelid
         JOIN pg_namespace fnsp ON fnsp.oid = frel.relnamespace
         WHERE c.contype = 'f'
           AND nsp.nspname IN ('identity_access', 'language_profile', 'onboarding', 'account_policy')
           AND fnsp.nspname IN ('identity_access', 'language_profile', 'onboarding', 'account_policy')
           AND nsp.nspname <> fnsp.nspname",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(cross, 0);
    db.cleanup().await?;
    Ok(())
}

#[test]
fn profile_postgres_duplicate_migration_version_error_is_typed() {
    let err = MigrationError::DuplicateMigrationVersion;
    let msg = err.to_string();
    assert!(msg.contains("not globally unique"));
    assert!(msg.len() < 200);
    assert!(no_secrets(&msg));

    // The real embedded reviewed migrations are internally consistent (globally unique
    // versions), so the fallible constructor returns Ok for them.
    assert!(reviewed_migrator().is_ok());
}

/// Preserves pre-Phase-7 feature/experiment configuration and draft-resolution concerns
/// that are not exercised by the counted-exposure or session-binding suites above.
#[tokio::test]
async fn profile_postgres_feature_and_experiment_configuration_constraints() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("mig_feature_cfg").await?;
    migrate(&db).await?;
    let pool = db.connect_pool().await?;

    // Only the one approved feature key is accepted. 3004 already seeded the
    // reviewed row; a second insert of that key must not silently replace it.
    assert!(
        admin_exec_err(
            &pool,
            "INSERT INTO onboarding.onboarding_feature_configurations(
                feature_key, enabled, default_behavior, configuration_version, updated_at)
             VALUES ('other-feature', true, 'guided', 'v1', now())"
        )
        .await
    );
    let seeded_feature: (String, bool, String, String) = sqlx::query_as(
        "SELECT feature_key, enabled, default_behavior, configuration_version
           FROM onboarding.onboarding_feature_configurations",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        seeded_feature,
        (
            REVIEWED_ONBOARDING_FEATURE_KEY.to_owned(),
            true,
            REVIEWED_ONBOARDING_FEATURE_DEFAULT_BEHAVIOR.to_owned(),
            REVIEWED_ONBOARDING_FEATURE_CONFIGURATION_VERSION.to_owned(),
        )
    );
    assert!(
        admin_exec_err(
            &pool,
            "INSERT INTO onboarding.onboarding_feature_configurations(
                feature_key, enabled, default_behavior, configuration_version, updated_at)
             VALUES ('language-profile-onboarding-enabled', false, 'guided', 'v1', now())"
        )
        .await
    );

    // Only the one approved experiment id is accepted.
    assert!(
        admin_exec_err(
            &pool,
            "INSERT INTO onboarding.experiment_configurations(
                experiment_id, experiment_version, status, guided_weight_bps, compact_weight_bps,
                assignment_rule_version, outcome_window, review_window, updated_at)
             VALUES ('other-experiment', 1, 'draft', 5000, 5000, 'v1',
                     interval '24 hours', interval '90 days', now())"
        )
        .await
    );

    // 3005 already seeded version 1 as draft; activating it is fixture setup for
    // the one-active uniqueness check below.
    let seeded_experiment: (String, i32, String, i32, i32, String) = sqlx::query_as(
        "SELECT experiment_id, experiment_version, status, guided_weight_bps,
                compact_weight_bps, assignment_rule_version
           FROM onboarding.experiment_configurations
          WHERE experiment_id = 'language-profile-onboarding-layout'
            AND experiment_version = 1",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        seeded_experiment,
        (
            REVIEWED_ONBOARDING_EXPERIMENT_ID.to_owned(),
            1,
            "draft".to_owned(),
            5000,
            5000,
            REVIEWED_ONBOARDING_EXPERIMENT_ASSIGNMENT_RULE_VERSION.to_owned(),
        )
    );
    replace_seeded_experiment_v1_active(&pool).await?;

    // Only one active experiment configuration at a time.
    assert!(
        admin_exec_err(
            &pool,
            "INSERT INTO onboarding.experiment_configurations(
                experiment_id, experiment_version, status, guided_weight_bps, compact_weight_bps,
                assignment_rule_version, outcome_window, review_window, started_at, updated_at)
             VALUES ('language-profile-onboarding-layout', 2, 'active', 5000, 5000, 'v1',
                     interval '24 hours', interval '90 days', now(), now())"
        )
        .await
    );

    // Draft experiment configuration state coherence (draft forbids started_at).
    assert!(
        admin_exec_err(
            &pool,
            "INSERT INTO onboarding.experiment_configurations(
                experiment_id, experiment_version, status, guided_weight_bps, compact_weight_bps,
                assignment_rule_version, outcome_window, review_window, started_at, updated_at)
             VALUES ('language-profile-onboarding-layout', 3, 'draft', 5000, 5000, 'v1',
                     interval '90 days', interval '24 hours', now(), now())"
        )
        .await
    );

    admin_exec(
        &pool,
        "INSERT INTO onboarding.onboarding_sessions(
            onboarding_session_id, product_user_id, correlation_id, status, created_at, expires_at)
         VALUES ('aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',
                 '11111111-1111-1111-1111-111111111111',
                 'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb',
                 'open', now(), now() + interval '1 day')",
    )
    .await?;

    // Draft resolution rejects issued fields.
    assert!(
        admin_exec_err(
            &pool,
            "INSERT INTO onboarding.screen_document_resolutions(
                document_id, onboarding_session_id, product_user_id, operation_id, correlation_id,
                capabilities_digest, capability_rule_version, resolution_state,
                schema_version, created_at)
             VALUES ('cccccccc-cccc-cccc-cccc-cccccccccccc',
                     'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',
                     '11111111-1111-1111-1111-111111111111',
                     'dddddddd-dddd-dddd-dddd-dddddddddddd',
                     'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb',
                     decode(repeat('11', 32), 'hex'), 'v1', 'draft', '1', now())"
        )
        .await
    );

    admin_exec(
        &pool,
        "INSERT INTO onboarding.screen_document_resolutions(
            document_id, onboarding_session_id, product_user_id, operation_id, correlation_id,
            capabilities_digest, capability_rule_version, resolution_state, created_at)
         VALUES ('cccccccc-cccc-cccc-cccc-cccccccccccc',
                 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',
                 '11111111-1111-1111-1111-111111111111',
                 'dddddddd-dddd-dddd-dddd-dddddddddddd',
                 'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb',
                 decode(repeat('11', 32), 'hex'), 'v1', 'draft', now())",
    )
    .await?;

    db.cleanup().await?;
    Ok(())
}
