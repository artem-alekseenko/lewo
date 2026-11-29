//! SQLx owner-scoped onboarding export adapter (FR-SEC-006, ADR-0002, ADR-0007).
//!
//! Lookup authority is solely [`ProductUserId`]. Copied
//! `screen_document_resolutions.account_binding_id` is personal data on issued
//! resolutions, never an owner key. Draft and compatibility-unavailable rows
//! store none. Event HMAC, digest keys, and timing-anchor tokens are never queried.
//! Stored export-audit details reject binding keys and binding values.

use async_trait::async_trait;
use serde_json::Value;
use shared_kernel::{AccountBindingId, ProductUserId, ServerInstant};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};

use crate::application::audit_policy::OnboardingEventResultKind;
use crate::application::create_or_resume_screen_resolution::{
    CapabilityRuleVersion, OnboardingSessionId, ScreenCorrelationId, ScreenDocumentId,
    ScreenOperationId, ScreenResolutionState,
};
use crate::application::deliver_profile_event::{LanguageSetId, ProfileCompletionSourceEventId};
use crate::application::export_contribution::{
    ExportedCompletionProjection, ExportedCountedExposure, ExportedCountedExposureId,
    ExportedOnboardingAuditRecord, ExportedOnboardingEvent, ExportedOnboardingSession,
    ExportedOnboardingSessionStatus, ExportedProductFact, ExportedProductFactId,
    ExportedProductFactKind, ExportedScreenResolution, OnboardingExportContribution,
    OnboardingExportRepository, OnboardingExportRepositoryError,
};
use crate::application::ingest_onboarding_event::{
    CountedExposureTimingMode, IngestedOnboardingEventId,
};
use crate::application::ports::assignment_repository::{
    EligibilityPolicyVersion, ExperimentAssignment, ExperimentAssignmentBucket,
    ExperimentAssignmentId, ExperimentAssignmentVariant,
};
use crate::application::ports::experiment_configuration_repository::{
    AssignmentRuleVersion, LanguageProfileOnboardingExperimentId,
    LanguageProfileOnboardingExperimentVersion,
};
use crate::application::ports::onboarding_audit::{
    OnboardingAuditCorrelationId, OnboardingAuditDetail, OnboardingAuditDetailValue,
    OnboardingAuditDocumentId, OnboardingAuditLabel, OnboardingAuditVersion,
};

const LOAD_SESSIONS_SQL: &str = "
SELECT onboarding_session_id::pg_catalog.text AS onboarding_session_id,
       product_user_id::pg_catalog.text AS product_user_id,
       correlation_id::pg_catalog.text AS correlation_id,
       status,
       (EXTRACT(EPOCH FROM created_at) * 1000000)::bigint AS created_at_micros,
       (EXTRACT(EPOCH FROM expires_at) * 1000000)::bigint AS expires_at_micros,
       (EXTRACT(EPOCH FROM completed_at) * 1000000)::bigint AS completed_at_micros,
       (EXTRACT(EPOCH FROM last_exit_at) * 1000000)::bigint AS last_exit_at_micros
  FROM onboarding.onboarding_sessions
 WHERE product_user_id = $1::uuid
 ORDER BY created_at ASC, onboarding_session_id ASC";

const LOAD_RESOLUTIONS_SQL: &str = "
SELECT document_id::pg_catalog.text AS document_id,
       onboarding_session_id::pg_catalog.text AS onboarding_session_id,
       product_user_id::pg_catalog.text AS product_user_id,
       operation_id::pg_catalog.text AS operation_id,
       correlation_id::pg_catalog.text AS correlation_id,
       resolution_state,
       account_binding_id::pg_catalog.text AS account_binding_id,
       capability_rule_version,
       failure_reason,
       (EXTRACT(EPOCH FROM created_at) * 1000000)::bigint AS created_at_micros,
       (EXTRACT(EPOCH FROM issued_at) * 1000000)::bigint AS issued_at_micros,
       (EXTRACT(EPOCH FROM expires_at) * 1000000)::bigint AS expires_at_micros
  FROM onboarding.screen_document_resolutions
 WHERE product_user_id = $1::uuid
 ORDER BY created_at ASC, document_id ASC";

const LOAD_ASSIGNMENT_SQL: &str = "
SELECT assignment_id::pg_catalog.text AS assignment_id,
       product_user_id::pg_catalog.text AS product_user_id,
       experiment_id,
       experiment_version,
       variant,
       bucket,
       assignment_rule_version,
       eligibility_policy_version,
       (EXTRACT(EPOCH FROM assigned_at) * 1000000)::bigint AS assigned_at_micros
  FROM onboarding.experiment_assignments
 WHERE product_user_id = $1::uuid
 ORDER BY assigned_at ASC, assignment_id ASC
 LIMIT 2";

const LOAD_EVENTS_SQL: &str = "
SELECT event_id::pg_catalog.text AS event_id,
       product_user_id::pg_catalog.text AS product_user_id,
       onboarding_session_id::pg_catalog.text AS onboarding_session_id,
       document_id::pg_catalog.text AS document_id,
       event_type,
       ingestion_result,
       (EXTRACT(EPOCH FROM received_at) * 1000000)::bigint AS received_at_micros
  FROM onboarding.onboarding_event_ingestions
 WHERE product_user_id = $1::uuid
 ORDER BY received_at ASC, event_id ASC";

const LOAD_PRODUCT_FACTS_SQL: &str = "
SELECT fact_id::pg_catalog.text AS fact_id,
       fact_type,
       product_user_id::pg_catalog.text AS product_user_id,
       event_id::pg_catalog.text AS event_id,
       onboarding_session_id::pg_catalog.text AS onboarding_session_id,
       document_id::pg_catalog.text AS document_id,
       operation_id::pg_catalog.text AS operation_id,
       bounded_reason,
       (EXTRACT(EPOCH FROM occurred_at) * 1000000)::bigint AS occurred_at_micros,
       (EXTRACT(EPOCH FROM received_at) * 1000000)::bigint AS received_at_micros
  FROM onboarding.onboarding_product_facts
 WHERE product_user_id = $1::uuid
 ORDER BY occurred_at ASC, fact_id ASC";

const LOAD_COUNTED_EXPOSURE_SQL: &str = "
SELECT counted_exposure_id::pg_catalog.text AS counted_exposure_id,
       product_user_id::pg_catalog.text AS product_user_id,
       assignment_id::pg_catalog.text AS assignment_id,
       event_id::pg_catalog.text AS event_id,
       onboarding_session_id::pg_catalog.text AS onboarding_session_id,
       document_id::pg_catalog.text AS document_id,
       variant,
       (EXTRACT(EPOCH FROM canonical_exposure_at) * 1000000)::bigint AS canonical_exposure_at_micros,
       (EXTRACT(EPOCH FROM received_at) * 1000000)::bigint AS received_at_micros,
       timing_mode,
       timing_rule_version
  FROM onboarding.counted_exposures
 WHERE product_user_id = $1::uuid
 ORDER BY canonical_exposure_at ASC, counted_exposure_id ASC
 LIMIT 2";

const LOAD_COMPLETIONS_SQL: &str = "
SELECT language_set_id::pg_catalog.text AS language_set_id,
       source_event_id::pg_catalog.text AS source_event_id,
       product_user_id::pg_catalog.text AS product_user_id,
       operation_id::pg_catalog.text AS operation_id,
       onboarding_session_id::pg_catalog.text AS onboarding_session_id,
       document_id::pg_catalog.text AS document_id,
       (EXTRACT(EPOCH FROM accepted_at) * 1000000)::bigint AS accepted_at_micros,
       (EXTRACT(EPOCH FROM consumed_at) * 1000000)::bigint AS consumed_at_micros
  FROM onboarding.profile_completion_projections
 WHERE product_user_id = $1::uuid
 ORDER BY accepted_at ASC, language_set_id ASC";

const LOAD_AUDIT_RECORDS_SQL: &str = "
SELECT (EXTRACT(EPOCH FROM occurred_at) * 1000000)::bigint AS occurred_at_micros,
       category,
       outcome,
       reason,
       product_user_id::pg_catalog.text AS product_user_id,
       document_id::pg_catalog.text AS document_id,
       correlation_id::pg_catalog.text AS correlation_id,
       rule_version,
       details
  FROM onboarding.onboarding_audit_records
 WHERE product_user_id = $1::uuid
 ORDER BY occurred_at ASC, audit_id ASC";

/// PostgreSQL requires a comma between transaction modes (F001 / RV-CORE-001).
const SET_EXPORT_SNAPSHOT_SQL: &str = "SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY";

/// PostgreSQL implementation of the owner-scoped onboarding export port.
#[derive(Clone)]
pub(crate) struct SqlxOnboardingExportRepository {
    pool: PgPool,
}

impl SqlxOnboardingExportRepository {
    #[must_use]
    #[allow(
        dead_code,
        reason = "T262 composition and lewo_tests path-include construct this adapter"
    )]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl OnboardingExportRepository for SqlxOnboardingExportRepository {
    async fn load_for_owner(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<OnboardingExportContribution, OnboardingExportRepositoryError> {
        let mut transaction = self.pool.begin().await.map_err(unavailable)?;
        sqlx::query(SET_EXPORT_SNAPSHOT_SQL)
            .execute(&mut *transaction)
            .await
            .map_err(unavailable)?;

        let contribution = load_contribution(&mut transaction, product_user_id).await?;

        transaction.commit().await.map_err(unavailable)?;
        Ok(contribution)
    }
}

async fn load_contribution(
    transaction: &mut Transaction<'_, Postgres>,
    product_user_id: ProductUserId,
) -> Result<OnboardingExportContribution, OnboardingExportRepositoryError> {
    let owner_key = uuid_text(product_user_id.as_bytes());
    let sessions = load_sessions(transaction, &owner_key, product_user_id).await?;
    let resolutions = load_resolutions(transaction, &owner_key, product_user_id).await?;
    let assignment = load_assignment(transaction, &owner_key, product_user_id).await?;
    let events = load_events(transaction, &owner_key, product_user_id).await?;
    let product_facts = load_product_facts(transaction, &owner_key, product_user_id).await?;
    let counted_exposure = load_counted_exposure(transaction, &owner_key, product_user_id).await?;
    let completions = load_completions(transaction, &owner_key, product_user_id).await?;
    let audit_records = load_audit_records(transaction, &owner_key, product_user_id).await?;
    Ok(OnboardingExportContribution::new(
        product_user_id,
        sessions,
        resolutions,
        assignment,
        events,
        product_facts,
        counted_exposure,
        completions,
        audit_records,
    ))
}

async fn load_sessions(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Vec<ExportedOnboardingSession>, OnboardingExportRepositoryError> {
    let rows = sqlx::query(LOAD_SESSIONS_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    let mut sessions = Vec::with_capacity(rows.len());
    for row in &rows {
        sessions.push(session_from_row(row, expected_owner)?);
    }
    Ok(sessions)
}

async fn load_resolutions(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Vec<ExportedScreenResolution>, OnboardingExportRepositoryError> {
    let rows = sqlx::query(LOAD_RESOLUTIONS_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    let mut resolutions = Vec::with_capacity(rows.len());
    for row in &rows {
        resolutions.push(resolution_from_row(row, expected_owner)?);
    }
    Ok(resolutions)
}

async fn load_assignment(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Option<ExperimentAssignment>, OnboardingExportRepositoryError> {
    let rows = sqlx::query(LOAD_ASSIGNMENT_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => Ok(Some(assignment_from_row(row, expected_owner)?)),
        _ => Err(OnboardingExportRepositoryError::CorruptStoredState),
    }
}

async fn load_events(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Vec<ExportedOnboardingEvent>, OnboardingExportRepositoryError> {
    let rows = sqlx::query(LOAD_EVENTS_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    let mut events = Vec::with_capacity(rows.len());
    for row in &rows {
        events.push(event_from_row(row, expected_owner)?);
    }
    Ok(events)
}

async fn load_product_facts(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Vec<ExportedProductFact>, OnboardingExportRepositoryError> {
    let rows = sqlx::query(LOAD_PRODUCT_FACTS_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    let mut facts = Vec::with_capacity(rows.len());
    for row in &rows {
        facts.push(product_fact_from_row(row, expected_owner)?);
    }
    Ok(facts)
}

async fn load_counted_exposure(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Option<ExportedCountedExposure>, OnboardingExportRepositoryError> {
    let rows = sqlx::query(LOAD_COUNTED_EXPOSURE_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => Ok(Some(counted_exposure_from_row(row, expected_owner)?)),
        _ => Err(OnboardingExportRepositoryError::CorruptStoredState),
    }
}

async fn load_completions(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Vec<ExportedCompletionProjection>, OnboardingExportRepositoryError> {
    let rows = sqlx::query(LOAD_COMPLETIONS_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    let mut completions = Vec::with_capacity(rows.len());
    for row in &rows {
        completions.push(completion_from_row(row, expected_owner)?);
    }
    Ok(completions)
}

async fn load_audit_records(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Vec<ExportedOnboardingAuditRecord>, OnboardingExportRepositoryError> {
    let rows = sqlx::query(LOAD_AUDIT_RECORDS_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    let mut records = Vec::with_capacity(rows.len());
    for row in &rows {
        records.push(audit_from_row(row, expected_owner)?);
    }
    Ok(records)
}

fn session_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
) -> Result<ExportedOnboardingSession, OnboardingExportRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(OnboardingExportRepositoryError::CorruptStoredState);
    }

    Ok(ExportedOnboardingSession::new(
        product_user_id,
        OnboardingSessionId::from_bytes(parse_uuid(column::<String>(
            row,
            "onboarding_session_id",
        )?)?),
        ScreenCorrelationId::from_bytes(parse_uuid(column::<String>(row, "correlation_id")?)?),
        parse_session_status(column(row, "status")?)?,
        ServerInstant::from_unix_micros(column(row, "created_at_micros")?),
        ServerInstant::from_unix_micros(column(row, "expires_at_micros")?),
        column::<Option<i64>>(row, "completed_at_micros")?.map(ServerInstant::from_unix_micros),
        column::<Option<i64>>(row, "last_exit_at_micros")?.map(ServerInstant::from_unix_micros),
    ))
}

fn resolution_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
) -> Result<ExportedScreenResolution, OnboardingExportRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(OnboardingExportRepositoryError::CorruptStoredState);
    }

    let resolution_state = parse_resolution_state(column(row, "resolution_state")?)?;
    let account_binding_id = match column::<Option<String>>(row, "account_binding_id")? {
        Some(value) => Some(parse_account_binding_id(value)?),
        None => None,
    };
    let account_binding_id = match (resolution_state, account_binding_id) {
        (ScreenResolutionState::Issued, Some(binding)) => Some(binding),
        (ScreenResolutionState::Draft | ScreenResolutionState::CompatibilityUnavailable, None) => {
            None
        }
        _ => return Err(OnboardingExportRepositoryError::CorruptStoredState),
    };

    let issued_at =
        column::<Option<i64>>(row, "issued_at_micros")?.map(ServerInstant::from_unix_micros);
    let expires_at =
        column::<Option<i64>>(row, "expires_at_micros")?.map(ServerInstant::from_unix_micros);
    match (resolution_state, issued_at, expires_at) {
        (ScreenResolutionState::Issued, Some(_), Some(_)) => {}
        (
            ScreenResolutionState::Draft | ScreenResolutionState::CompatibilityUnavailable,
            None,
            None,
        ) => {}
        _ => return Err(OnboardingExportRepositoryError::CorruptStoredState),
    }

    let failure_reason: Option<String> = column(row, "failure_reason")?;
    match (resolution_state, failure_reason.as_deref()) {
        (ScreenResolutionState::CompatibilityUnavailable, Some(_)) => {}
        (ScreenResolutionState::Draft | ScreenResolutionState::Issued, None) => {}
        _ => return Err(OnboardingExportRepositoryError::CorruptStoredState),
    }

    Ok(ExportedScreenResolution::new(
        product_user_id,
        ScreenDocumentId::from_bytes(parse_uuid(column::<String>(row, "document_id")?)?),
        OnboardingSessionId::from_bytes(parse_uuid(column::<String>(
            row,
            "onboarding_session_id",
        )?)?),
        ScreenOperationId::from_bytes(parse_uuid(column::<String>(row, "operation_id")?)?),
        ScreenCorrelationId::from_bytes(parse_uuid(column::<String>(row, "correlation_id")?)?),
        resolution_state,
        account_binding_id,
        CapabilityRuleVersion::try_new(column::<String>(row, "capability_rule_version")?)
            .map_err(|_| OnboardingExportRepositoryError::CorruptStoredState)?,
        failure_reason,
        ServerInstant::from_unix_micros(column(row, "created_at_micros")?),
        issued_at,
        expires_at,
    ))
}

fn assignment_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
) -> Result<ExperimentAssignment, OnboardingExportRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(OnboardingExportRepositoryError::CorruptStoredState);
    }

    Ok(ExperimentAssignment::new(
        ExperimentAssignmentId::from_bytes(parse_uuid(column::<String>(row, "assignment_id")?)?),
        product_user_id,
        LanguageProfileOnboardingExperimentId::try_from_stored(&column::<String>(
            row,
            "experiment_id",
        )?)
        .map_err(|_| OnboardingExportRepositoryError::CorruptStoredState)?,
        LanguageProfileOnboardingExperimentVersion::try_from_stored(column(
            row,
            "experiment_version",
        )?)
        .map_err(|_| OnboardingExportRepositoryError::CorruptStoredState)?,
        ExperimentAssignmentVariant::try_from_stored(&column::<String>(row, "variant")?)
            .map_err(|_| OnboardingExportRepositoryError::CorruptStoredState)?,
        ExperimentAssignmentBucket::try_from_stored(column(row, "bucket")?)
            .map_err(|_| OnboardingExportRepositoryError::CorruptStoredState)?,
        AssignmentRuleVersion::try_from_stored(&column::<String>(row, "assignment_rule_version")?)
            .map_err(|_| OnboardingExportRepositoryError::CorruptStoredState)?,
        EligibilityPolicyVersion::try_from_stored(&column::<String>(
            row,
            "eligibility_policy_version",
        )?)
        .map_err(|_| OnboardingExportRepositoryError::CorruptStoredState)?,
        ServerInstant::from_unix_micros(column(row, "assigned_at_micros")?),
    ))
}

fn event_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
) -> Result<ExportedOnboardingEvent, OnboardingExportRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(OnboardingExportRepositoryError::CorruptStoredState);
    }

    Ok(ExportedOnboardingEvent::new(
        product_user_id,
        IngestedOnboardingEventId::from_bytes(parse_uuid(column::<String>(row, "event_id")?)?),
        OnboardingSessionId::from_bytes(parse_uuid(column::<String>(
            row,
            "onboarding_session_id",
        )?)?),
        ScreenDocumentId::from_bytes(parse_uuid(column::<String>(row, "document_id")?)?),
        column::<String>(row, "event_type")?,
        parse_event_result(column(row, "ingestion_result")?)?,
        ServerInstant::from_unix_micros(column(row, "received_at_micros")?),
    ))
}

fn product_fact_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
) -> Result<ExportedProductFact, OnboardingExportRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(OnboardingExportRepositoryError::CorruptStoredState);
    }

    let onboarding_session_id = match column::<Option<String>>(row, "onboarding_session_id")? {
        Some(value) => Some(OnboardingSessionId::from_bytes(parse_uuid(value)?)),
        None => None,
    };
    let document_id = match column::<Option<String>>(row, "document_id")? {
        Some(value) => Some(ScreenDocumentId::from_bytes(parse_uuid(value)?)),
        None => None,
    };
    let operation_id = match column::<Option<String>>(row, "operation_id")? {
        Some(value) => Some(ScreenOperationId::from_bytes(parse_uuid(value)?)),
        None => None,
    };

    Ok(ExportedProductFact::new(
        product_user_id,
        ExportedProductFactId::from_bytes(parse_uuid(column::<String>(row, "fact_id")?)?),
        parse_product_fact_kind(column(row, "fact_type")?)?,
        IngestedOnboardingEventId::from_bytes(parse_uuid(column::<String>(row, "event_id")?)?),
        onboarding_session_id,
        document_id,
        operation_id,
        ServerInstant::from_unix_micros(column(row, "occurred_at_micros")?),
        ServerInstant::from_unix_micros(column(row, "received_at_micros")?),
        column(row, "bounded_reason")?,
    ))
}

fn counted_exposure_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
) -> Result<ExportedCountedExposure, OnboardingExportRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(OnboardingExportRepositoryError::CorruptStoredState);
    }

    Ok(ExportedCountedExposure::new(
        product_user_id,
        ExportedCountedExposureId::from_bytes(parse_uuid(column::<String>(
            row,
            "counted_exposure_id",
        )?)?),
        ExperimentAssignmentId::from_bytes(parse_uuid(column::<String>(row, "assignment_id")?)?),
        IngestedOnboardingEventId::from_bytes(parse_uuid(column::<String>(row, "event_id")?)?),
        OnboardingSessionId::from_bytes(parse_uuid(column::<String>(
            row,
            "onboarding_session_id",
        )?)?),
        ScreenDocumentId::from_bytes(parse_uuid(column::<String>(row, "document_id")?)?),
        ExperimentAssignmentVariant::try_from_stored(&column::<String>(row, "variant")?)
            .map_err(|_| OnboardingExportRepositoryError::CorruptStoredState)?,
        ServerInstant::from_unix_micros(column(row, "canonical_exposure_at_micros")?),
        ServerInstant::from_unix_micros(column(row, "received_at_micros")?),
        parse_timing_mode(column(row, "timing_mode")?)?,
        column::<String>(row, "timing_rule_version")?,
    ))
}

fn completion_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
) -> Result<ExportedCompletionProjection, OnboardingExportRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(OnboardingExportRepositoryError::CorruptStoredState);
    }

    Ok(ExportedCompletionProjection::new(
        product_user_id,
        LanguageSetId::from_bytes(parse_uuid(column::<String>(row, "language_set_id")?)?),
        ProfileCompletionSourceEventId::from_bytes(parse_uuid(column::<String>(
            row,
            "source_event_id",
        )?)?),
        ScreenOperationId::from_bytes(parse_uuid(column::<String>(row, "operation_id")?)?),
        OnboardingSessionId::from_bytes(parse_uuid(column::<String>(
            row,
            "onboarding_session_id",
        )?)?),
        ScreenDocumentId::from_bytes(parse_uuid(column::<String>(row, "document_id")?)?),
        ServerInstant::from_unix_micros(column(row, "accepted_at_micros")?),
        ServerInstant::from_unix_micros(column(row, "consumed_at_micros")?),
    ))
}

fn audit_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
) -> Result<ExportedOnboardingAuditRecord, OnboardingExportRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(OnboardingExportRepositoryError::CorruptStoredState);
    }

    let document_id = match column::<Option<String>>(row, "document_id")? {
        Some(value) => Some(OnboardingAuditDocumentId::from_bytes(parse_uuid(value)?)),
        None => None,
    };
    let correlation_id = match column::<Option<String>>(row, "correlation_id")? {
        Some(value) => Some(OnboardingAuditCorrelationId::from_bytes(parse_uuid(value)?)),
        None => None,
    };

    Ok(ExportedOnboardingAuditRecord::new(
        product_user_id,
        ServerInstant::from_unix_micros(column(row, "occurred_at_micros")?),
        parse_audit_label(column(row, "category")?)?,
        parse_audit_label(column(row, "outcome")?)?,
        parse_audit_label(column(row, "reason")?)?,
        document_id,
        correlation_id,
        OnboardingAuditVersion::new(column(row, "rule_version")?)
            .map_err(|_| OnboardingExportRepositoryError::CorruptStoredState)?,
        parse_audit_details(column(row, "details")?)?,
    ))
}

fn parse_audit_details(
    value: Value,
) -> Result<Vec<OnboardingAuditDetail>, OnboardingExportRepositoryError> {
    let object = match value {
        Value::Object(map) => map,
        _ => return Err(OnboardingExportRepositoryError::CorruptStoredState),
    };
    if object.len() > 16 {
        return Err(OnboardingExportRepositoryError::CorruptStoredState);
    }

    let mut details = Vec::with_capacity(object.len());
    for (key, raw) in object {
        if key_names_binding(&key) {
            return Err(OnboardingExportRepositoryError::CorruptStoredState);
        }
        let text = raw
            .as_str()
            .ok_or(OnboardingExportRepositoryError::CorruptStoredState)?;
        if value_contains_account_binding(text) {
            return Err(OnboardingExportRepositoryError::CorruptStoredState);
        }
        let bounded = OnboardingAuditDetailValue::new(text.to_owned())
            .map_err(|_| OnboardingExportRepositoryError::CorruptStoredState)?;
        details.push(match key.as_str() {
            "error_code" => OnboardingAuditDetail::ErrorCode(bounded),
            "fallback_kind" => OnboardingAuditDetail::FallbackKind(bounded),
            "assignment_decision" => OnboardingAuditDetail::AssignmentDecision(bounded),
            "timing_mode" => OnboardingAuditDetail::TimingMode(bounded),
            "timing_rule_version" => OnboardingAuditDetail::TimingRuleVersion(bounded),
            "event_result" => OnboardingAuditDetail::EventResult(bounded),
            "experiment_decision" => OnboardingAuditDetail::ExperimentDecision(bounded),
            "experiment_version" => OnboardingAuditDetail::ExperimentVersion(bounded),
            "retention_action" => OnboardingAuditDetail::RetentionAction(bounded),
            _ => return Err(OnboardingExportRepositoryError::CorruptStoredState),
        });
    }
    Ok(details)
}

fn key_names_binding(key: &str) -> bool {
    let normalized = key.to_ascii_lowercase();
    normalized.contains("account_binding") || normalized == "binding"
}

/// Fail closed when a stored audit-detail value is a canonical [`AccountBindingId`]
/// or embeds one (ADR-0007: binding MUST NOT appear as an audit detail).
fn value_contains_account_binding(text: &str) -> bool {
    if AccountBindingId::try_from_canonical_uuid_text(text).is_ok() {
        return true;
    }
    let bytes = text.as_bytes();
    if bytes.len() < 36 {
        return false;
    }
    for start in 0..=bytes.len() - 36 {
        let Ok(candidate) = std::str::from_utf8(&bytes[start..start + 36]) else {
            continue;
        };
        if AccountBindingId::try_from_canonical_uuid_text(candidate).is_ok() {
            return true;
        }
    }
    false
}

fn parse_audit_label(
    value: String,
) -> Result<OnboardingAuditLabel, OnboardingExportRepositoryError> {
    OnboardingAuditLabel::new(value)
        .map_err(|_| OnboardingExportRepositoryError::CorruptStoredState)
}

fn parse_session_status(
    value: String,
) -> Result<ExportedOnboardingSessionStatus, OnboardingExportRepositoryError> {
    match value.as_str() {
        "open" => Ok(ExportedOnboardingSessionStatus::Open),
        "completed" => Ok(ExportedOnboardingSessionStatus::Completed),
        "exited" => Ok(ExportedOnboardingSessionStatus::Exited),
        "expired" => Ok(ExportedOnboardingSessionStatus::Expired),
        _ => Err(OnboardingExportRepositoryError::CorruptStoredState),
    }
}

fn parse_resolution_state(
    value: String,
) -> Result<ScreenResolutionState, OnboardingExportRepositoryError> {
    match value.as_str() {
        "draft" => Ok(ScreenResolutionState::Draft),
        "issued" => Ok(ScreenResolutionState::Issued),
        "compatibility_unavailable" => Ok(ScreenResolutionState::CompatibilityUnavailable),
        _ => Err(OnboardingExportRepositoryError::CorruptStoredState),
    }
}

fn parse_event_result(
    value: String,
) -> Result<OnboardingEventResultKind, OnboardingExportRepositoryError> {
    match value.as_str() {
        "recorded" => Ok(OnboardingEventResultKind::Recorded),
        "counted" => Ok(OnboardingEventResultKind::Counted),
        "diagnostic_only" => Ok(OnboardingEventResultKind::DiagnosticOnly),
        _ => Err(OnboardingExportRepositoryError::CorruptStoredState),
    }
}

fn parse_product_fact_kind(
    value: String,
) -> Result<ExportedProductFactKind, OnboardingExportRepositoryError> {
    match value.as_str() {
        "start" => Ok(ExportedProductFactKind::Start),
        "exit" => Ok(ExportedProductFactKind::Exit),
        "validation" => Ok(ExportedProductFactKind::Validation),
        "fallback" => Ok(ExportedProductFactKind::Fallback),
        "sync_failure" => Ok(ExportedProductFactKind::SyncFailure),
        _ => Err(OnboardingExportRepositoryError::CorruptStoredState),
    }
}

fn parse_timing_mode(
    value: String,
) -> Result<CountedExposureTimingMode, OnboardingExportRepositoryError> {
    match value.as_str() {
        "online_received" => Ok(CountedExposureTimingMode::OnlineReceived),
        "offline_anchored" => Ok(CountedExposureTimingMode::OfflineAnchored),
        _ => Err(OnboardingExportRepositoryError::CorruptStoredState),
    }
}

fn parse_product_user_id(value: String) -> Result<ProductUserId, OnboardingExportRepositoryError> {
    Ok(ProductUserId::from_bytes(parse_uuid(value)?))
}

fn parse_account_binding_id(
    value: String,
) -> Result<AccountBindingId, OnboardingExportRepositoryError> {
    AccountBindingId::try_from_canonical_uuid_text(&value)
        .map_err(|_| OnboardingExportRepositoryError::CorruptStoredState)
}

fn parse_uuid(value: String) -> Result<[u8; 16], OnboardingExportRepositoryError> {
    parse_uuid_text(&value).ok_or(OnboardingExportRepositoryError::CorruptStoredState)
}

fn column<'r, T>(row: &'r PgRow, name: &str) -> Result<T, OnboardingExportRepositoryError>
where
    T: sqlx::Decode<'r, Postgres> + sqlx::Type<Postgres>,
{
    row.try_get(name)
        .map_err(|_| OnboardingExportRepositoryError::CorruptStoredState)
}

fn unavailable(_: sqlx::Error) -> OnboardingExportRepositoryError {
    OnboardingExportRepositoryError::Unavailable
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-\
         {:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

fn parse_uuid_text(value: &str) -> Option<[u8; 16]> {
    if value.len() != 36
        || value.as_bytes().get(8) != Some(&b'-')
        || value.as_bytes().get(13) != Some(&b'-')
        || value.as_bytes().get(18) != Some(&b'-')
        || value.as_bytes().get(23) != Some(&b'-')
    {
        return None;
    }
    let compact: String = value
        .chars()
        .filter(|character| *character != '-')
        .collect();
    let mut bytes = [0_u8; 16];
    if compact.len() != 32 {
        return None;
    }
    for (index, chunk) in compact.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        bytes[index] = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn owner_lookup_sql() -> [&'static str; 8] {
        [
            LOAD_SESSIONS_SQL,
            LOAD_RESOLUTIONS_SQL,
            LOAD_ASSIGNMENT_SQL,
            LOAD_EVENTS_SQL,
            LOAD_PRODUCT_FACTS_SQL,
            LOAD_COUNTED_EXPOSURE_SQL,
            LOAD_COMPLETIONS_SQL,
            LOAD_AUDIT_RECORDS_SQL,
        ]
    }

    fn sql_bundle() -> String {
        owner_lookup_sql().concat()
    }

    #[test]
    fn repository_implements_the_owner_scoped_export_port() {
        fn assert_port<T: OnboardingExportRepository>() {}
        assert_port::<SqlxOnboardingExportRepository>();
    }

    #[test]
    fn export_snapshot_sets_repeatable_read_read_only_with_required_comma() {
        assert_eq!(
            SET_EXPORT_SNAPSHOT_SQL,
            "SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY"
        );
        assert!(
            SET_EXPORT_SNAPSHOT_SQL.contains("REPEATABLE READ, READ ONLY"),
            "PostgreSQL requires a comma between ISOLATION LEVEL and READ ONLY"
        );
    }

    #[test]
    fn owner_lookup_sql_uses_only_product_user_id() {
        for sql in owner_lookup_sql() {
            assert!(
                sql.contains("product_user_id = $1::uuid"),
                "owner lookup must bind ProductUserId only: {sql}"
            );
            assert!(
                !sql.contains("account_binding_id ="),
                "binding must not be an owner lookup predicate: {sql}"
            );
            assert!(!sql.contains("WHERE account_binding"));
            assert!(!sql.contains("AND account_binding"));
        }
    }

    #[test]
    fn resolution_sql_reads_copied_binding_as_personal_data() {
        assert!(LOAD_RESOLUTIONS_SQL.contains("account_binding_id::pg_catalog.text"));
        assert!(LOAD_RESOLUTIONS_SQL.contains("FROM onboarding.screen_document_resolutions"));
        assert!(LOAD_RESOLUTIONS_SQL.contains("WHERE product_user_id = $1::uuid"));
        assert!(!LOAD_RESOLUTIONS_SQL.contains("account_binding_id ="));
    }

    #[test]
    fn non_resolution_sql_does_not_select_binding() {
        for sql in [
            LOAD_SESSIONS_SQL,
            LOAD_ASSIGNMENT_SQL,
            LOAD_EVENTS_SQL,
            LOAD_PRODUCT_FACTS_SQL,
            LOAD_COUNTED_EXPOSURE_SQL,
            LOAD_COMPLETIONS_SQL,
            LOAD_AUDIT_RECORDS_SQL,
        ] {
            assert!(
                !sql.contains("account_binding"),
                "non-resolution export SQL must not mention binding: {sql}"
            );
        }
    }

    #[test]
    fn export_sql_excludes_hmac_digest_keys_tokens_and_private_profile_tables() {
        let sql = sql_bundle().to_ascii_lowercase();
        for forbidden in [
            "canonical_payload_hmac",
            "payload_hmac_key_id",
            "hash_rule_version",
            "natural_key_digest",
            "capabilities_digest",
            "document_digest",
            "timing_evidence",
            "timing_anchor",
            "hmac",
            "digest",
            "secret",
            "bearer",
            "token",
            "password",
            "language_profile.",
        ] {
            assert!(
                !sql.contains(forbidden),
                "export SQL must not read {forbidden}"
            );
        }
    }

    #[test]
    fn parse_audit_details_accepts_allowlisted_keys_only() {
        let details = parse_audit_details(json!({
            "assignment_decision": "assigned",
            "retention_action": "export"
        }))
        .expect("allowlisted details");
        assert_eq!(details.len(), 2);
        let assignment = details
            .iter()
            .find(|detail| detail.key() == "assignment_decision")
            .expect("assignment_decision");
        let retention = details
            .iter()
            .find(|detail| detail.key() == "retention_action")
            .expect("retention_action");
        assert_eq!(assignment.value().as_str(), "assigned");
        assert_eq!(retention.value().as_str(), "export");
    }

    #[test]
    fn parse_audit_details_rejects_binding_and_unknown_keys() {
        for payload in [
            json!({"account_binding_id": "11111111-1111-4111-8111-111111111111"}),
            json!({"account_binding": "leaked"}),
            json!({"binding": "leaked"}),
            json!({"subject": "leaked-subject"}),
            json!({"token": "secret-token"}),
            json!({"digest": "00"}),
            json!({"unknown_key": "value"}),
            json!(["not-an-object"]),
            json!("string"),
        ] {
            assert_eq!(
                parse_audit_details(payload),
                Err(OnboardingExportRepositoryError::CorruptStoredState)
            );
        }
    }

    #[test]
    fn parse_audit_details_rejects_allowlisted_key_carrying_binding_value() {
        let leaked_binding = AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(0x21))
            .expect("synthetic UUIDv4 binding")
            .to_canonical_uuid_text();
        for payload in [
            json!({"retention_action": leaked_binding.clone()}),
            json!({"error_code": leaked_binding.clone()}),
            json!({"assignment_decision": format!("export-{leaked_binding}")}),
            json!({"event_result": format!("{leaked_binding}-tail")}),
        ] {
            assert_eq!(
                parse_audit_details(payload),
                Err(OnboardingExportRepositoryError::CorruptStoredState)
            );
        }
        assert!(!value_contains_account_binding("export"));
        assert!(!value_contains_account_binding("assigned"));
        assert!(value_contains_account_binding(&leaked_binding));
    }

    #[test]
    fn unavailable_mapper_is_credential_safe_and_omits_binding() {
        assert_eq!(
            unavailable(sqlx::Error::Protocol(
                "postgres://user:secret@host/db account_binding_id=11111111-1111-4111-8111-111111111111"
                    .into()
            )),
            OnboardingExportRepositoryError::Unavailable
        );
        let rendered = OnboardingExportRepositoryError::Unavailable.to_string();
        assert!(!rendered.contains("secret"));
        assert!(!rendered.contains("postgres://"));
        assert!(!rendered.contains("account_binding"));
        assert!(!rendered.contains("11111111"));
    }

    #[test]
    fn empty_owner_contribution_is_non_enumerating_success() {
        let owner = ProductUserId::from_bytes(uuid_bytes(0x0a));
        let contribution = OnboardingExportContribution::new(
            owner,
            Vec::new(),
            Vec::new(),
            None,
            Vec::new(),
            Vec::new(),
            None,
            Vec::new(),
            Vec::new(),
        );
        assert_eq!(contribution.product_user_id(), owner);
        assert!(contribution.sessions().is_empty());
        assert!(contribution.resolutions().is_empty());
        assert!(contribution.assignment().is_none());
        assert!(contribution.events().is_empty());
        assert!(contribution.product_facts().is_empty());
        assert!(contribution.counted_exposure().is_none());
        assert!(contribution.completions().is_empty());
        assert!(contribution.audit_records().is_empty());
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }
}
