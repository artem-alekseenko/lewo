//! PostgreSQL sense references and the inbound event inbox (research R8).
//!
//! The inbox row is inserted first in the transaction, so concurrent deliveries of one
//! event wait for each other and only one of them changes references.

use async_trait::async_trait;
use sqlx::PgPool;

use crate::application::ports::store::KnowledgeStoreError;
use crate::application::references::{
    SenseReferenceStore, UnitChange, UnitEvent, UnitEventDelivery,
};

const INSERT_INBOX_SQL: &str = "\
INSERT INTO knowledge.inbox_processed_events (event_id, processed_at)
VALUES (pg_catalog.encode($1::bytea, 'hex')::uuid, pg_catalog.clock_timestamp())
ON CONFLICT ON CONSTRAINT inbox_processed_events_pkey DO NOTHING";

const INSERT_REFERENCES_SQL: &str = "\
INSERT INTO knowledge.sense_references (sense_id, unit_id)
SELECT pg_catalog.encode(t.sense, 'hex')::uuid, pg_catalog.encode($1::bytea, 'hex')::uuid
FROM unnest($2::bytea[]) AS t(sense)
ON CONFLICT ON CONSTRAINT sense_references_pkey DO NOTHING";

const DELETE_REFERENCES_SQL: &str = "\
DELETE FROM knowledge.sense_references
WHERE unit_id = pg_catalog.encode($1::bytea, 'hex')::uuid";

/// Sense reference store over the runtime `lewo_knowledge` pool.
#[derive(Debug, Clone)]
pub struct PgSenseReferenceStore {
    pool: PgPool,
}

impl PgSenseReferenceStore {
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl SenseReferenceStore for PgSenseReferenceStore {
    async fn apply(&self, event: &UnitEvent) -> Result<UnitEventDelivery, KnowledgeStoreError> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let recorded = sqlx::query(INSERT_INBOX_SQL)
            .bind(event.event_id.0.as_slice())
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        if recorded.rows_affected() == 0 {
            return Ok(UnitEventDelivery::AlreadyProcessed);
        }
        let unit_id = event.unit_id.0.as_slice();
        let change = match &event.change {
            UnitChange::Created { sense_ids } => {
                let senses: Vec<&[u8]> = sense_ids
                    .iter()
                    .map(|sense| sense.as_bytes().as_slice())
                    .collect();
                sqlx::query(INSERT_REFERENCES_SQL)
                    .bind(unit_id)
                    .bind(senses)
            }
            UnitChange::Confirmed { sense_id } => sqlx::query(INSERT_REFERENCES_SQL)
                .bind(unit_id)
                .bind(vec![sense_id.as_bytes().as_slice()]),
            UnitChange::Deleted => sqlx::query(DELETE_REFERENCES_SQL).bind(unit_id),
        };
        change.execute(&mut *tx).await.map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        Ok(UnitEventDelivery::Applied)
    }
}

fn unavailable(_: sqlx::Error) -> KnowledgeStoreError {
    KnowledgeStoreError::Unavailable
}
