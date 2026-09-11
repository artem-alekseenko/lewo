//! Module-owned construction of event ingestion without exposing crypto internals.

use std::sync::Arc;

use shared_kernel::{ServerClock, ServerInstant};
use sqlx::PgPool;

use super::onboarding_runtime::OnboardingRuntimeError;
use crate::application::audit_policy::OnboardingAuditPolicy;
use crate::application::ingest_onboarding_event::IngestOnboardingEvent;
use crate::application::ports::assignment_repository::ExperimentAssignmentRepository;
use crate::application::ports::onboarding_audit::OnboardingAudit;
use crate::application::ports::timing_anchor::TimingAnchorVerifier;
use crate::infrastructure::crypto::event_digest::{
    ActiveEventDigestKey, EVENT_DEDUPLICATION_PERIOD_MICROS, EVENT_DIGEST_ENCODING_VERSION,
    EventDigest, EventDigestKeyMaterial, EventDigestKeyPurpose, EventDigestKeyRing,
};
use crate::infrastructure::repositories::assignment_repository::SqlxExperimentAssignmentRepository;
use crate::infrastructure::repositories::event_ingestion_adapter::SqlxOnboardingEventIngestion;
use crate::infrastructure::repositories::event_repository::SqlxEventRepository;
use crate::infrastructure::repositories::exposure_repository::SqlxCountedExposureRepository;
use crate::infrastructure::repositories::onboarding_audit_repository::SqlxOnboardingAuditRepository;
use crate::infrastructure::repositories::product_fact_repository::SqlxProductFactRepository;

const ONBOARDING_AUDIT_RULE_VERSION: &str = "onboarding-audit-v1";
const MICROS_PER_SECOND: i64 = 1_000_000;
const DAY_MICROS: i64 = 86_400 * MICROS_PER_SECOND;
const ACTIVE_SIGN_WINDOW_MICROS: i64 = 30 * DAY_MICROS;

/// Construct the event-ingestion use case from HMAC secret bytes and a server clock.
pub fn ingest_onboarding_event_from_secret(
    pool: PgPool,
    event_digest_secret: Vec<u8>,
    verifier: Arc<dyn TimingAnchorVerifier>,
    clock: Arc<dyn ServerClock + Send + Sync>,
) -> Result<IngestOnboardingEvent, OnboardingRuntimeError> {
    let digest = event_digest_from_secret(event_digest_secret, Arc::clone(&clock))?;
    let events = SqlxEventRepository::new(pool.clone(), digest);
    let facts = SqlxProductFactRepository::new(pool.clone());
    let exposures = SqlxCountedExposureRepository::new(pool.clone());
    let ingestion = Arc::new(SqlxOnboardingEventIngestion::new(
        events,
        facts,
        exposures,
        pool.clone(),
    ));
    let assignments: Arc<dyn ExperimentAssignmentRepository> =
        Arc::new(SqlxExperimentAssignmentRepository::new(pool.clone()));
    let audit: Arc<dyn OnboardingAudit> = Arc::new(SqlxOnboardingAuditRepository::new(pool));
    let audit_policy = OnboardingAuditPolicy::new(audit, ONBOARDING_AUDIT_RULE_VERSION)
        .map_err(|_| OnboardingRuntimeError::InvalidConfiguration)?;
    Ok(IngestOnboardingEvent::new(
        ingestion,
        assignments,
        verifier,
        audit_policy,
    ))
}

/// Fail closed unless purpose-separated event-digest HMAC material is currently usable.
pub fn validate_event_digest_key_material(
    secret: Vec<u8>,
    clock: Arc<dyn ServerClock + Send + Sync>,
) -> Result<(), OnboardingRuntimeError> {
    let digest = event_digest_from_secret(secret, Arc::clone(&clock))?;
    let now = clock.now().as_unix_micros();
    let required = ServerInstant::from_unix_micros(
        now.checked_add(1_000_000)
            .ok_or(OnboardingRuntimeError::InvalidConfiguration)?,
    );
    digest
        .ensure_active_signing_coverage(required)
        .map_err(|_| OnboardingRuntimeError::InvalidConfiguration)
}

fn event_digest_from_secret(
    secret: Vec<u8>,
    clock: Arc<dyn ServerClock + Send + Sync>,
) -> Result<EventDigest, OnboardingRuntimeError> {
    let now_micros = clock.now().as_unix_micros();
    let sign_from = ServerInstant::from_unix_micros(
        now_micros
            .checked_sub(DAY_MICROS)
            .ok_or(OnboardingRuntimeError::InvalidConfiguration)?,
    );
    let sign_until = ServerInstant::from_unix_micros(
        now_micros
            .checked_add(ACTIVE_SIGN_WINDOW_MICROS)
            .ok_or(OnboardingRuntimeError::InvalidConfiguration)?,
    );
    let verify_until = ServerInstant::from_unix_micros(
        sign_until
            .as_unix_micros()
            .checked_add(EVENT_DEDUPLICATION_PERIOD_MICROS)
            .ok_or(OnboardingRuntimeError::InvalidConfiguration)?,
    );
    let material = EventDigestKeyMaterial::new(
        EventDigestKeyPurpose::event_digest(),
        EVENT_DIGEST_ENCODING_VERSION,
        secret,
    )
    .map_err(|_| OnboardingRuntimeError::InvalidConfiguration)?;
    let active = ActiveEventDigestKey::new(material, sign_from, sign_until, verify_until)
        .map_err(|_| OnboardingRuntimeError::InvalidConfiguration)?;
    let ring = EventDigestKeyRing::new(active, Vec::new())
        .map_err(|_| OnboardingRuntimeError::InvalidConfiguration)?;
    Ok(EventDigest::new(ring, clock))
}
