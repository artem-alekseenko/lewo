//! Append-only SQLx implementation of the identity audit port.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Map, Value};
use shared_kernel::ServerClock;
use sqlx::{PgConnection, PgPool};

use crate::application::ports::identity_audit::{
    AppendIdentityAuditRecord, IdentityAudit, IdentityAuditAppended, IdentityAuditError,
};

use super::{generate_uuid_v4, uuid_text};

const MAX_DETAIL_COUNT: usize = 16;

/// PostgreSQL append-only identity audit adapter.
#[derive(Clone)]
pub struct SqlxIdentityAuditRepository {
    pool: PgPool,
    clock: Arc<dyn ServerClock + Send + Sync>,
}

impl SqlxIdentityAuditRepository {
    #[must_use]
    pub fn new(pool: PgPool, clock: Arc<dyn ServerClock + Send + Sync>) -> Self {
        Self { pool, clock }
    }
}

#[async_trait]
impl IdentityAudit for SqlxIdentityAuditRepository {
    async fn append(
        &self,
        record: AppendIdentityAuditRecord,
    ) -> Result<IdentityAuditAppended, IdentityAuditError> {
        append_audit_in_connection(
            self.pool
                .acquire()
                .await
                .map_err(|_| IdentityAuditError::Unavailable)?
                .as_mut(),
            &*self.clock,
            record,
        )
        .await?;
        Ok(IdentityAuditAppended)
    }
}

/// Append one validated audit record inside an open PostgreSQL connection.
pub(crate) async fn append_audit_in_connection(
    connection: &mut PgConnection,
    clock: &(dyn ServerClock + Send + Sync),
    record: AppendIdentityAuditRecord,
) -> Result<(), IdentityAuditError> {
    validate_record(&record)?;
    let details = details_json(&record)?;
    let audit_id = generate_uuid_v4();
    let occurred_at = clock.now().as_unix_micros();
    let product_user_id = record
        .product_user_id
        .map(|value| uuid_text(value.as_bytes()));
    let correlation_id = record.correlation_id.map(|value| uuid_text(&value.0));

    sqlx::query(
        "INSERT INTO identity_access.identity_audit_records(
            audit_id, occurred_at, category, outcome, reason, product_user_id,
            correlation_id, actor_kind, rule_version, details)
         VALUES (
            $1::uuid,
            TIMESTAMPTZ 'epoch' + $2 * INTERVAL '1 microsecond',
            $3, $4, $5, $6::uuid, $7::uuid, $8, $9, $10)",
    )
    .bind(uuid_text(&audit_id))
    .bind(occurred_at)
    .bind(record.category.as_str())
    .bind(record.outcome.as_str())
    .bind(record.reason.as_str())
    .bind(product_user_id)
    .bind(correlation_id)
    .bind(record.actor_kind.as_str())
    .bind(record.rule_version.as_str())
    .bind(details)
    .execute(connection)
    .await
    .map_err(|_| IdentityAuditError::Unavailable)?;
    Ok(())
}

fn validate_record(record: &AppendIdentityAuditRecord) -> Result<(), IdentityAuditError> {
    if record.details.len() > MAX_DETAIL_COUNT {
        return Err(IdentityAuditError::InvalidRecord);
    }
    let mut keys = BTreeSet::new();
    for detail in &record.details {
        if !keys.insert(detail.key()) {
            return Err(IdentityAuditError::InvalidRecord);
        }
    }
    Ok(())
}

fn details_json(record: &AppendIdentityAuditRecord) -> Result<Value, IdentityAuditError> {
    let mut object = Map::new();
    for detail in &record.details {
        object.insert(
            detail.key().to_owned(),
            Value::String(detail.value().as_str().to_owned()),
        );
    }
    let value = Value::Object(object);
    if serde_json::to_vec(&value)
        .map_err(|_| IdentityAuditError::InvalidRecord)?
        .len()
        > 8_000
    {
        return Err(IdentityAuditError::InvalidRecord);
    }
    Ok(value)
}
