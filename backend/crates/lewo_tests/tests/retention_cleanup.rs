//! T281 time-based retention cleanup suite (`retention_*`).
//!
//! Two synthetic owners and the `profile/role-invariants` fixture family. Boundary-time
//! fixtures prove CL-001 horizons (90-day onboarding analytics/dedup and full-operation
//! compaction, 365-day security audit, 180-day non-rebinding tombstones) through the
//! module cleanup services, SQLx retention adapters, and retention scheduler. 60-day
//! logs and 14-day traces are external-sink durations from the same central settings.
//! Cleanup reruns are idempotent and observable (RISK-012, quickstart §11).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use api_runtime::config::settings::{
    DEFAULT_ACTIVE_STORE_DELETION_DAYS, DEFAULT_BACKUP_DELETION_DAYS,
    DEFAULT_DELETED_IDENTITY_NON_REBINDING_DAYS, DEFAULT_LOG_RETENTION_DAYS,
    DEFAULT_ONBOARDING_ANALYTICS_RETENTION_DAYS, DEFAULT_SECURITY_AUDIT_RETENTION_DAYS,
    DEFAULT_TRACE_RETENTION_DAYS, RuntimeSettings,
};
use api_runtime::workers::{
    DEFAULT_BATCH_LIMIT, RetentionWorker, RetentionWorkerSignal, RetentionWorkerSignals,
    RetentionWorkerStop, RetentionWorkerTick,
};
use identity_access::application::DEFAULT_SECURITY_AUDIT_RETENTION_MICROS as IDENTITY_AUDIT_MICROS;
use language_profile::application::DEFAULT_FULL_OPERATION_RETENTION_MICROS;
use language_profile::application::DEFAULT_SECURITY_AUDIT_RETENTION_MICROS as PROFILE_AUDIT_MICROS;
use language_profile::domain::catalogue::{
    CatalogueInput, LanguageOptionInput, ValidatedCatalogue,
};
use language_profile::interface::catalogue_runtime::CatalogueRuntime;
use onboarding::application::DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS;
use onboarding::application::DEFAULT_SECURITY_AUDIT_RETENTION_MICROS as ONBOARDING_AUDIT_MICROS;
use onboarding::application::ports::LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID;
use serde::Deserialize;
use shared_kernel::{AccountBindingId, ProductUserId, ServerClock};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{
    FixedClock, FixtureLoader, IsolatedDatabase, PostgresTestEnv, lewo_test_fixtures_root,
    runtime_settings_fixture, synthetic_account,
};

const FAMILY: &str = "profile/role-invariants";
const FAMILY_DIR: &str = "profile/role-invariants";
const OWNER_A_FIXTURE: &str = "valid-one-target";
const OWNER_B_FIXTURE: &str = "valid-five-targets";
const EXPIRED_DIGEST_KEY: &str = "synthetic-retention-expired-key-v1";
const RETAINED_DIGEST_KEY: &str = "synthetic-retention-retained-key-v1";
const HMAC_KEY_A: &str = "event-hmac-key-owner-a";
const HMAC_KEY_B: &str = "event-hmac-key-owner-b";
const TIMING_KEY_A: &str = "timing-anchor-key-owner-a";
const TIMING_KEY_B: &str = "timing-anchor-key-owner-b";

const DAY_MICROS: i64 = 24 * 60 * 60 * 1_000_000;
const NOW_MICROS: i64 = 400 * DAY_MICROS;
const ANALYTICS_CUTOFF_MICROS: i64 = NOW_MICROS - DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS;
const AUDIT_CUTOFF_MICROS: i64 = NOW_MICROS - IDENTITY_AUDIT_MICROS;
const RETAINED_ANALYTICS_MICROS: i64 = NOW_MICROS - DAY_MICROS;
const RETAINED_AUDIT_MICROS: i64 = AUDIT_CUTOFF_MICROS + DAY_MICROS;
const ACTIVE_OPERATION_EXPIRES_MICROS: i64 = NOW_MICROS + (7 * DAY_MICROS);
const DOCUMENT_CACHE_MICROS: i64 = 24 * 60 * 60 * 1_000_000;
const NON_REBIND_CREATED_MICROS: i64 = NOW_MICROS - (180 * DAY_MICROS);
const RETAINED_TOMBSTONE_UNTIL_MICROS: i64 = NOW_MICROS + DAY_MICROS;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FamilyManifest {
    fixture_family: String,
    catalogue: String,
    cases: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogueFixture {
    schema_version: u32,
    catalogue_version: u64,
    options: Vec<LanguageOptionFixture>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LanguageOptionFixture {
    language_option_id: String,
    language_subtag: String,
    script_subtag: Option<String>,
    region_subtag: Option<String>,
    bcp47_tag: String,
    direction: String,
    native_supported: bool,
    learning_supported: bool,
    target_supported: bool,
    requires_script_selection: bool,
    localized_name_key: String,
    autonym_nfc: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RoleSelection {
    native_option_id: String,
    learning_option_id: String,
    target_option_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CaseFixture {
    fixture_id: String,
    attempt: RoleSelection,
}

struct Family {
    catalogue: ValidatedCatalogue,
    cases: Vec<CaseFixture>,
}

impl Family {
    fn load() -> Result<Self> {
        let loader = FixtureLoader::from_repo_root()?;
        let root = lewo_test_fixtures_root();
        let manifest: FamilyManifest = loader
            .read_json(root, &format!("{FAMILY_DIR}/manifest.json"))
            .context("read role-invariants manifest")?;
        ensure!(
            manifest.fixture_family == FAMILY,
            "fixture family must be {FAMILY}, got {}",
            manifest.fixture_family
        );
        let catalogue_fixture: CatalogueFixture = loader
            .read_json(root, &format!("{FAMILY_DIR}/{}", manifest.catalogue))
            .context("read role-invariants catalogue")?;
        let cases: Vec<CaseFixture> = loader
            .read_json(root, &format!("{FAMILY_DIR}/{}", manifest.cases))
            .context("read role-invariants cases")?;
        let input = CatalogueInput {
            schema_version: catalogue_fixture.schema_version,
            catalogue_version: catalogue_fixture.catalogue_version,
            content_digest: String::new(),
            options: catalogue_fixture
                .options
                .into_iter()
                .map(|option| LanguageOptionInput {
                    language_option_id: option.language_option_id,
                    language_subtag: option.language_subtag,
                    script_subtag: option.script_subtag,
                    region_subtag: option.region_subtag,
                    bcp47_tag: option.bcp47_tag,
                    direction: option.direction,
                    native_supported: option.native_supported,
                    learning_supported: option.learning_supported,
                    target_supported: option.target_supported,
                    requires_script_selection: option.requires_script_selection,
                    localized_name_key: option.localized_name_key,
                    autonym_nfc: option.autonym_nfc,
                })
                .collect(),
        }
        .with_recomputed_digest()
        .context("catalogue digest")?;
        Ok(Self {
            catalogue: ValidatedCatalogue::try_from_input(input).context("validate catalogue")?,
            cases,
        })
    }

    fn case(&self, fixture_id: &str) -> Result<&CaseFixture> {
        self.cases
            .iter()
            .find(|case| case.fixture_id == fixture_id)
            .with_context(|| format!("missing fixture {fixture_id}"))
    }
}

fn uuid_bytes(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    let encoded = hex::encode(bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &encoded[0..8],
        &encoded[8..12],
        &encoded[12..16],
        &encoded[16..20],
        &encoded[20..32]
    )
}

fn binding(seed: u8) -> AccountBindingId {
    AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(seed)).expect("synthetic binding")
}

fn owner_text(owner: ProductUserId) -> String {
    uuid_text(owner.as_bytes())
}

async fn migrate(db: &IsolatedDatabase) -> Result<()> {
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("run reviewed migrations")?;
    Ok(())
}

async fn runtime_role_pool(db: &IsolatedDatabase, role: &'static str) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(5)
        .after_connect(move |connection, _metadata| {
            Box::pin(async move {
                match role {
                    "lewo_identity_access" => {
                        sqlx::query("SET ROLE lewo_identity_access")
                            .execute(&mut *connection)
                            .await?;
                    }
                    "lewo_language_profile" => {
                        sqlx::query("SET ROLE lewo_language_profile")
                            .execute(&mut *connection)
                            .await?;
                    }
                    "lewo_onboarding" => {
                        sqlx::query("SET ROLE lewo_onboarding")
                            .execute(&mut *connection)
                            .await?;
                    }
                    other => panic!("unknown runtime role {other}"),
                }
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await
        .with_context(|| format!("connect {role} runtime-role pool"))
}

struct OwnerSeeds {
    owner: ProductUserId,
    issuer: String,
    subject: String,
    head_binding: AccountBindingId,
    operation_binding: AccountBindingId,
    issued_binding: AccountBindingId,
    principal: [u8; 16],
    mapping: [u8; 16],
    identity_audit: [u8; 16],
    language_set: [u8; 16],
    accepted_operation: [u8; 16],
    compact_operation: [u8; 16],
    active_operation: [u8; 16],
    tombstone_operation: [u8; 16],
    profile_audit: [u8; 16],
    session: [u8; 16],
    correlation: [u8; 16],
    issued_document: [u8; 16],
    issued_operation: [u8; 16],
    assignment: [u8; 16],
    event: [u8; 16],
    exposure: [u8; 16],
    onboarding_audit: [u8; 16],
    product_fact: [u8; 16],
    completion_source: [u8; 16],
    hmac_key: &'static str,
    timing_key: &'static str,
    hmac_nibble: &'static str,
    variant: &'static str,
}

fn owner_a() -> OwnerSeeds {
    let account = synthetic_account(1);
    OwnerSeeds {
        owner: account.owner,
        issuer: account.issuer,
        subject: account.subject,
        head_binding: binding(0x21),
        operation_binding: binding(0x22),
        issued_binding: binding(0x23),
        principal: uuid_bytes(0x51),
        mapping: uuid_bytes(0x52),
        identity_audit: uuid_bytes(0x53),
        language_set: uuid_bytes(0x54),
        accepted_operation: uuid_bytes(0x55),
        compact_operation: uuid_bytes(0x56),
        active_operation: uuid_bytes(0x57),
        tombstone_operation: uuid_bytes(0x58),
        profile_audit: uuid_bytes(0x59),
        session: uuid_bytes(0x5a),
        correlation: uuid_bytes(0x5b),
        issued_document: uuid_bytes(0x5c),
        issued_operation: uuid_bytes(0x5d),
        assignment: uuid_bytes(0x5e),
        event: uuid_bytes(0x5f),
        exposure: uuid_bytes(0x60),
        onboarding_audit: uuid_bytes(0x61),
        product_fact: uuid_bytes(0x62),
        completion_source: uuid_bytes(0x63),
        hmac_key: HMAC_KEY_A,
        timing_key: TIMING_KEY_A,
        hmac_nibble: "aa",
        variant: "guided",
    }
}

fn owner_b() -> OwnerSeeds {
    let account = synthetic_account(2);
    OwnerSeeds {
        owner: account.owner,
        issuer: account.issuer,
        subject: account.subject,
        head_binding: binding(0x31),
        operation_binding: binding(0x32),
        issued_binding: binding(0x33),
        principal: uuid_bytes(0x71),
        mapping: uuid_bytes(0x72),
        identity_audit: uuid_bytes(0x73),
        language_set: uuid_bytes(0x74),
        accepted_operation: uuid_bytes(0x75),
        compact_operation: uuid_bytes(0x76),
        active_operation: uuid_bytes(0x77),
        tombstone_operation: uuid_bytes(0x78),
        profile_audit: uuid_bytes(0x79),
        session: uuid_bytes(0x7a),
        correlation: uuid_bytes(0x7b),
        issued_document: uuid_bytes(0x7c),
        issued_operation: uuid_bytes(0x7d),
        assignment: uuid_bytes(0x7e),
        event: uuid_bytes(0x7f),
        exposure: uuid_bytes(0x80),
        onboarding_audit: uuid_bytes(0x81),
        product_fact: uuid_bytes(0x82),
        completion_source: uuid_bytes(0x83),
        hmac_key: HMAC_KEY_B,
        timing_key: TIMING_KEY_B,
        hmac_nibble: "bb",
        variant: "compact",
    }
}

#[derive(Clone)]
struct RecordingSignals {
    events: Arc<Mutex<Vec<RetentionWorkerSignal>>>,
}

impl RecordingSignals {
    fn new() -> Self {
        Self {
            events: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn snapshot(&self) -> Vec<RetentionWorkerSignal> {
        self.events.lock().expect("signals").clone()
    }
}

impl RetentionWorkerSignals for RecordingSignals {
    fn emit(&self, signal: RetentionWorkerSignal) {
        self.events.lock().expect("signals").push(signal);
    }
}

async fn seed_identity(pool: &PgPool, seeds: &OwnerSeeds, audit_at: i64) -> Result<()> {
    let owner = owner_text(seeds.owner);
    sqlx::query(
        "INSERT INTO identity_access.policy_principals(
            policy_principal_id, issuer, subject, source_version, created_at, updated_at)
         VALUES ($1::uuid, $2, $3, 'source-v1',
                 TIMESTAMPTZ 'epoch' + $4::bigint * INTERVAL '1 microsecond',
                 TIMESTAMPTZ 'epoch' + $4::bigint * INTERVAL '1 microsecond')",
    )
    .bind(uuid_text(&seeds.principal))
    .bind(&seeds.issuer)
    .bind(&seeds.subject)
    .bind(NOW_MICROS)
    .execute(pool)
    .await
    .context("seed policy principal")?;
    sqlx::query(
        "INSERT INTO identity_access.account_policy_states(
            policy_principal_id, lifecycle_status, product_access, required_consent,
            adult_experiment_eligibility, adult_evidence_kind, adult_evidence_version,
            policy_version, decided_at, valid_until, updated_at)
         VALUES (
            $1::uuid, 'active', 'allowed', 'satisfied', 'confirmed',
            'internal_verified_age', 'age-v1', 'policy-v1',
            TIMESTAMPTZ 'epoch' + $2::bigint * INTERVAL '1 microsecond',
            TIMESTAMPTZ 'epoch' + $3::bigint * INTERVAL '1 microsecond',
            TIMESTAMPTZ 'epoch' + $2::bigint * INTERVAL '1 microsecond')",
    )
    .bind(uuid_text(&seeds.principal))
    .bind(NOW_MICROS)
    .bind(NOW_MICROS + DAY_MICROS)
    .execute(pool)
    .await
    .context("seed account policy")?;
    sqlx::query(
        "INSERT INTO identity_access.product_users(product_user_id, created_at)
         VALUES ($1::uuid, TIMESTAMPTZ 'epoch' + $2::bigint * INTERVAL '1 microsecond')",
    )
    .bind(&owner)
    .bind(NOW_MICROS)
    .execute(pool)
    .await
    .context("seed product user")?;
    sqlx::query(
        "INSERT INTO identity_access.external_identity_mappings(
            mapping_id, policy_principal_id, product_user_id, created_at, mapping_rule_version)
         VALUES ($1::uuid, $2::uuid, $3::uuid,
                 TIMESTAMPTZ 'epoch' + $4::bigint * INTERVAL '1 microsecond', 'mapping-v1')",
    )
    .bind(uuid_text(&seeds.mapping))
    .bind(uuid_text(&seeds.principal))
    .bind(&owner)
    .bind(NOW_MICROS)
    .execute(pool)
    .await
    .context("seed identity mapping")?;
    sqlx::query(
        "INSERT INTO identity_access.identity_audit_records(
            audit_id, occurred_at, category, outcome, reason, product_user_id,
            actor_kind, rule_version, details)
         VALUES (
            $1::uuid, TIMESTAMPTZ 'epoch' + $2::bigint * INTERVAL '1 microsecond',
            'mapping_creation', 'created', 'first_access',
            $3::uuid, 'system', 'identity-audit-v1', $4::jsonb)",
    )
    .bind(uuid_text(&seeds.identity_audit))
    .bind(audit_at)
    .bind(&owner)
    .bind(serde_json::json!({"mapping_rule_version": "mapping-v1"}))
    .execute(pool)
    .await
    .context("seed identity audit")?;
    Ok(())
}

async fn seed_language_profile(
    pool: &PgPool,
    seeds: &OwnerSeeds,
    selection: &RoleSelection,
    compact_authorized_at: i64,
    compact_expires_at: i64,
    active_authorized_at: i64,
    audit_at: i64,
) -> Result<()> {
    let owner = owner_text(seeds.owner);
    sqlx::query(
        "INSERT INTO language_profile.language_profiles(
            product_user_id, account_binding_id, active_language_set_id,
            active_version, updated_at)
         VALUES ($1::uuid, $2::uuid, NULL, 0,
                 TIMESTAMPTZ 'epoch' + $3::bigint * INTERVAL '1 microsecond')",
    )
    .bind(&owner)
    .bind(seeds.head_binding.to_canonical_uuid_text())
    .bind(NOW_MICROS)
    .execute(pool)
    .await
    .context("seed profile head")?;

    let mut transaction = pool.begin().await.context("begin language-set seed")?;
    sqlx::query(
        "INSERT INTO language_profile.language_sets(
            language_set_id, product_user_id, version, native_option_id,
            learning_option_id, catalogue_version, normalization_rule_version,
            accepted_operation_id, created_at)
         VALUES (
            $1::uuid, $2::uuid, 1, $3::uuid, $4::uuid, 1, 'normalization-v1',
            $5::uuid, TIMESTAMPTZ 'epoch' + $6::bigint * INTERVAL '1 microsecond')",
    )
    .bind(uuid_text(&seeds.language_set))
    .bind(&owner)
    .bind(&selection.native_option_id)
    .bind(&selection.learning_option_id)
    .bind(uuid_text(&seeds.accepted_operation))
    .bind(NOW_MICROS)
    .execute(&mut *transaction)
    .await
    .context("seed language set")?;
    for target in &selection.target_option_ids {
        sqlx::query(
            "INSERT INTO language_profile.language_set_targets(
                language_set_id, target_option_id)
             VALUES ($1::uuid, $2::uuid)",
        )
        .bind(uuid_text(&seeds.language_set))
        .bind(target)
        .execute(&mut *transaction)
        .await
        .context("seed language-set target")?;
    }
    transaction
        .commit()
        .await
        .context("commit language-set seed")?;

    sqlx::query(
        "UPDATE language_profile.language_profiles
            SET active_language_set_id = $1::uuid, active_version = 1,
                updated_at = TIMESTAMPTZ 'epoch' + $3::bigint * INTERVAL '1 microsecond'
          WHERE product_user_id = $2::uuid",
    )
    .bind(uuid_text(&seeds.language_set))
    .bind(&owner)
    .bind(NOW_MICROS)
    .execute(pool)
    .await
    .context("activate language set")?;

    sqlx::query(
        "INSERT INTO language_profile.profile_operations(
            operation_id, product_user_id, account_binding_id,
            onboarding_session_id, document_id, correlation_id,
            authorized_at, expires_at, state,
            canonical_payload_hmac, payload_hmac_key_id, hash_rule_version)
         VALUES (
            $1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid, $6::uuid,
            TIMESTAMPTZ 'epoch' + $7::bigint * INTERVAL '1 microsecond',
            TIMESTAMPTZ 'epoch' + $8::bigint * INTERVAL '1 microsecond', 'authorized',
            decode(repeat($9::text, 32), 'hex'), $10, 'hash-v1')",
    )
    .bind(uuid_text(&seeds.compact_operation))
    .bind(&owner)
    .bind(seeds.operation_binding.to_canonical_uuid_text())
    .bind(uuid_text(&seeds.session))
    .bind(uuid_text(&seeds.issued_document))
    .bind(uuid_text(&seeds.correlation))
    .bind(compact_authorized_at)
    .bind(compact_expires_at)
    .bind(seeds.hmac_nibble)
    .bind(seeds.hmac_key)
    .execute(pool)
    .await
    .context("seed compactable operation")?;
    sqlx::query(
        "INSERT INTO language_profile.profile_operations(
            operation_id, product_user_id, account_binding_id,
            onboarding_session_id, document_id, correlation_id,
            authorized_at, expires_at, state,
            canonical_payload_hmac, payload_hmac_key_id, hash_rule_version)
         VALUES (
            $1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid, $6::uuid,
            TIMESTAMPTZ 'epoch' + $7::bigint * INTERVAL '1 microsecond',
            TIMESTAMPTZ 'epoch' + $8::bigint * INTERVAL '1 microsecond', 'authorized',
            decode(repeat($9::text, 32), 'hex'), $10, 'hash-v1')",
    )
    .bind(uuid_text(&seeds.active_operation))
    .bind(&owner)
    .bind(seeds.operation_binding.to_canonical_uuid_text())
    .bind(uuid_text(&seeds.session))
    .bind(uuid_text(&seeds.issued_document))
    .bind(uuid_text(&seeds.correlation))
    .bind(active_authorized_at)
    .bind(ACTIVE_OPERATION_EXPIRES_MICROS)
    .bind(seeds.hmac_nibble)
    .bind(seeds.hmac_key)
    .execute(pool)
    .await
    .context("seed active operation")?;
    sqlx::query(
        "INSERT INTO language_profile.operation_nonreuse_tombstones(
            operation_id, product_user_id, expired_at)
         VALUES ($1::uuid, $2::uuid,
                 TIMESTAMPTZ 'epoch' + $3::bigint * INTERVAL '1 microsecond')",
    )
    .bind(uuid_text(&seeds.tombstone_operation))
    .bind(&owner)
    .bind(NOW_MICROS)
    .execute(pool)
    .await
    .context("seed operation tombstone")?;
    sqlx::query(
        "INSERT INTO language_profile.profile_audit_records(
            audit_id, occurred_at, category, outcome, reason,
            product_user_id, operation_id, correlation_id, rule_version, details)
         VALUES (
            $1::uuid, TIMESTAMPTZ 'epoch' + $2::bigint * INTERVAL '1 microsecond',
            'profile_change', 'accepted', 'profile_mutated',
            $3::uuid, $4::uuid, $5::uuid, 'profile-audit-v1',
            $6::jsonb)",
    )
    .bind(uuid_text(&seeds.profile_audit))
    .bind(audit_at)
    .bind(&owner)
    .bind(uuid_text(&seeds.compact_operation))
    .bind(uuid_text(&seeds.correlation))
    .bind(serde_json::json!({"mutation_result": "changed"}))
    .execute(pool)
    .await
    .context("seed profile audit")?;
    Ok(())
}

async fn activate_layout_experiment(pool: &PgPool) -> Result<()> {
    sqlx::query(
        "UPDATE onboarding.experiment_configurations
            SET status = 'active',
                started_at = TIMESTAMPTZ 'epoch' + $2::bigint * INTERVAL '1 microsecond',
                updated_at = TIMESTAMPTZ 'epoch' + $2::bigint * INTERVAL '1 microsecond'
          WHERE experiment_id = $1
            AND experiment_version = 1",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(NOW_MICROS)
    .execute(pool)
    .await
    .context("activate layout experiment")?;
    Ok(())
}

async fn seed_onboarding(pool: &PgPool, seeds: &OwnerSeeds, created_at: i64) -> Result<()> {
    let owner = owner_text(seeds.owner);
    sqlx::query(
        "INSERT INTO onboarding.onboarding_sessions(
            onboarding_session_id, product_user_id, correlation_id, status,
            created_at, expires_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, 'open',
                 TIMESTAMPTZ 'epoch' + $4::bigint * INTERVAL '1 microsecond',
                 TIMESTAMPTZ 'epoch' + $5::bigint * INTERVAL '1 microsecond')",
    )
    .bind(uuid_text(&seeds.session))
    .bind(&owner)
    .bind(uuid_text(&seeds.correlation))
    .bind(created_at)
    .bind(created_at + DAY_MICROS)
    .execute(pool)
    .await
    .context("seed onboarding session")?;
    sqlx::query(
        "INSERT INTO onboarding.experiment_assignments(
            assignment_id, product_user_id, experiment_id, experiment_version, variant,
            bucket, assignment_rule_version, eligibility_policy_version, assigned_at)
         VALUES ($1::uuid, $2::uuid, $3, 1, $4, 1, 'layout-v1', 'adult-confirmed-v1',
                 TIMESTAMPTZ 'epoch' + $5::bigint * INTERVAL '1 microsecond')",
    )
    .bind(uuid_text(&seeds.assignment))
    .bind(&owner)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(seeds.variant)
    .bind(created_at)
    .execute(pool)
    .await
    .context("seed assignment")?;
    let assignment_inserted = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM onboarding.experiment_assignments
          WHERE assignment_id = $1::uuid",
    )
    .bind(uuid_text(&seeds.assignment))
    .fetch_one(pool)
    .await
    .context("count assignment")?;
    ensure!(
        assignment_inserted == 1,
        "assignment insert must persist an Active-experiment row"
    );
    sqlx::query(
        "INSERT INTO onboarding.screen_document_resolutions(
            document_id, onboarding_session_id, product_user_id, operation_id, correlation_id,
            account_binding_id, capabilities_digest, capability_rule_version, resolution_state,
            schema_version, document_version, catalogue_version, presentation_locale, direction,
            required_component_manifest, document_digest, assignment_id, experiment_version,
            variant, created_at, issued_at, expires_at,
            timing_anchor_id, timing_anchor_key_id, timing_anchor_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid, $6::uuid,
                 decode(repeat('11', 32), 'hex'), 'capability-rule-v1', 'issued',
                 '1', 1, 1, 'en', 'ltr', '{}'::jsonb, decode(repeat('22', 32), 'hex'),
                 $7::uuid, 1, $8,
                 TIMESTAMPTZ 'epoch' + $9::bigint * INTERVAL '1 microsecond',
                 TIMESTAMPTZ 'epoch' + $9::bigint * INTERVAL '1 microsecond',
                 TIMESTAMPTZ 'epoch' + $10::bigint * INTERVAL '1 microsecond',
                 $11::uuid, $12,
                 TIMESTAMPTZ 'epoch' + $9::bigint * INTERVAL '1 microsecond')",
    )
    .bind(uuid_text(&seeds.issued_document))
    .bind(uuid_text(&seeds.session))
    .bind(&owner)
    .bind(uuid_text(&seeds.issued_operation))
    .bind(uuid_text(&seeds.correlation))
    .bind(seeds.issued_binding.to_canonical_uuid_text())
    .bind(uuid_text(&seeds.assignment))
    .bind(seeds.variant)
    .bind(created_at)
    .bind(created_at + DOCUMENT_CACHE_MICROS)
    .bind(uuid_text(&seeds.correlation))
    .bind(seeds.timing_key)
    .execute(pool)
    .await
    .context("seed issued resolution")?;

    let mut counted = pool.begin().await.context("begin counted-exposure seed")?;
    sqlx::query(
        "INSERT INTO onboarding.onboarding_event_ingestions(
             event_id, product_user_id, onboarding_session_id, document_id, event_type,
             schema_version, correlation_id, platform, application_version,
             canonical_payload_hmac, payload_hmac_key_id, hash_rule_version,
             occurred_at, received_at, assignment_id, experiment_id, experiment_version,
             ingestion_result, canonical_exposure_at, created_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, 'experiment_variant_rendered',
                 1, $5::uuid, 'web', '1.0.0', decode(repeat($6::text, 32), 'hex'), $7, 'v1',
                 TIMESTAMPTZ 'epoch' + $8::bigint * INTERVAL '1 microsecond',
                 TIMESTAMPTZ 'epoch' + $8::bigint * INTERVAL '1 microsecond',
                 $9::uuid, $10, 1, 'counted',
                 TIMESTAMPTZ 'epoch' + $8::bigint * INTERVAL '1 microsecond',
                 TIMESTAMPTZ 'epoch' + $8::bigint * INTERVAL '1 microsecond')",
    )
    .bind(uuid_text(&seeds.event))
    .bind(&owner)
    .bind(uuid_text(&seeds.session))
    .bind(uuid_text(&seeds.issued_document))
    .bind(uuid_text(&seeds.correlation))
    .bind(seeds.hmac_nibble)
    .bind(seeds.hmac_key)
    .bind(created_at)
    .bind(uuid_text(&seeds.assignment))
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .execute(&mut *counted)
    .await
    .context("seed counted event")?;
    sqlx::query(
        "INSERT INTO onboarding.counted_exposures(
             counted_exposure_id, product_user_id, experiment_id, experiment_version,
             assignment_id, event_id, onboarding_session_id, document_id, variant,
             canonical_exposure_at, received_at, timing_mode, timing_rule_version)
         VALUES ($1::uuid, $2::uuid, $3, 1,
                 $4::uuid, $5::uuid, $6::uuid, $7::uuid, $8,
                 TIMESTAMPTZ 'epoch' + $9::bigint * INTERVAL '1 microsecond',
                 TIMESTAMPTZ 'epoch' + $9::bigint * INTERVAL '1 microsecond',
                 'online_received', 'timing-v1')",
    )
    .bind(uuid_text(&seeds.exposure))
    .bind(&owner)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(uuid_text(&seeds.assignment))
    .bind(uuid_text(&seeds.event))
    .bind(uuid_text(&seeds.session))
    .bind(uuid_text(&seeds.issued_document))
    .bind(seeds.variant)
    .bind(created_at)
    .execute(&mut *counted)
    .await
    .context("seed counted exposure")?;
    counted
        .commit()
        .await
        .context("commit counted-exposure seed")?;

    sqlx::query(
        "INSERT INTO onboarding.onboarding_product_facts(
            fact_id, fact_type, natural_key_digest, product_user_id, event_id,
            onboarding_session_id, document_id, occurred_at, received_at)
         VALUES ($1::uuid, 'validation', decode(repeat($2::text, 32), 'hex'), $3::uuid, $4::uuid,
                 $5::uuid, $6::uuid,
                 TIMESTAMPTZ 'epoch' + $7::bigint * INTERVAL '1 microsecond',
                 TIMESTAMPTZ 'epoch' + $7::bigint * INTERVAL '1 microsecond')",
    )
    .bind(uuid_text(&seeds.product_fact))
    .bind(seeds.hmac_nibble)
    .bind(&owner)
    .bind(uuid_text(&seeds.event))
    .bind(uuid_text(&seeds.session))
    .bind(uuid_text(&seeds.issued_document))
    .bind(created_at)
    .execute(pool)
    .await
    .context("seed product fact")?;
    sqlx::query(
        "INSERT INTO onboarding.profile_completion_projections(
            language_set_id, source_event_id, product_user_id, operation_id,
            onboarding_session_id, document_id, accepted_at, consumed_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid, $6::uuid,
                 TIMESTAMPTZ 'epoch' + $7::bigint * INTERVAL '1 microsecond',
                 TIMESTAMPTZ 'epoch' + $7::bigint * INTERVAL '1 microsecond')",
    )
    .bind(uuid_text(&seeds.language_set))
    .bind(uuid_text(&seeds.completion_source))
    .bind(&owner)
    .bind(uuid_text(&seeds.issued_operation))
    .bind(uuid_text(&seeds.session))
    .bind(uuid_text(&seeds.issued_document))
    .bind(created_at)
    .execute(pool)
    .await
    .context("seed completion projection")?;

    sqlx::query(
        "INSERT INTO onboarding.onboarding_audit_records(
            audit_id, occurred_at, category, outcome, reason, product_user_id,
            document_id, correlation_id, rule_version, details)
         VALUES (
            $1::uuid, TIMESTAMPTZ 'epoch' + $2::bigint * INTERVAL '1 microsecond',
            'data_retention', 'completed', 'expired_fact',
            $3::uuid, $4::uuid, $5::uuid, 'onboarding-audit-v1', $6::jsonb)",
    )
    .bind(uuid_text(&seeds.onboarding_audit))
    .bind(if created_at == ANALYTICS_CUTOFF_MICROS {
        AUDIT_CUTOFF_MICROS
    } else {
        RETAINED_AUDIT_MICROS
    })
    .bind(&owner)
    .bind(uuid_text(&seeds.issued_document))
    .bind(uuid_text(&seeds.correlation))
    .bind(serde_json::json!({"retention_action": "cleanup"}))
    .execute(pool)
    .await
    .context("seed onboarding audit")?;
    Ok(())
}

async fn seed_analysis_snapshots(pool: &PgPool) -> Result<()> {
    sqlx::query(
        "INSERT INTO onboarding.experiment_analysis_snapshots(
            analysis_snapshot_id, experiment_id, experiment_version, analysis_cutoff,
            configuration_digest, input_watermark, outcome_rule_version,
            interval_algorithm_version, guided_exposures, guided_completions,
            compact_exposures, compact_completions, guardrail_counts,
            effect_point, effect_lower, effect_upper, decision, decision_reason,
            created_at, expires_at)
         VALUES ($1::uuid, $2, 1,
                 TIMESTAMPTZ 'epoch' + $3::bigint * INTERVAL '1 microsecond',
                 decode(repeat('33', 32), 'hex'), '{}'::jsonb, 'outcome-v1',
                 'interval-v1', 0, 0, 0, 0, '{}'::jsonb,
                 0, 0, 0, 'inconclusive', 'expired-fixture',
                 TIMESTAMPTZ 'epoch' + $3::bigint * INTERVAL '1 microsecond',
                 TIMESTAMPTZ 'epoch' + $4::bigint * INTERVAL '1 microsecond')",
    )
    .bind(uuid_text(&uuid_bytes(0x91)))
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(ANALYTICS_CUTOFF_MICROS)
    .bind(NOW_MICROS)
    .execute(pool)
    .await
    .context("seed expired analysis snapshot")?;
    sqlx::query(
        "INSERT INTO onboarding.experiment_analysis_snapshots(
            analysis_snapshot_id, experiment_id, experiment_version, analysis_cutoff,
            configuration_digest, input_watermark, outcome_rule_version,
            interval_algorithm_version, guided_exposures, guided_completions,
            compact_exposures, compact_completions, guardrail_counts,
            effect_point, effect_lower, effect_upper, decision, decision_reason,
            created_at, expires_at)
         VALUES ($1::uuid, $2, 1,
                 TIMESTAMPTZ 'epoch' + $3::bigint * INTERVAL '1 microsecond',
                 decode(repeat('44', 32), 'hex'), '{}'::jsonb, 'outcome-v1',
                 'interval-v1', 0, 0, 0, 0, '{}'::jsonb,
                 0, 0, 0, 'inconclusive', 'retained-fixture',
                 TIMESTAMPTZ 'epoch' + $3::bigint * INTERVAL '1 microsecond',
                 TIMESTAMPTZ 'epoch' + $4::bigint * INTERVAL '1 microsecond')",
    )
    .bind(uuid_text(&uuid_bytes(0x92)))
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(RETAINED_ANALYTICS_MICROS)
    .bind(NOW_MICROS + DAY_MICROS)
    .execute(pool)
    .await
    .context("seed retained analysis snapshot")?;
    Ok(())
}

async fn seed_identity_tombstones(pool: &PgPool) -> Result<()> {
    sqlx::query(
        "INSERT INTO identity_access.deleted_identity_tombstones(
            identity_digest, digest_key_id, blocked_until, created_at)
         VALUES (
            decode(repeat('a1', 32), 'hex'), $1,
            TIMESTAMPTZ 'epoch' + $2::bigint * INTERVAL '1 microsecond',
            TIMESTAMPTZ 'epoch' + $3::bigint * INTERVAL '1 microsecond')",
    )
    .bind(EXPIRED_DIGEST_KEY)
    .bind(NOW_MICROS)
    .bind(NON_REBIND_CREATED_MICROS)
    .execute(pool)
    .await
    .context("seed expired identity tombstone")?;
    sqlx::query(
        "INSERT INTO identity_access.deleted_identity_tombstones(
            identity_digest, digest_key_id, blocked_until, created_at)
         VALUES (
            decode(repeat('a2', 32), 'hex'), $1,
            TIMESTAMPTZ 'epoch' + $2::bigint * INTERVAL '1 microsecond',
            TIMESTAMPTZ 'epoch' + $3::bigint * INTERVAL '1 microsecond')",
    )
    .bind(RETAINED_DIGEST_KEY)
    .bind(RETAINED_TOMBSTONE_UNTIL_MICROS)
    .bind(NOW_MICROS)
    .execute(pool)
    .await
    .context("seed retained identity tombstone")?;
    Ok(())
}

async fn count_owner(pool: &PgPool, sql: &'static str, owner: ProductUserId) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(sql)
        .bind(owner_text(owner))
        .fetch_one(pool)
        .await?;
    Ok(count)
}

async fn count_sql(pool: &PgPool, sql: &'static str) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(sql).fetch_one(pool).await?;
    Ok(count)
}

async fn count_id(pool: &PgPool, sql: &'static str, id: &str) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(sql).bind(id).fetch_one(pool).await?;
    Ok(count)
}

fn days(days: u64) -> Duration {
    Duration::from_secs(days * 24 * 60 * 60)
}

fn assert_no_identifiers(rendered: &str, a: &OwnerSeeds, b: &OwnerSeeds) {
    let lowered = rendered.to_ascii_lowercase();
    assert!(!lowered.contains(&a.subject.to_ascii_lowercase()));
    assert!(!lowered.contains(&b.subject.to_ascii_lowercase()));
    assert!(!lowered.contains(&a.issuer.to_ascii_lowercase()));
    assert!(!lowered.contains(&b.issuer.to_ascii_lowercase()));
    assert!(!lowered.contains(&a.head_binding.to_canonical_uuid_text()));
    assert!(!lowered.contains(&b.head_binding.to_canonical_uuid_text()));
    assert!(!lowered.contains(&a.operation_binding.to_canonical_uuid_text()));
    assert!(!lowered.contains(&owner_text(a.owner)));
    assert!(!lowered.contains(&owner_text(b.owner)));
    assert!(!lowered.contains(a.hmac_key));
    assert!(!lowered.contains(b.hmac_key));
    assert!(!lowered.contains(EXPIRED_DIGEST_KEY));
    assert!(!lowered.contains("product_user"));
    assert!(!lowered.contains("account_binding"));
    assert!(!lowered.contains("bearer"));
    assert!(!lowered.contains("token"));
    assert!(!lowered.contains("sqlx"));
}

fn clock() -> Arc<dyn ServerClock + Send + Sync> {
    Arc::new(FixedClock::from_unix_micros(NOW_MICROS))
}

fn scheduler(
    identity: identity_access::application::CleanupRetention,
    profile: language_profile::application::CleanupRetention,
    onboarding: onboarding::application::CleanupRetention,
    signals: RecordingSignals,
) -> RetentionWorker {
    RetentionWorker::new(
        identity,
        profile,
        onboarding,
        DEFAULT_BATCH_LIMIT,
        Arc::new(signals),
        Duration::ZERO,
    )
}

#[test]
fn retention_centrally_configured_horizons_match_cl001() {
    assert_eq!(DEFAULT_LOG_RETENTION_DAYS, 60);
    assert_eq!(DEFAULT_TRACE_RETENTION_DAYS, 14);
    assert_eq!(DEFAULT_ONBOARDING_ANALYTICS_RETENTION_DAYS, 90);
    assert_eq!(DEFAULT_SECURITY_AUDIT_RETENTION_DAYS, 365);
    assert_eq!(DEFAULT_ACTIVE_STORE_DELETION_DAYS, 30);
    assert_eq!(DEFAULT_BACKUP_DELETION_DAYS, 90);
    assert_eq!(DEFAULT_DELETED_IDENTITY_NON_REBINDING_DAYS, 180);
    assert_eq!(DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS, 90 * DAY_MICROS);
    assert_eq!(DEFAULT_FULL_OPERATION_RETENTION_MICROS, 90 * DAY_MICROS);
    assert_eq!(IDENTITY_AUDIT_MICROS, 365 * DAY_MICROS);
    assert_eq!(PROFILE_AUDIT_MICROS, IDENTITY_AUDIT_MICROS);
    assert_eq!(ONBOARDING_AUDIT_MICROS, IDENTITY_AUDIT_MICROS);

    let settings = RuntimeSettings::load(&runtime_settings_fixture()).expect("settings");
    assert_eq!(settings.retention.log_retention, days(60));
    assert_eq!(settings.retention.trace_retention, days(14));
    assert_eq!(settings.retention.onboarding_analytics_retention, days(90));
    assert_eq!(settings.retention.security_audit_retention, days(365));
    assert_eq!(settings.retention.active_store_deletion_deadline, days(30));
    assert_eq!(settings.retention.backup_deletion_deadline, days(90));
    assert_eq!(settings.retention.deleted_identity_non_rebinding, days(180));
}

#[tokio::test]
async fn retention_boundary_cleanup_through_scheduler_is_idempotent_and_observable() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("retention_cleanup_boundary")
        .await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    let family = Family::load()?;
    CatalogueRuntime::new(admin.clone())
        .repository()
        .publish(&family.catalogue)
        .await
        .context("publish role-invariants catalogue")?;

    let a = owner_a();
    let b = owner_b();
    let a_case = family.case(OWNER_A_FIXTURE)?;
    let b_case = family.case(OWNER_B_FIXTURE)?;

    seed_identity(&admin, &a, AUDIT_CUTOFF_MICROS).await?;
    seed_identity(&admin, &b, RETAINED_AUDIT_MICROS).await?;
    seed_identity_tombstones(&admin).await?;
    seed_language_profile(
        &admin,
        &a,
        &a_case.attempt,
        ANALYTICS_CUTOFF_MICROS,
        NOW_MICROS,
        RETAINED_ANALYTICS_MICROS,
        AUDIT_CUTOFF_MICROS,
    )
    .await?;
    seed_language_profile(
        &admin,
        &b,
        &b_case.attempt,
        RETAINED_ANALYTICS_MICROS,
        ACTIVE_OPERATION_EXPIRES_MICROS,
        NOW_MICROS,
        RETAINED_AUDIT_MICROS,
    )
    .await?;
    activate_layout_experiment(&admin).await?;
    seed_onboarding(&admin, &a, ANALYTICS_CUTOFF_MICROS).await?;
    seed_onboarding(&admin, &b, RETAINED_ANALYTICS_MICROS).await?;
    seed_analysis_snapshots(&admin).await?;

    let experiment_count_before = count_sql(
        &admin,
        "SELECT COUNT(*)::bigint FROM onboarding.experiment_configurations",
    )
    .await?;
    let feature_count_before = count_sql(
        &admin,
        "SELECT COUNT(*)::bigint FROM onboarding.onboarding_feature_configurations",
    )
    .await?;

    let identity = identity_access::interface::cleanup::cleanup_retention(
        runtime_role_pool(&db, "lewo_identity_access").await?,
        clock(),
        IDENTITY_AUDIT_MICROS,
    )
    .context("identity cleanup service")?;
    let profile = language_profile::interface::cleanup::cleanup_retention(
        runtime_role_pool(&db, "lewo_language_profile").await?,
        clock(),
        DEFAULT_FULL_OPERATION_RETENTION_MICROS,
        PROFILE_AUDIT_MICROS,
    )
    .context("language-profile cleanup service")?;
    let onboarding = onboarding::interface::cleanup::cleanup_retention(
        runtime_role_pool(&db, "lewo_onboarding").await?,
        clock(),
        DEFAULT_ANALYTICS_DEDUP_RETENTION_MICROS,
        ONBOARDING_AUDIT_MICROS,
    )
    .context("onboarding cleanup service")?;

    let signals = RecordingSignals::new();
    let worker = scheduler(identity, profile, onboarding, signals.clone());
    let stop = RetentionWorkerStop::new();

    assert_eq!(worker.tick(&stop).await, RetentionWorkerTick::Observed);
    let emitted = signals.snapshot();
    assert!(
        emitted.contains(&RetentionWorkerSignal::Batch {
            identity_tombstones_deleted: 1,
            identity_audits_deleted: 1,
            language_profile_operations_compacted: 1,
            language_profile_audits_deleted: 1,
            onboarding_deleted: 9,
        }),
        "scheduler must observe bounded module counts: {emitted:?}"
    );
    assert_no_identifiers(&format!("{emitted:?}"), &a, &b);

    assert_eq!(
        count_sql(
            &admin,
            "SELECT COUNT(*)::bigint FROM identity_access.deleted_identity_tombstones
              WHERE identity_digest = decode(repeat('a1', 32), 'hex')",
        )
        .await?,
        0,
        "expired 180-day tombstone must be deleted at blocked_until"
    );
    assert_eq!(
        count_sql(
            &admin,
            "SELECT COUNT(*)::bigint FROM identity_access.deleted_identity_tombstones
              WHERE identity_digest = decode(repeat('a2', 32), 'hex')",
        )
        .await?,
        1,
        "in-horizon non-rebinding tombstone must remain"
    );
    assert_eq!(
        count_owner(
            &admin,
            "SELECT COUNT(*)::bigint FROM identity_access.identity_audit_records
              WHERE product_user_id = $1::uuid",
            a.owner,
        )
        .await?,
        0
    );
    assert_eq!(
        count_owner(
            &admin,
            "SELECT COUNT(*)::bigint FROM identity_access.identity_audit_records
              WHERE product_user_id = $1::uuid",
            b.owner,
        )
        .await?,
        1
    );

    assert_eq!(
        count_id(
            &admin,
            "SELECT COUNT(*)::bigint FROM language_profile.profile_operations
              WHERE operation_id = $1::uuid",
            &uuid_text(&a.compact_operation),
        )
        .await?,
        0,
        "eligible full operation must compact"
    );
    assert_eq!(
        count_id(
            &admin,
            "SELECT COUNT(*)::bigint FROM language_profile.operation_nonreuse_tombstones
              WHERE operation_id = $1::uuid",
            &uuid_text(&a.compact_operation),
        )
        .await?,
        1,
        "compaction must leave a non-reuse tombstone"
    );
    let compacted_binding: Option<String> = sqlx::query_scalar(
        "SELECT column_name::text
           FROM information_schema.columns
          WHERE table_schema = 'language_profile'
            AND table_name = 'operation_nonreuse_tombstones'
            AND column_name = 'account_binding_id'",
    )
    .fetch_optional(&admin)
    .await?;
    assert!(
        compacted_binding.is_none(),
        "tombstone must not store account_binding_id"
    );
    assert_eq!(
        count_id(
            &admin,
            "SELECT COUNT(*)::bigint FROM language_profile.profile_operations
              WHERE operation_id = $1::uuid",
            &uuid_text(&a.active_operation),
        )
        .await?,
        1,
        "unexpired operations must not compact"
    );
    assert_eq!(
        count_id(
            &admin,
            "SELECT COUNT(*)::bigint FROM language_profile.profile_operations
              WHERE operation_id = $1::uuid",
            &uuid_text(&b.compact_operation),
        )
        .await?,
        1,
        "owner B operations inside the 90-day horizon must remain full rows"
    );
    assert_eq!(
        count_id(
            &admin,
            "SELECT COUNT(*)::bigint FROM language_profile.operation_nonreuse_tombstones
              WHERE operation_id = $1::uuid",
            &uuid_text(&a.tombstone_operation),
        )
        .await?,
        1,
        "FR-OFF-011 tombstones must not expire while the account is active"
    );
    assert_eq!(
        count_owner(
            &admin,
            "SELECT COUNT(*)::bigint FROM language_profile.language_profiles
              WHERE product_user_id = $1::uuid",
            a.owner,
        )
        .await?,
        1
    );
    assert_eq!(
        count_owner(
            &admin,
            "SELECT COUNT(*)::bigint FROM language_profile.language_profiles
              WHERE product_user_id = $1::uuid",
            b.owner,
        )
        .await?,
        1
    );
    assert_eq!(
        count_owner(
            &admin,
            "SELECT COUNT(*)::bigint FROM language_profile.profile_audit_records
              WHERE product_user_id = $1::uuid",
            a.owner,
        )
        .await?,
        0
    );
    assert_eq!(
        count_owner(
            &admin,
            "SELECT COUNT(*)::bigint FROM language_profile.profile_audit_records
              WHERE product_user_id = $1::uuid",
            b.owner,
        )
        .await?,
        1
    );

    for (sql, owner, expected, label) in [
        (
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_sessions WHERE product_user_id = $1::uuid",
            a.owner,
            0_i64,
            "expired owner A session",
        ),
        (
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_sessions WHERE product_user_id = $1::uuid",
            b.owner,
            1,
            "retained owner B session",
        ),
        (
            "SELECT COUNT(*)::bigint FROM onboarding.screen_document_resolutions WHERE product_user_id = $1::uuid",
            a.owner,
            0,
            "expired owner A document including copied binding",
        ),
        (
            "SELECT COUNT(*)::bigint FROM onboarding.screen_document_resolutions WHERE product_user_id = $1::uuid",
            b.owner,
            1,
            "retained owner B document",
        ),
        (
            "SELECT COUNT(*)::bigint FROM onboarding.experiment_assignments WHERE product_user_id = $1::uuid",
            a.owner,
            0,
            "expired owner A assignment",
        ),
        (
            "SELECT COUNT(*)::bigint FROM onboarding.experiment_assignments WHERE product_user_id = $1::uuid",
            b.owner,
            1,
            "retained owner B assignment",
        ),
        (
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_audit_records WHERE product_user_id = $1::uuid",
            a.owner,
            0,
            "expired owner A onboarding audit",
        ),
        (
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_audit_records WHERE product_user_id = $1::uuid",
            b.owner,
            1,
            "retained owner B onboarding audit",
        ),
    ] {
        assert_eq!(count_owner(&admin, sql, owner).await?, expected, "{label}");
    }
    assert_eq!(
        count_id(
            &admin,
            "SELECT COUNT(*)::bigint FROM onboarding.experiment_analysis_snapshots
              WHERE analysis_snapshot_id = $1::uuid",
            &uuid_text(&uuid_bytes(0x91)),
        )
        .await?,
        0,
        "snapshots expire by stored expires_at at server now"
    );
    assert_eq!(
        count_id(
            &admin,
            "SELECT COUNT(*)::bigint FROM onboarding.experiment_analysis_snapshots
              WHERE analysis_snapshot_id = $1::uuid",
            &uuid_text(&uuid_bytes(0x92)),
        )
        .await?,
        1
    );
    assert_eq!(
        count_sql(
            &admin,
            "SELECT COUNT(*)::bigint FROM onboarding.experiment_configurations",
        )
        .await?,
        experiment_count_before,
        "feature/experiment configuration is not a cleanup target"
    );
    assert_eq!(
        count_sql(
            &admin,
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_feature_configurations",
        )
        .await?,
        feature_count_before
    );
    assert_eq!(
        count_owner(
            &admin,
            "SELECT COUNT(*)::bigint FROM identity_access.product_users
              WHERE product_user_id = $1::uuid",
            a.owner,
        )
        .await?,
        1,
        "time-based retention must not delete the active account"
    );
    assert_eq!(
        count_owner(
            &admin,
            "SELECT COUNT(*)::bigint FROM identity_access.product_users
              WHERE product_user_id = $1::uuid",
            b.owner,
        )
        .await?,
        1
    );

    assert_eq!(worker.tick(&stop).await, RetentionWorkerTick::Idle);
    let after_rerun = signals.snapshot();
    assert!(after_rerun.iter().any(|signal| {
        *signal
            == RetentionWorkerSignal::Batch {
                identity_tombstones_deleted: 1,
                identity_audits_deleted: 1,
                language_profile_operations_compacted: 1,
                language_profile_audits_deleted: 1,
                onboarding_deleted: 9,
            }
    }));
    assert_eq!(
        *after_rerun.last().expect("idle"),
        RetentionWorkerSignal::Idle
    );
    assert_no_identifiers(&format!("{after_rerun:?}"), &a, &b);
    Ok(())
}
