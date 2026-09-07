//! Append-only SQLx implementation of the onboarding audit port.
//!
//! `append_audit_in_connection` is used by the screen compatibility-failure transaction
//! so the resolution transition and unsafe-screen-fallback audit commit together.
//! The pool-backed [`OnboardingAudit`] adapter remains for later composition; experiment
//! repository registration remains T151. PostgreSQL supplies both the UUIDv4 identity and
//! authoritative observation time; neither is accepted from an external caller. The
//! adapter stores only allowlisted non-language details and has no `AccountBindingId`,
//! bearer token, raw subject, or selected-language field.

use std::collections::BTreeSet;

use async_trait::async_trait;
use serde_json::{Map, Value};
use sqlx::{PgConnection, PgPool};

use crate::application::ports::onboarding_audit::{
    AppendOnboardingAuditRecord, OnboardingAudit, OnboardingAuditAppended, OnboardingAuditError,
};

const MAX_DETAIL_COUNT: usize = 16;
// Leave room for PostgreSQL jsonb's representation overhead under the 8 KiB column check.
const MAX_ENCODED_DETAILS_BYTES: usize = 8_000;

/// PostgreSQL append-only adapter for module-owned onboarding audit facts.
#[derive(Clone)]
#[allow(
    dead_code,
    reason = "pool-backed OnboardingAudit wiring remains later composition; T132 uses append_audit_in_connection"
)]
pub(crate) struct SqlxOnboardingAuditRepository {
    pool: PgPool,
}

#[allow(
    dead_code,
    reason = "pool-backed OnboardingAudit wiring remains later composition; T132 uses append_audit_in_connection"
)]
impl SqlxOnboardingAuditRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
#[allow(
    dead_code,
    reason = "pool-backed OnboardingAudit wiring remains later composition; T132 uses append_audit_in_connection"
)]
impl OnboardingAudit for SqlxOnboardingAuditRepository {
    async fn append(
        &self,
        record: AppendOnboardingAuditRecord,
    ) -> Result<OnboardingAuditAppended, OnboardingAuditError> {
        append_audit_in_connection(
            self.pool
                .acquire()
                .await
                .map_err(|_| OnboardingAuditError::Unavailable)?
                .as_mut(),
            record,
        )
        .await?;
        Ok(OnboardingAuditAppended)
    }
}

/// Append one validated audit fact on a caller-owned connection.
///
/// When `connection` belongs to a transaction, the audit record commits or rolls back
/// with that transaction. PostgreSQL supplies both the UUIDv4 identity and authoritative
/// transaction-time observation; neither is accepted from an external caller.
pub(crate) async fn append_audit_in_connection(
    connection: &mut PgConnection,
    record: AppendOnboardingAuditRecord,
) -> Result<(), OnboardingAuditError> {
    let details = validated_details_json(&record)?;
    let product_user_id = record
        .product_user_id
        .map(|value| uuid_text(value.as_bytes()));
    let document_id = record.document_id.map(|value| uuid_text(&value.as_bytes()));
    let assignment_id = record
        .assignment_id
        .map(|value| uuid_text(&value.as_bytes()));
    let correlation_id = record
        .correlation_id
        .map(|value| uuid_text(&value.as_bytes()));

    sqlx::query(
        "INSERT INTO onboarding.onboarding_audit_records(
            audit_id, occurred_at, category, outcome, reason, product_user_id,
            document_id, assignment_id, correlation_id, rule_version, details)
         VALUES (
            pg_catalog.gen_random_uuid(), pg_catalog.clock_timestamp(),
            $1, $2, $3, $4::uuid, $5::uuid, $6::uuid, $7::uuid, $8, $9)",
    )
    .bind(record.category.as_str())
    .bind(record.outcome.as_str())
    .bind(record.reason.as_str())
    .bind(product_user_id)
    .bind(document_id)
    .bind(assignment_id)
    .bind(correlation_id)
    .bind(record.rule_version.as_str())
    .bind(details)
    .execute(connection)
    .await
    .map_err(|_| OnboardingAuditError::Unavailable)?;
    Ok(())
}

fn validated_details_json(
    record: &AppendOnboardingAuditRecord,
) -> Result<Value, OnboardingAuditError> {
    if record.details.len() > MAX_DETAIL_COUNT {
        return Err(OnboardingAuditError::InvalidRecord);
    }

    let mut keys = BTreeSet::new();
    let mut object = Map::new();
    for detail in &record.details {
        if !keys.insert(detail.key()) {
            return Err(OnboardingAuditError::InvalidRecord);
        }
        object.insert(
            detail.key().to_owned(),
            Value::String(detail.value().as_str().to_owned()),
        );
    }

    let value = Value::Object(object);
    if serde_json::to_vec(&value)
        .map_err(|_| OnboardingAuditError::InvalidRecord)?
        .len()
        > MAX_ENCODED_DETAILS_BYTES
    {
        return Err(OnboardingAuditError::InvalidRecord);
    }
    Ok(value)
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
