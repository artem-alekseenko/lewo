//! Append-only SQLx implementation of the profile audit port.
//!
//! The connection-scoped helper lets a profile mutation persist its audit fact in the
//! same PostgreSQL transaction as the operation result, profile head, and optional
//! outbox event. The port implementation uses the same helper for the small independent
//! insert required when ownership is denied before a mutation transaction exists.

use std::collections::BTreeSet;

use async_trait::async_trait;
use serde_json::{Map, Value};
use sqlx::{PgConnection, PgPool};

use crate::application::ports::profile_audit::{
    AppendProfileAuditRecord, ProfileAudit, ProfileAuditAppended, ProfileAuditError,
};

const MAX_DETAIL_COUNT: usize = 16;
// Leave room for PostgreSQL jsonb's representation overhead under the 8 KiB column check.
const MAX_ENCODED_DETAILS_BYTES: usize = 8_000;

/// PostgreSQL append-only adapter for module-owned profile audit facts.
#[derive(Clone)]
pub(crate) struct SqlxProfileAuditRepository {
    pool: PgPool,
}

impl SqlxProfileAuditRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ProfileAudit for SqlxProfileAuditRepository {
    async fn append(
        &self,
        record: AppendProfileAuditRecord,
    ) -> Result<ProfileAuditAppended, ProfileAuditError> {
        append_audit_in_connection(
            self.pool
                .acquire()
                .await
                .map_err(|_| ProfileAuditError::Unavailable)?
                .as_mut(),
            record,
        )
        .await?;
        Ok(ProfileAuditAppended)
    }
}

/// Append one validated audit fact on a caller-owned connection.
///
/// When `connection` belongs to a transaction, the audit record commits or rolls back
/// with that transaction. PostgreSQL supplies both the UUIDv4 identity and authoritative
/// transaction-time observation; neither is accepted from an external caller.
pub(crate) async fn append_audit_in_connection(
    connection: &mut PgConnection,
    record: AppendProfileAuditRecord,
) -> Result<(), ProfileAuditError> {
    let details = validated_details_json(&record)?;
    let product_user_id = record
        .product_user_id
        .map(|value| uuid_text(value.as_bytes()));
    let operation_id = record
        .operation_id
        .map(|value| uuid_text(&value.as_bytes()));
    let correlation_id = record
        .correlation_id
        .map(|value| uuid_text(&value.as_bytes()));

    sqlx::query(
        "INSERT INTO language_profile.profile_audit_records(
            audit_id, occurred_at, category, outcome, reason, product_user_id,
            operation_id, correlation_id, rule_version, details)
         VALUES (
            pg_catalog.gen_random_uuid(), pg_catalog.clock_timestamp(),
            $1, $2, $3, $4::uuid, $5::uuid, $6::uuid, $7, $8)",
    )
    .bind(record.category.as_str())
    .bind(record.outcome.as_str())
    .bind(record.reason.as_str())
    .bind(product_user_id)
    .bind(operation_id)
    .bind(correlation_id)
    .bind(record.rule_version.as_str())
    .bind(details)
    .execute(connection)
    .await
    .map_err(|_| ProfileAuditError::Unavailable)?;
    Ok(())
}

fn validated_details_json(record: &AppendProfileAuditRecord) -> Result<Value, ProfileAuditError> {
    if record.details.len() > MAX_DETAIL_COUNT {
        return Err(ProfileAuditError::InvalidRecord);
    }

    let mut keys = BTreeSet::new();
    let mut object = Map::new();
    for detail in &record.details {
        if !keys.insert(detail.key()) {
            return Err(ProfileAuditError::InvalidRecord);
        }
        object.insert(
            detail.key().to_owned(),
            Value::String(detail.value().as_str().to_owned()),
        );
    }

    let value = Value::Object(object);
    if serde_json::to_vec(&value)
        .map_err(|_| ProfileAuditError::InvalidRecord)?
        .len()
        > MAX_ENCODED_DETAILS_BYTES
    {
        return Err(ProfileAuditError::InvalidRecord);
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
