//! T279 owner-export contribution suite (`owner_export_*`).
//!
//! Two synthetic owners and the `profile/role-invariants` fixture family. Each module's
//! export contribution includes only the requesting owner's FR-SEC-006 inventory
//! (mappings, LanguageSet history, operation records/tombstones, assignments, exposures,
//! onboarding events, and audit records) and excludes trust material and the other owner
//! (RISK-012, quickstart §11). Orchestration is out of scope.

use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use async_trait::async_trait;
use identity_access::application::{
    ExportContribution as IdentityExport, ExportContributionCommand as IdentityExportCommand,
};
use language_profile::application::ports::profile_audit::{
    AppendProfileAuditRecord, ProfileAudit, ProfileAuditAppended, ProfileAuditError,
};
use language_profile::application::{
    ExportContribution as ProfileExport, ExportContributionCommand as ProfileExportCommand,
    ProfileAuditPolicy,
};
use language_profile::domain::catalogue::{
    CatalogueInput, LanguageOptionId, LanguageOptionInput, ValidatedCatalogue,
};
use language_profile::interface::catalogue_runtime::CatalogueRuntime;
use onboarding::application::create_or_resume_screen_resolution::ScreenResolutionState;
use onboarding::application::ports::{
    AppendOnboardingAuditRecord, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID, OnboardingAudit,
    OnboardingAuditAppended, OnboardingAuditError,
};
use onboarding::application::{
    ExportContribution as OnboardingExport, ExportContributionCommand as OnboardingExportCommand,
    OnboardingAuditPolicy,
};
use serde::Deserialize;
use shared_kernel::{AccountBindingId, ProductUserId};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{
    FixtureLoader, IsolatedDatabase, PostgresTestEnv, lewo_test_fixtures_root, synthetic_account,
    synthetic_owner,
};

const FAMILY: &str = "profile/role-invariants";
const FAMILY_DIR: &str = "profile/role-invariants";
const OWNER_A_FIXTURE: &str = "valid-one-target";
const OWNER_B_FIXTURE: &str = "valid-five-targets";
const DELETED_DIGEST_KEY: &str = "synthetic-export-tombstone-key-v1";
const HMAC_KEY_A: &str = "event-hmac-key-owner-a";
const HMAC_KEY_B: &str = "event-hmac-key-owner-b";
const TIMING_KEY_A: &str = "timing-anchor-key-owner-a";
const TIMING_KEY_B: &str = "timing-anchor-key-owner-b";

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

struct DiscardingProfileAudit;

#[async_trait]
impl ProfileAudit for DiscardingProfileAudit {
    async fn append(
        &self,
        _record: AppendProfileAuditRecord,
    ) -> Result<ProfileAuditAppended, ProfileAuditError> {
        Ok(ProfileAuditAppended)
    }
}

struct DiscardingOnboardingAudit;

#[async_trait]
impl OnboardingAudit for DiscardingOnboardingAudit {
    async fn append(
        &self,
        _record: AppendOnboardingAuditRecord,
    ) -> Result<OnboardingAuditAppended, OnboardingAuditError> {
        Ok(OnboardingAuditAppended)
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
    full_operation: [u8; 16],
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
        full_operation: uuid_bytes(0x56),
        tombstone_operation: uuid_bytes(0x57),
        profile_audit: uuid_bytes(0x58),
        session: uuid_bytes(0x59),
        correlation: uuid_bytes(0x5a),
        issued_document: uuid_bytes(0x5b),
        issued_operation: uuid_bytes(0x5c),
        assignment: uuid_bytes(0x5d),
        event: uuid_bytes(0x5e),
        exposure: uuid_bytes(0x5f),
        onboarding_audit: uuid_bytes(0x60),
        product_fact: uuid_bytes(0x61),
        completion_source: uuid_bytes(0x62),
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
        full_operation: uuid_bytes(0x76),
        tombstone_operation: uuid_bytes(0x77),
        profile_audit: uuid_bytes(0x78),
        session: uuid_bytes(0x79),
        correlation: uuid_bytes(0x7a),
        issued_document: uuid_bytes(0x7b),
        issued_operation: uuid_bytes(0x7c),
        assignment: uuid_bytes(0x7d),
        event: uuid_bytes(0x7e),
        exposure: uuid_bytes(0x7f),
        onboarding_audit: uuid_bytes(0x80),
        product_fact: uuid_bytes(0x81),
        completion_source: uuid_bytes(0x82),
        hmac_key: HMAC_KEY_B,
        timing_key: TIMING_KEY_B,
        hmac_nibble: "bb",
        variant: "compact",
    }
}

async fn seed_identity(pool: &PgPool, seeds: &OwnerSeeds) -> Result<()> {
    let owner = owner_text(seeds.owner);
    sqlx::query(
        "INSERT INTO identity_access.policy_principals(
            policy_principal_id, issuer, subject, source_version, created_at, updated_at)
         VALUES ($1::uuid, $2, $3, 'source-v1', clock_timestamp(), clock_timestamp())",
    )
    .bind(uuid_text(&seeds.principal))
    .bind(&seeds.issuer)
    .bind(&seeds.subject)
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
            clock_timestamp(), clock_timestamp() + interval '1 day', clock_timestamp())",
    )
    .bind(uuid_text(&seeds.principal))
    .execute(pool)
    .await
    .context("seed account policy")?;
    sqlx::query(
        "INSERT INTO identity_access.product_users(product_user_id, created_at)
         VALUES ($1::uuid, clock_timestamp())",
    )
    .bind(&owner)
    .execute(pool)
    .await
    .context("seed product user")?;
    sqlx::query(
        "INSERT INTO identity_access.external_identity_mappings(
            mapping_id, policy_principal_id, product_user_id, created_at, mapping_rule_version)
         VALUES ($1::uuid, $2::uuid, $3::uuid, clock_timestamp(), 'mapping-v1')",
    )
    .bind(uuid_text(&seeds.mapping))
    .bind(uuid_text(&seeds.principal))
    .bind(&owner)
    .execute(pool)
    .await
    .context("seed identity mapping")?;
    sqlx::query(
        "INSERT INTO identity_access.identity_audit_records(
            audit_id, occurred_at, category, outcome, reason, product_user_id,
            actor_kind, rule_version, details)
         VALUES (
            $1::uuid, clock_timestamp(), 'mapping_creation', 'created', 'first_access',
            $2::uuid, 'system', 'identity-audit-v1', $3::jsonb)",
    )
    .bind(uuid_text(&seeds.identity_audit))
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
) -> Result<()> {
    let owner = owner_text(seeds.owner);
    sqlx::query(
        "INSERT INTO language_profile.language_profiles(
            product_user_id, account_binding_id, active_language_set_id,
            active_version, updated_at)
         VALUES ($1::uuid, $2::uuid, NULL, 0, clock_timestamp())",
    )
    .bind(&owner)
    .bind(seeds.head_binding.to_canonical_uuid_text())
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
            $5::uuid, clock_timestamp())",
    )
    .bind(uuid_text(&seeds.language_set))
    .bind(&owner)
    .bind(&selection.native_option_id)
    .bind(&selection.learning_option_id)
    .bind(uuid_text(&seeds.accepted_operation))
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
            SET active_language_set_id = $1::uuid, active_version = 1, updated_at = clock_timestamp()
          WHERE product_user_id = $2::uuid",
    )
    .bind(uuid_text(&seeds.language_set))
    .bind(&owner)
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
            clock_timestamp(), clock_timestamp() + interval '1 hour', 'authorized',
            decode(repeat($7::text, 32), 'hex'), $8, 'hash-v1')",
    )
    .bind(uuid_text(&seeds.full_operation))
    .bind(&owner)
    .bind(seeds.operation_binding.to_canonical_uuid_text())
    .bind(uuid_text(&seeds.session))
    .bind(uuid_text(&seeds.issued_document))
    .bind(uuid_text(&seeds.correlation))
    .bind(seeds.hmac_nibble)
    .bind(seeds.hmac_key)
    .execute(pool)
    .await
    .context("seed full operation")?;
    sqlx::query(
        "INSERT INTO language_profile.operation_nonreuse_tombstones(
            operation_id, product_user_id, expired_at)
         VALUES ($1::uuid, $2::uuid, clock_timestamp())",
    )
    .bind(uuid_text(&seeds.tombstone_operation))
    .bind(&owner)
    .execute(pool)
    .await
    .context("seed operation tombstone")?;
    sqlx::query(
        "INSERT INTO language_profile.profile_audit_records(
            audit_id, occurred_at, category, outcome, reason,
            product_user_id, operation_id, correlation_id, rule_version, details)
         VALUES (
            $1::uuid, clock_timestamp(), 'profile_change', 'accepted', 'profile_mutated',
            $2::uuid, $3::uuid, $4::uuid, 'profile-audit-v1',
            $5::jsonb)",
    )
    .bind(uuid_text(&seeds.profile_audit))
    .bind(&owner)
    .bind(uuid_text(&seeds.full_operation))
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
                started_at = now(),
                updated_at = now()
          WHERE experiment_id = $1
            AND experiment_version = 1",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .execute(pool)
    .await
    .context("activate layout experiment")?;
    Ok(())
}

async fn seed_onboarding(pool: &PgPool, seeds: &OwnerSeeds) -> Result<()> {
    let owner = owner_text(seeds.owner);
    sqlx::query(
        "INSERT INTO onboarding.onboarding_sessions(
            onboarding_session_id, product_user_id, correlation_id, status,
            created_at, expires_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, 'open', clock_timestamp(),
                 clock_timestamp() + INTERVAL '1 day')",
    )
    .bind(uuid_text(&seeds.session))
    .bind(&owner)
    .bind(uuid_text(&seeds.correlation))
    .execute(pool)
    .await
    .context("seed onboarding session")?;
    sqlx::query(
        "INSERT INTO onboarding.experiment_assignments(
            assignment_id, product_user_id, experiment_id, experiment_version, variant,
            bucket, assignment_rule_version, eligibility_policy_version, assigned_at)
         VALUES ($1::uuid, $2::uuid, $3, 1, $4, 1, 'layout-v1', 'adult-confirmed-v1',
                 clock_timestamp())",
    )
    .bind(uuid_text(&seeds.assignment))
    .bind(&owner)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(seeds.variant)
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
                 $7::uuid, 1, $8, clock_timestamp(), clock_timestamp(),
                 clock_timestamp() + INTERVAL '1 hour',
                 $9::uuid, $10, clock_timestamp())",
    )
    .bind(uuid_text(&seeds.issued_document))
    .bind(uuid_text(&seeds.session))
    .bind(&owner)
    .bind(uuid_text(&seeds.issued_operation))
    .bind(uuid_text(&seeds.correlation))
    .bind(seeds.issued_binding.to_canonical_uuid_text())
    .bind(uuid_text(&seeds.assignment))
    .bind(seeds.variant)
    .bind(uuid_text(&seeds.correlation))
    .bind(seeds.timing_key)
    .execute(pool)
    .await
    .context("seed issued resolution")?;

    const EXPOSURE_AT: &str = "2026-01-01T00:00:00Z";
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
                 $8::timestamptz, $8::timestamptz, $9::uuid, $10, 1,
                 'counted', $8::timestamptz, $8::timestamptz)",
    )
    .bind(uuid_text(&seeds.event))
    .bind(&owner)
    .bind(uuid_text(&seeds.session))
    .bind(uuid_text(&seeds.issued_document))
    .bind(uuid_text(&seeds.correlation))
    .bind(seeds.hmac_nibble)
    .bind(seeds.hmac_key)
    .bind(EXPOSURE_AT)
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
                 $9::timestamptz, $9::timestamptz, 'online_received', 'timing-v1')",
    )
    .bind(uuid_text(&seeds.exposure))
    .bind(&owner)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(uuid_text(&seeds.assignment))
    .bind(uuid_text(&seeds.event))
    .bind(uuid_text(&seeds.session))
    .bind(uuid_text(&seeds.issued_document))
    .bind(seeds.variant)
    .bind(EXPOSURE_AT)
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
                 $5::uuid, $6::uuid, clock_timestamp(), clock_timestamp())",
    )
    .bind(uuid_text(&seeds.product_fact))
    .bind(seeds.hmac_nibble)
    .bind(&owner)
    .bind(uuid_text(&seeds.event))
    .bind(uuid_text(&seeds.session))
    .bind(uuid_text(&seeds.issued_document))
    .execute(pool)
    .await
    .context("seed product fact")?;
    sqlx::query(
        "INSERT INTO onboarding.profile_completion_projections(
            language_set_id, source_event_id, product_user_id, operation_id,
            onboarding_session_id, document_id, accepted_at, consumed_at)
         VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid, $6::uuid,
                 clock_timestamp(), clock_timestamp())",
    )
    .bind(uuid_text(&seeds.language_set))
    .bind(uuid_text(&seeds.completion_source))
    .bind(&owner)
    .bind(uuid_text(&seeds.issued_operation))
    .bind(uuid_text(&seeds.session))
    .bind(uuid_text(&seeds.issued_document))
    .execute(pool)
    .await
    .context("seed completion projection")?;

    sqlx::query(
        "INSERT INTO onboarding.onboarding_audit_records(
            audit_id, occurred_at, category, outcome, reason, product_user_id,
            document_id, correlation_id, rule_version, details)
         VALUES (
            $1::uuid, clock_timestamp(), 'data_export', 'completed', 'owner_export',
            $2::uuid, $3::uuid, $4::uuid, 'onboarding-audit-v1', $5::jsonb)",
    )
    .bind(uuid_text(&seeds.onboarding_audit))
    .bind(&owner)
    .bind(uuid_text(&seeds.issued_document))
    .bind(uuid_text(&seeds.correlation))
    .bind(serde_json::json!({"retention_action": "export"}))
    .execute(pool)
    .await
    .context("seed onboarding audit")?;
    Ok(())
}

fn assert_trust_material_absent(rendered: &str, seeds: &OwnerSeeds) {
    let lowered = rendered.to_ascii_lowercase();
    assert!(
        !lowered.contains(seeds.hmac_key),
        "export debug must omit event HMAC key id"
    );
    assert!(
        !lowered.contains(seeds.timing_key),
        "export debug must omit timing-anchor key id"
    );
    assert!(
        !lowered.contains("canonical_payload_hmac"),
        "export debug must omit HMAC field names"
    );
    assert!(
        !lowered.contains(DELETED_DIGEST_KEY),
        "export debug must omit deleted-identity digest key ids"
    );
    assert!(
        !rendered.contains(&seeds.subject),
        "export debug must not leak the raw external subject"
    );
}

fn assert_owner_scoped<T>(
    items: &[T],
    expected_len: usize,
    owner: ProductUserId,
    owner_of: impl Fn(&T) -> ProductUserId,
) {
    assert_eq!(items.len(), expected_len);
    assert!(
        items.iter().all(|item| owner_of(item) == owner),
        "every exported record must belong to the requesting owner"
    );
}

fn assert_present_owner<T>(
    record: Option<&T>,
    owner: ProductUserId,
    owner_of: impl Fn(&T) -> ProductUserId,
) -> &T {
    let record = record.expect("seeded owner record must be present");
    assert_eq!(owner_of(record), owner);
    record
}

fn assert_tombstone_debug_omits_binding(rendered: &str) {
    assert!(
        !rendered.to_ascii_lowercase().contains("account_binding"),
        "tombstone debug must omit account-binding fields"
    );
}

fn assert_language_set_matches(
    set: &language_profile::application::ExportedLanguageSet,
    selection: &RoleSelection,
) {
    assert_eq!(
        set.native_option_id(),
        LanguageOptionId::parse(&selection.native_option_id).expect("native option")
    );
    assert_eq!(
        set.learning_option_id(),
        LanguageOptionId::parse(&selection.learning_option_id).expect("learning option")
    );
    let expected: Vec<LanguageOptionId> = selection
        .target_option_ids
        .iter()
        .map(|id| LanguageOptionId::parse(id).expect("target option"))
        .collect();
    assert_eq!(set.target_option_ids(), expected.as_slice());
    assert_eq!(set.version().get(), 1);
    assert_eq!(set.accepted_catalogue_version().get(), 1);
}

async fn identity_export(db: &IsolatedDatabase) -> Result<IdentityExport> {
    Ok(identity_access::interface::export::export_contribution(
        runtime_role_pool(db, "lewo_identity_access").await?,
    ))
}

async fn profile_export(db: &IsolatedDatabase) -> Result<ProfileExport> {
    let audit = ProfileAuditPolicy::new(Arc::new(DiscardingProfileAudit), "profile-audit-v1")
        .expect("profile audit policy");
    Ok(language_profile::interface::export::export_contribution(
        runtime_role_pool(db, "lewo_language_profile").await?,
        audit,
    ))
}

async fn onboarding_export(db: &IsolatedDatabase) -> Result<OnboardingExport> {
    let audit =
        OnboardingAuditPolicy::new(Arc::new(DiscardingOnboardingAudit), "onboarding-audit-v1")
            .expect("onboarding audit policy");
    Ok(onboarding::interface::export::export_contribution(
        runtime_role_pool(db, "lewo_onboarding").await?,
        audit,
    ))
}

#[tokio::test]
async fn owner_export_fixture_family_contributions_are_isolated_to_the_requesting_owner()
-> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("owner_export_iso").await?;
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
    seed_identity(&admin, &a).await?;
    seed_identity(&admin, &b).await?;
    sqlx::query(
        "INSERT INTO identity_access.deleted_identity_tombstones(
            identity_digest, digest_key_id, blocked_until, created_at)
         VALUES (
            decode(repeat('17', 32), 'hex'), $1,
            clock_timestamp() + interval '180 days', clock_timestamp())",
    )
    .bind(DELETED_DIGEST_KEY)
    .execute(&admin)
    .await
    .context("seed deleted-identity tombstone")?;
    seed_language_profile(&admin, &a, &a_case.attempt).await?;
    seed_language_profile(&admin, &b, &b_case.attempt).await?;
    activate_layout_experiment(&admin).await?;
    seed_onboarding(&admin, &a).await?;
    seed_onboarding(&admin, &b).await?;

    let identity = identity_export(&db).await?;
    let profile = profile_export(&db).await?;
    let onboarding = onboarding_export(&db).await?;

    let identity_a = identity
        .contribute(IdentityExportCommand::new(a.owner))
        .await
        .context("identity export owner A")?;
    let identity_b = identity
        .contribute(IdentityExportCommand::new(b.owner))
        .await
        .context("identity export owner B")?;
    assert_eq!(identity_a.product_user_id(), a.owner);
    assert_eq!(identity_b.product_user_id(), b.owner);
    assert!(identity_a.product_user_created_at().is_some());
    assert!(identity_b.product_user_created_at().is_some());
    assert_owner_scoped(identity_a.mappings(), 1, a.owner, |mapping| {
        mapping.product_user_id()
    });
    assert_owner_scoped(identity_b.mappings(), 1, b.owner, |mapping| {
        mapping.product_user_id()
    });
    assert_eq!(
        identity_a.mappings()[0]
            .external_identity()
            .subject()
            .as_str(),
        a.subject
    );
    assert_eq!(
        identity_b.mappings()[0]
            .external_identity()
            .subject()
            .as_str(),
        b.subject
    );
    assert_ne!(
        identity_a.mappings()[0]
            .external_identity()
            .subject()
            .as_str(),
        identity_b.mappings()[0]
            .external_identity()
            .subject()
            .as_str()
    );
    assert_owner_scoped(identity_a.audit_records(), 1, a.owner, |record| {
        record.product_user_id()
    });
    assert_owner_scoped(identity_b.audit_records(), 1, b.owner, |record| {
        record.product_user_id()
    });

    let profile_a = profile
        .contribute(ProfileExportCommand::new(a.owner, None))
        .await
        .context("profile export owner A")?;
    let profile_b = profile
        .contribute(ProfileExportCommand::new(b.owner, None))
        .await
        .context("profile export owner B")?;
    assert_eq!(profile_a.product_user_id(), a.owner);
    assert_eq!(profile_b.product_user_id(), b.owner);
    let head_a = assert_present_owner(profile_a.profile_head(), a.owner, |head| {
        head.product_user_id()
    });
    let head_b = assert_present_owner(profile_b.profile_head(), b.owner, |head| {
        head.product_user_id()
    });
    assert_eq!(head_a.account_binding_id(), a.head_binding);
    assert_eq!(head_b.account_binding_id(), b.head_binding);
    assert_ne!(head_a.account_binding_id(), head_b.account_binding_id());
    assert_owner_scoped(profile_a.language_sets(), 1, a.owner, |set| {
        set.product_user_id()
    });
    assert_owner_scoped(profile_b.language_sets(), 1, b.owner, |set| {
        set.product_user_id()
    });
    assert_language_set_matches(&profile_a.language_sets()[0], &a_case.attempt);
    assert_language_set_matches(&profile_b.language_sets()[0], &b_case.attempt);
    assert_ne!(
        profile_a.language_sets()[0].target_option_ids().len(),
        profile_b.language_sets()[0].target_option_ids().len()
    );
    assert_owner_scoped(profile_a.full_operations(), 1, a.owner, |operation| {
        operation.product_user_id()
    });
    assert_owner_scoped(profile_b.full_operations(), 1, b.owner, |operation| {
        operation.product_user_id()
    });
    assert_eq!(
        profile_a.full_operations()[0].account_binding_id(),
        a.operation_binding
    );
    assert_eq!(
        profile_b.full_operations()[0].account_binding_id(),
        b.operation_binding
    );
    assert_owner_scoped(profile_a.tombstones(), 1, a.owner, |tombstone| {
        tombstone.product_user_id()
    });
    assert_owner_scoped(profile_b.tombstones(), 1, b.owner, |tombstone| {
        tombstone.product_user_id()
    });
    assert_tombstone_debug_omits_binding(&format!("{:?}", profile_a.tombstones()[0]));
    assert_tombstone_debug_omits_binding(&format!("{:?}", profile_b.tombstones()[0]));
    assert_owner_scoped(profile_a.audit_records(), 1, a.owner, |record| {
        record.product_user_id()
    });
    assert_owner_scoped(profile_b.audit_records(), 1, b.owner, |record| {
        record.product_user_id()
    });

    let onboarding_a = onboarding
        .contribute(OnboardingExportCommand::new(a.owner, None))
        .await
        .context("onboarding export owner A")?;
    let onboarding_b = onboarding
        .contribute(OnboardingExportCommand::new(b.owner, None))
        .await
        .context("onboarding export owner B")?;
    assert_eq!(onboarding_a.product_user_id(), a.owner);
    assert_eq!(onboarding_b.product_user_id(), b.owner);
    assert_owner_scoped(onboarding_a.sessions(), 1, a.owner, |session| {
        session.product_user_id()
    });
    assert_owner_scoped(onboarding_b.sessions(), 1, b.owner, |session| {
        session.product_user_id()
    });
    assert_owner_scoped(onboarding_a.resolutions(), 1, a.owner, |resolution| {
        resolution.product_user_id()
    });
    assert_owner_scoped(onboarding_b.resolutions(), 1, b.owner, |resolution| {
        resolution.product_user_id()
    });
    assert_eq!(
        onboarding_a.resolutions()[0].resolution_state(),
        ScreenResolutionState::Issued
    );
    assert_eq!(
        onboarding_b.resolutions()[0].resolution_state(),
        ScreenResolutionState::Issued
    );
    assert_eq!(
        onboarding_a.resolutions()[0].account_binding_id(),
        Some(a.issued_binding)
    );
    assert_eq!(
        onboarding_b.resolutions()[0].account_binding_id(),
        Some(b.issued_binding)
    );
    let assignment_a = assert_present_owner(onboarding_a.assignment(), a.owner, |assignment| {
        assignment.product_user_id
    });
    let assignment_b = assert_present_owner(onboarding_b.assignment(), b.owner, |assignment| {
        assignment.product_user_id
    });
    assert_ne!(assignment_a.variant, assignment_b.variant);
    assert_owner_scoped(onboarding_a.events(), 1, a.owner, |event| {
        event.product_user_id()
    });
    assert_owner_scoped(onboarding_b.events(), 1, b.owner, |event| {
        event.product_user_id()
    });
    assert_eq!(
        onboarding_a.events()[0].event_type(),
        "experiment_variant_rendered"
    );
    assert_eq!(
        onboarding_b.events()[0].event_type(),
        "experiment_variant_rendered"
    );
    assert_present_owner(onboarding_a.counted_exposure(), a.owner, |exposure| {
        exposure.product_user_id()
    });
    assert_present_owner(onboarding_b.counted_exposure(), b.owner, |exposure| {
        exposure.product_user_id()
    });
    assert_owner_scoped(onboarding_a.product_facts(), 1, a.owner, |fact| {
        fact.product_user_id()
    });
    assert_owner_scoped(onboarding_b.product_facts(), 1, b.owner, |fact| {
        fact.product_user_id()
    });
    assert_owner_scoped(onboarding_a.completions(), 1, a.owner, |completion| {
        completion.product_user_id()
    });
    assert_owner_scoped(onboarding_b.completions(), 1, b.owner, |completion| {
        completion.product_user_id()
    });
    assert_owner_scoped(onboarding_a.audit_records(), 1, a.owner, |record| {
        record.product_user_id()
    });
    assert_owner_scoped(onboarding_b.audit_records(), 1, b.owner, |record| {
        record.product_user_id()
    });

    let unknown = synthetic_owner(9);
    let identity_unknown = identity
        .contribute(IdentityExportCommand::new(unknown))
        .await
        .context("identity export unknown after two-owner seed")?;
    assert_eq!(identity_unknown.product_user_id(), unknown);
    assert!(identity_unknown.product_user_created_at().is_none());
    assert!(identity_unknown.mappings().is_empty());
    assert!(identity_unknown.audit_records().is_empty());
    let profile_unknown = profile
        .contribute(ProfileExportCommand::new(unknown, None))
        .await
        .context("profile export unknown after two-owner seed")?;
    assert_eq!(profile_unknown.product_user_id(), unknown);
    assert!(profile_unknown.profile_head().is_none());
    assert!(profile_unknown.language_sets().is_empty());
    assert!(profile_unknown.full_operations().is_empty());
    assert!(profile_unknown.tombstones().is_empty());
    assert!(profile_unknown.audit_records().is_empty());
    let onboarding_unknown = onboarding
        .contribute(OnboardingExportCommand::new(unknown, None))
        .await
        .context("onboarding export unknown after two-owner seed")?;
    assert_eq!(onboarding_unknown.product_user_id(), unknown);
    assert!(onboarding_unknown.sessions().is_empty());
    assert!(onboarding_unknown.resolutions().is_empty());
    assert!(onboarding_unknown.assignment().is_none());
    assert!(onboarding_unknown.events().is_empty());
    assert!(onboarding_unknown.product_facts().is_empty());
    assert!(onboarding_unknown.counted_exposure().is_none());
    assert!(onboarding_unknown.completions().is_empty());
    assert!(onboarding_unknown.audit_records().is_empty());

    let rendered = format!(
        "{identity_a:?}{identity_b:?}{profile_a:?}{profile_b:?}{onboarding_a:?}{onboarding_b:?}"
    );
    assert_trust_material_absent(&rendered, &a);
    assert_trust_material_absent(&rendered, &b);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn owner_export_unknown_owner_contributions_are_empty_and_non_enumerating() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("owner_export_unk").await?;
    migrate(&db).await?;
    let unknown = synthetic_owner(9);

    let identity = identity_export(&db)
        .await?
        .contribute(IdentityExportCommand::new(unknown))
        .await
        .context("identity export unknown")?;
    assert_eq!(identity.product_user_id(), unknown);
    assert!(identity.product_user_created_at().is_none());
    assert!(identity.mappings().is_empty());
    assert!(identity.audit_records().is_empty());

    let profile = profile_export(&db)
        .await?
        .contribute(ProfileExportCommand::new(unknown, None))
        .await
        .context("profile export unknown")?;
    assert_eq!(profile.product_user_id(), unknown);
    assert!(profile.profile_head().is_none());
    assert!(profile.language_sets().is_empty());
    assert!(profile.full_operations().is_empty());
    assert!(profile.tombstones().is_empty());
    assert!(profile.audit_records().is_empty());

    let onboarding = onboarding_export(&db)
        .await?
        .contribute(OnboardingExportCommand::new(unknown, None))
        .await
        .context("onboarding export unknown")?;
    assert_eq!(onboarding.product_user_id(), unknown);
    assert!(onboarding.sessions().is_empty());
    assert!(onboarding.resolutions().is_empty());
    assert!(onboarding.assignment().is_none());
    assert!(onboarding.events().is_empty());
    assert!(onboarding.product_facts().is_empty());
    assert!(onboarding.counted_exposure().is_none());
    assert!(onboarding.completions().is_empty());
    assert!(onboarding.audit_records().is_empty());

    db.cleanup().await?;
    Ok(())
}
