//! T280 owner-scoped deletion contribution suite (`deletion_contribution_*`).
//!
//! Two synthetic owners and the `profile/role-invariants` fixture family. A valid
//! deletion instruction immediately denies identity access and deletes or irreversibly
//! de-identifies that owner's FR-SEC-007 inventory (mappings, LanguageSet history,
//! operations, assignments, exposures, onboarding events, and audit links) while the
//! other owner remains intact (RISK-012, quickstart §11). Orchestration is out of scope.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use async_trait::async_trait;
use identity_access::application::ports::{
    AppendIdentityAuditRecord, IdentityAudit, IdentityAuditAppended, IdentityAuditError,
};
use identity_access::application::{
    DeletionCleanupOutcome as IdentityCleanup, DeletionContribution as IdentityDeletion,
    DeletionContributionCommand as IdentityDeletionCommand, IdentityAuditPolicy,
    IdentityDeletionActionOutcome, ImmediateAccessDenial,
};
use identity_access::domain::product_user::PolicyLifecycle;
use language_profile::application::ports::profile_audit::{
    AppendProfileAuditRecord, ProfileAudit, ProfileAuditAppended, ProfileAuditError,
};
use language_profile::application::{
    DeletionCleanupOutcome as ProfileCleanup, DeletionContribution as ProfileDeletion,
    DeletionContributionCommand as ProfileDeletionCommand, ProfileAuditPolicy,
    ProfileDataActionOutcome,
};
use language_profile::domain::catalogue::{
    CatalogueInput, LanguageOptionInput, ValidatedCatalogue,
};
use language_profile::interface::catalogue_runtime::CatalogueRuntime;
use onboarding::application::ports::{
    AppendOnboardingAuditRecord, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID, OnboardingAudit,
    OnboardingAuditAppended, OnboardingAuditError,
};
use onboarding::application::{
    DeletionCleanupOutcome as OnboardingCleanup, DeletionContribution as OnboardingDeletion,
    DeletionContributionCommand as OnboardingDeletionCommand, OnboardingAuditPolicy,
    OnboardingDataActionOutcome,
};
use serde::Deserialize;
use shared_kernel::{AccountBindingId, ProductUserId, ServerClock};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{
    FixedClock, FixtureLoader, IsolatedDatabase, PostgresTestEnv, lewo_test_fixtures_root,
    synthetic_account, synthetic_owner,
};

const FAMILY: &str = "profile/role-invariants";
const FAMILY_DIR: &str = "profile/role-invariants";
const OWNER_A_FIXTURE: &str = "valid-one-target";
const OWNER_B_FIXTURE: &str = "valid-five-targets";
const DELETED_DIGEST_KEY: &str = "synthetic-deletion-tombstone-key-v1";
const HMAC_KEY_A: &str = "event-hmac-key-owner-a";
const HMAC_KEY_B: &str = "event-hmac-key-owner-b";
const TIMING_KEY_A: &str = "timing-anchor-key-owner-a";
const TIMING_KEY_B: &str = "timing-anchor-key-owner-b";
const NON_REBINDING_HORIZON: Duration = Duration::from_secs(180 * 24 * 60 * 60);
const DELETED_IDENTITY_SECRET: [u8; 32] = [0x5a; 32];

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

struct DiscardingIdentityAudit;

#[async_trait]
impl IdentityAudit for DiscardingIdentityAudit {
    async fn append(
        &self,
        _record: AppendIdentityAuditRecord,
    ) -> Result<IdentityAuditAppended, IdentityAuditError> {
        Ok(IdentityAuditAppended)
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

async fn count_owner_sql(pool: &PgPool, sql: &'static str, owner: ProductUserId) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(sql)
        .bind(owner_text(owner))
        .fetch_one(pool)
        .await?;
    Ok(count)
}

async fn count_binding_sql(
    pool: &PgPool,
    sql: &'static str,
    binding: AccountBindingId,
) -> Result<i64> {
    let count: i64 = sqlx::query_scalar(sql)
        .bind(binding.to_canonical_uuid_text())
        .fetch_one(pool)
        .await?;
    Ok(count)
}

async fn identity_deletion(db: &IsolatedDatabase) -> Result<IdentityDeletion> {
    let audit = IdentityAuditPolicy::new(
        Arc::new(DiscardingIdentityAudit),
        "system",
        "identity-audit-v1",
    )
    .expect("identity audit policy");
    let clock: Arc<dyn ServerClock + Send + Sync> =
        Arc::new(FixedClock::from_unix_micros(4_000_000_000_000_000));
    identity_access::interface::deletion::deletion_contribution(
        runtime_role_pool(db, "lewo_identity_access").await?,
        DELETED_IDENTITY_SECRET.to_vec(),
        clock,
        NON_REBINDING_HORIZON,
        audit,
    )
    .context("construct identity deletion contribution")
}

async fn profile_deletion(db: &IsolatedDatabase) -> Result<ProfileDeletion> {
    let audit = ProfileAuditPolicy::new(Arc::new(DiscardingProfileAudit), "profile-audit-v1")
        .expect("profile audit policy");
    Ok(
        language_profile::interface::deletion::deletion_contribution(
            runtime_role_pool(db, "lewo_language_profile").await?,
            audit,
        ),
    )
}

async fn onboarding_deletion(db: &IsolatedDatabase) -> Result<OnboardingDeletion> {
    let audit =
        OnboardingAuditPolicy::new(Arc::new(DiscardingOnboardingAudit), "onboarding-audit-v1")
            .expect("onboarding audit policy");
    Ok(onboarding::interface::deletion::deletion_contribution(
        runtime_role_pool(db, "lewo_onboarding").await?,
        audit,
    ))
}

fn assert_trust_material_absent(rendered: &str, seeds: &OwnerSeeds) {
    let lowered = rendered.to_ascii_lowercase();
    assert!(
        !lowered.contains(seeds.hmac_key),
        "deletion debug must omit event HMAC key id"
    );
    assert!(
        !lowered.contains(seeds.timing_key),
        "deletion debug must omit timing-anchor key id"
    );
    assert!(
        !lowered.contains("canonical_payload_hmac"),
        "deletion debug must omit HMAC field names"
    );
    assert!(
        !lowered.contains(DELETED_DIGEST_KEY),
        "deletion debug must omit deleted-identity digest key ids"
    );
    assert!(
        !rendered.contains(&seeds.subject),
        "deletion debug must not leak the raw external subject"
    );
    assert!(
        !lowered.contains("account_binding"),
        "deletion debug must omit account-binding fields"
    );
    assert!(
        !rendered.contains(&seeds.head_binding.to_canonical_uuid_text()),
        "deletion debug must omit the deleted head binding"
    );
}

async fn assert_owner_personal_data_removed(admin: &PgPool, seeds: &OwnerSeeds) -> Result<()> {
    let owner = seeds.owner;
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM identity_access.external_identity_mappings
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        0
    );
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM identity_access.identity_audit_records
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        0
    );
    let principal: (String, String, String) = sqlx::query_as(
        "SELECT p.issuer, p.subject, s.lifecycle_status
           FROM identity_access.policy_principals p
           INNER JOIN identity_access.account_policy_states s
                   ON s.policy_principal_id = p.policy_principal_id
          WHERE p.policy_principal_id = $1::uuid",
    )
    .bind(uuid_text(&seeds.principal))
    .fetch_one(admin)
    .await
    .context("load de-identified principal")?;
    assert!(
        principal.0.starts_with("lewo.deleted-identity:"),
        "issuer must be irreversibly de-identified"
    );
    assert_eq!(principal.1, "deidentified");
    assert_eq!(principal.2, PolicyLifecycle::Deleted.as_str());
    assert_ne!(principal.0, seeds.issuer);
    assert_ne!(principal.1, seeds.subject);

    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM language_profile.language_profiles
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        0
    );
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM language_profile.language_sets
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        0
    );
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM language_profile.profile_operations
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        0
    );
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM language_profile.operation_nonreuse_tombstones
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        2
    );
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM language_profile.profile_audit_records
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        0
    );
    assert_eq!(
        count_binding_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM language_profile.language_profiles
              WHERE account_binding_id = $1::uuid",
            seeds.head_binding,
        )
        .await?,
        0
    );
    assert_eq!(
        count_binding_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM language_profile.profile_operations
              WHERE account_binding_id = $1::uuid",
            seeds.operation_binding,
        )
        .await?,
        0
    );

    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_sessions
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        0
    );
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM onboarding.screen_document_resolutions
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        0
    );
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM onboarding.experiment_assignments
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        0
    );
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_event_ingestions
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        0
    );
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM onboarding.counted_exposures
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        0
    );
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_product_facts
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        0
    );
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM onboarding.profile_completion_projections
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        0
    );
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_audit_records
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        0
    );
    assert_eq!(
        count_binding_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM onboarding.screen_document_resolutions
              WHERE account_binding_id = $1::uuid",
            seeds.issued_binding,
        )
        .await?,
        0
    );
    Ok(())
}

async fn assert_owner_personal_data_intact(admin: &PgPool, seeds: &OwnerSeeds) -> Result<()> {
    let owner = seeds.owner;
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM identity_access.external_identity_mappings
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        1
    );
    let principal: (String, String, String) = sqlx::query_as(
        "SELECT p.issuer, p.subject, s.lifecycle_status
           FROM identity_access.policy_principals p
           INNER JOIN identity_access.account_policy_states s
                   ON s.policy_principal_id = p.policy_principal_id
          WHERE p.policy_principal_id = $1::uuid",
    )
    .bind(uuid_text(&seeds.principal))
    .fetch_one(admin)
    .await
    .context("load intact principal")?;
    assert_eq!(principal.0, seeds.issuer);
    assert_eq!(principal.1, seeds.subject);
    assert_eq!(principal.2, PolicyLifecycle::Active.as_str());
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM language_profile.language_profiles
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        1
    );
    assert_eq!(
        count_binding_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM language_profile.language_profiles
              WHERE account_binding_id = $1::uuid",
            seeds.head_binding,
        )
        .await?,
        1
    );
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM language_profile.profile_operations
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        1
    );
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM onboarding.onboarding_sessions
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        1
    );
    assert_eq!(
        count_binding_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM onboarding.screen_document_resolutions
              WHERE account_binding_id = $1::uuid",
            seeds.issued_binding,
        )
        .await?,
        1
    );
    assert_eq!(
        count_owner_sql(
            admin,
            "SELECT COUNT(*)::bigint FROM onboarding.experiment_assignments
              WHERE product_user_id = $1::uuid",
            owner,
        )
        .await?,
        1
    );
    Ok(())
}

async fn seed_two_owners(admin: &PgPool) -> Result<(OwnerSeeds, OwnerSeeds)> {
    let family = Family::load()?;
    CatalogueRuntime::new(admin.clone())
        .repository()
        .publish(&family.catalogue)
        .await
        .context("publish role-invariants catalogue")?;
    let a = owner_a();
    let b = owner_b();
    seed_identity(admin, &a).await?;
    seed_identity(admin, &b).await?;
    sqlx::query(
        "INSERT INTO identity_access.deleted_identity_tombstones(
            identity_digest, digest_key_id, blocked_until, created_at)
         VALUES (
            decode(repeat('17', 32), 'hex'), $1,
            clock_timestamp() + interval '180 days', clock_timestamp())",
    )
    .bind(DELETED_DIGEST_KEY)
    .execute(admin)
    .await
    .context("seed unrelated deleted-identity tombstone")?;
    seed_language_profile(admin, &a, &family.case(OWNER_A_FIXTURE)?.attempt).await?;
    seed_language_profile(admin, &b, &family.case(OWNER_B_FIXTURE)?.attempt).await?;
    activate_layout_experiment(admin).await?;
    seed_onboarding(admin, &a).await?;
    seed_onboarding(admin, &b).await?;
    Ok((a, b))
}

#[tokio::test]
async fn deletion_contribution_two_owners_deidentify_only_the_requested_owner() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("deletion_contribution_iso")
        .await?;
    migrate(&db).await?;
    let admin = db.connect_pool().await?;
    let (a, b) = seed_two_owners(&admin).await?;
    let tombstones_before: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM identity_access.deleted_identity_tombstones",
    )
    .fetch_one(&admin)
    .await?;

    let identity = identity_deletion(&db).await?;
    let profile = profile_deletion(&db).await?;
    let onboarding = onboarding_deletion(&db).await?;

    let identity_first = identity
        .contribute(IdentityDeletionCommand::new(a.owner, None))
        .await
        .context("identity deletion owner A")?;
    assert_eq!(
        identity_first.outcome(),
        IdentityDeletionActionOutcome::Completed
    );
    assert_eq!(
        identity_first.access_denial(),
        ImmediateAccessDenial::Denied {
            lifecycle: PolicyLifecycle::DeletionPending,
        }
    );
    assert_eq!(identity_first.cleanup(), IdentityCleanup::Cleaned);

    let profile_first = profile
        .contribute(ProfileDeletionCommand::new(a.owner, None))
        .await
        .context("profile deletion owner A")?;
    assert_eq!(profile_first.outcome(), ProfileDataActionOutcome::Completed);
    assert_eq!(profile_first.cleanup(), ProfileCleanup::Cleaned);
    assert_eq!(profile_first.tombstones().len(), 2);
    assert!(
        profile_first
            .tombstones()
            .iter()
            .all(|tombstone| tombstone.product_user_id() == a.owner)
    );
    let tombstone_debug = format!("{:?}", profile_first.tombstones());
    assert!(
        !tombstone_debug
            .to_ascii_lowercase()
            .contains("account_binding")
    );
    assert!(!tombstone_debug.contains(&a.head_binding.to_canonical_uuid_text()));
    assert!(!tombstone_debug.contains(&a.operation_binding.to_canonical_uuid_text()));

    let onboarding_first = onboarding
        .contribute(OnboardingDeletionCommand::new(a.owner, None))
        .await
        .context("onboarding deletion owner A")?;
    assert_eq!(
        onboarding_first.outcome(),
        OnboardingDataActionOutcome::Completed
    );
    assert_eq!(onboarding_first.cleanup(), OnboardingCleanup::Cleaned);

    assert_owner_personal_data_removed(&admin, &a).await?;
    assert_owner_personal_data_intact(&admin, &b).await?;
    let tombstones_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM identity_access.deleted_identity_tombstones",
    )
    .fetch_one(&admin)
    .await?;
    ensure!(
        tombstones_after > tombstones_before,
        "owner deletion must retain a binding-free deleted-identity digest tombstone"
    );
    let unrelated_tombstone: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM identity_access.deleted_identity_tombstones
          WHERE digest_key_id = $1",
    )
    .bind(DELETED_DIGEST_KEY)
    .fetch_one(&admin)
    .await?;
    assert_eq!(unrelated_tombstone, 1);

    let identity_retry = identity
        .contribute(IdentityDeletionCommand::new(a.owner, None))
        .await
        .context("identity deletion retry")?;
    assert_eq!(
        identity_retry.outcome(),
        IdentityDeletionActionOutcome::AlreadyApplied
    );
    assert_eq!(
        identity_retry.access_denial(),
        ImmediateAccessDenial::AlreadyDenied {
            lifecycle: PolicyLifecycle::Deleted,
        }
    );
    assert_eq!(identity_retry.cleanup(), IdentityCleanup::AlreadyCleaned);

    let profile_retry = profile
        .contribute(ProfileDeletionCommand::new(a.owner, None))
        .await
        .context("profile deletion retry")?;
    assert_eq!(
        profile_retry.outcome(),
        ProfileDataActionOutcome::AlreadyApplied
    );
    assert_eq!(profile_retry.cleanup(), ProfileCleanup::AlreadyCleaned);
    assert_eq!(profile_retry.tombstones().len(), 2);

    let onboarding_retry = onboarding
        .contribute(OnboardingDeletionCommand::new(a.owner, None))
        .await
        .context("onboarding deletion retry")?;
    assert_eq!(
        onboarding_retry.outcome(),
        OnboardingDataActionOutcome::AlreadyApplied
    );
    assert_eq!(onboarding_retry.cleanup(), OnboardingCleanup::NotApplicable);

    assert_owner_personal_data_removed(&admin, &a).await?;
    assert_owner_personal_data_intact(&admin, &b).await?;

    let unknown = synthetic_owner(9);
    let identity_unknown = identity
        .contribute(IdentityDeletionCommand::new(unknown, None))
        .await
        .context("identity deletion unknown")?;
    assert_eq!(
        identity_unknown.outcome(),
        IdentityDeletionActionOutcome::AlreadyApplied
    );
    assert_eq!(
        identity_unknown.access_denial(),
        ImmediateAccessDenial::UnknownOwner
    );
    assert_eq!(identity_unknown.cleanup(), IdentityCleanup::NotApplicable);
    let profile_unknown = profile
        .contribute(ProfileDeletionCommand::new(unknown, None))
        .await
        .context("profile deletion unknown")?;
    assert_eq!(
        profile_unknown.outcome(),
        ProfileDataActionOutcome::AlreadyApplied
    );
    assert_eq!(profile_unknown.cleanup(), ProfileCleanup::NotApplicable);
    assert!(profile_unknown.tombstones().is_empty());
    let onboarding_unknown = onboarding
        .contribute(OnboardingDeletionCommand::new(unknown, None))
        .await
        .context("onboarding deletion unknown")?;
    assert_eq!(
        onboarding_unknown.outcome(),
        OnboardingDataActionOutcome::AlreadyApplied
    );
    assert_eq!(
        onboarding_unknown.cleanup(),
        OnboardingCleanup::NotApplicable
    );

    let rendered = format!(
        "{identity_first:?}{identity_retry:?}{profile_first:?}{profile_retry:?}\
         {onboarding_first:?}{onboarding_retry:?}"
    );
    assert_trust_material_absent(&rendered, &a);
    assert_trust_material_absent(&rendered, &b);

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn deletion_contribution_unknown_owner_is_non_enumerating_already_applied() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env
        .create_isolated_database("deletion_contribution_unk")
        .await?;
    migrate(&db).await?;
    let unknown = synthetic_owner(9);

    let identity = identity_deletion(&db)
        .await?
        .contribute(IdentityDeletionCommand::new(unknown, None))
        .await
        .context("identity deletion unknown")?;
    assert_eq!(
        identity.outcome(),
        IdentityDeletionActionOutcome::AlreadyApplied
    );
    assert_eq!(
        identity.access_denial(),
        ImmediateAccessDenial::UnknownOwner
    );
    assert_eq!(identity.cleanup(), IdentityCleanup::NotApplicable);

    let profile = profile_deletion(&db)
        .await?
        .contribute(ProfileDeletionCommand::new(unknown, None))
        .await
        .context("profile deletion unknown")?;
    assert_eq!(profile.outcome(), ProfileDataActionOutcome::AlreadyApplied);
    assert_eq!(profile.cleanup(), ProfileCleanup::NotApplicable);
    assert!(profile.tombstones().is_empty());

    let onboarding = onboarding_deletion(&db)
        .await?
        .contribute(OnboardingDeletionCommand::new(unknown, None))
        .await
        .context("onboarding deletion unknown")?;
    assert_eq!(
        onboarding.outcome(),
        OnboardingDataActionOutcome::AlreadyApplied
    );
    assert_eq!(onboarding.cleanup(), OnboardingCleanup::NotApplicable);

    db.cleanup().await?;
    Ok(())
}
