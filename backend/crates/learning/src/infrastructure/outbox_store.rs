//! PostgreSQL adapter of [`LearningOutbox`] over the runtime `lewo_learning` pool
//! (migration 7001, research R8).
//!
//! A claim is one statement that also schedules the next attempt, so an event whose
//! worker stops or fails becomes available again without a further write.

use async_trait::async_trait;
use serde_json::Value;
use shared_kernel::ServerInstant;
use sqlx::PgPool;

use crate::application::outbox::{
    ClaimedEvent, LEARNING_UNIT_CREATED_V1, LEARNING_UNIT_CREATED_VERSION,
    LEARNING_UNIT_DELETED_V1, LEARNING_UNIT_DELETED_VERSION, LEARNING_UNIT_SENSE_CONFIRMED_V1,
    LEARNING_UNIT_SENSE_CONFIRMED_VERSION, LearningOutbox, LearningUnitCreatedV1,
    LearningUnitDeletedV1, LearningUnitEvent, LearningUnitSenseConfirmedV1, OutboxEventId,
};
use crate::application::ports::PortUnavailable;
use crate::domain::learning_unit::{LearningUnitId, SenseId};

/// The next attempt follows after 30 seconds, doubling up to one hour. `$1` is the
/// created, `$2` the deleted and `$3` the confirmed event type: a deleted event waits
/// while a created or confirmed event of its unit is unprocessed (032 FR-003).
const CLAIM_SQL: &str = "\
UPDATE learning.learning_outbox AS o
SET attempt_count = o.attempt_count + 1,
    available_at = pg_catalog.clock_timestamp()
        + LEAST(30 * power(2, LEAST(o.attempt_count, 7)), 3600) * interval '1 second'
FROM (
    SELECT e.event_id
    FROM learning.learning_outbox AS e
    WHERE e.processed_at IS NULL
      AND e.available_at <= pg_catalog.clock_timestamp()
      AND NOT EXISTS (
          SELECT 1
          FROM learning.learning_outbox AS p
          WHERE p.unit_id = e.unit_id
            AND p.processed_at IS NULL
            AND p.event_type IN ($1, $3)
            AND e.event_type = $2)
    ORDER BY e.available_at, e.event_id
    LIMIT 1
    FOR UPDATE OF e SKIP LOCKED
) AS c
WHERE o.event_id = c.event_id
RETURNING pg_catalog.uuid_send(o.event_id), o.event_type, o.event_version,
          pg_catalog.uuid_send(o.unit_id), o.payload,
          (extract(epoch FROM o.occurred_at) * 1000000)::bigint, o.attempt_count";

/// A processed event must not be available later than it was processed (7001 check).
const ACKNOWLEDGE_SQL: &str = "\
UPDATE learning.learning_outbox
SET processed_at = pg_catalog.now(), available_at = LEAST(available_at, pg_catalog.now()),
    last_error_code = NULL
WHERE event_id = pg_catalog.encode($1::bytea, 'hex')::uuid AND processed_at IS NULL";

const RECORD_FAILURE_SQL: &str = "\
UPDATE learning.learning_outbox
SET last_error_code = $2
WHERE event_id = pg_catalog.encode($1::bytea, 'hex')::uuid AND processed_at IS NULL";

/// Event id, type, version, unit id, payload, occurred at, attempt count.
type EventRow = (Vec<u8>, String, i32, Vec<u8>, Value, i64, i32);

/// Outbox over the runtime `lewo_learning` pool.
#[derive(Debug, Clone)]
pub struct PgLearningOutbox {
    pool: PgPool,
}

impl PgLearningOutbox {
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl LearningOutbox for PgLearningOutbox {
    async fn claim(&self) -> Result<Option<ClaimedEvent>, PortUnavailable> {
        let row: Option<EventRow> = sqlx::query_as(CLAIM_SQL)
            .bind(LEARNING_UNIT_CREATED_V1)
            .bind(LEARNING_UNIT_DELETED_V1)
            .bind(LEARNING_UNIT_SENSE_CONFIRMED_V1)
            .fetch_optional(&self.pool)
            .await
            .map_err(unavailable)?;
        row.map(|row| decode(&row).ok_or(PortUnavailable))
            .transpose()
    }

    async fn acknowledge(&self, id: OutboxEventId) -> Result<(), PortUnavailable> {
        sqlx::query(ACKNOWLEDGE_SQL)
            .bind(id.as_bytes().as_slice())
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn record_failure(
        &self,
        id: OutboxEventId,
        error_code: &'static str,
    ) -> Result<(), PortUnavailable> {
        sqlx::query(RECORD_FAILURE_SQL)
            .bind(id.as_bytes().as_slice())
            .bind(error_code)
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(())
    }
}

fn unavailable(_: sqlx::Error) -> PortUnavailable {
    PortUnavailable
}

/// `None` for an unknown event version or a payload that is not `{unit_id, sense_ids}`,
/// for a confirmed sense `{unit_id, sense_id}`.
fn decode(row: &EventRow) -> Option<ClaimedEvent> {
    let (event_id, event_type, version, unit_id, payload, occurred_at, attempt_count) = row;
    let unit_id = LearningUnitId::from_bytes(unit_id.as_slice().try_into().ok()?);
    let sense = |value: &Value| uuid(value.as_str()?).map(SenseId::from_bytes);
    let sense_ids = || {
        payload
            .get("sense_ids")?
            .as_array()?
            .iter()
            .map(sense)
            .collect::<Option<Vec<_>>>()
    };
    let occurred_at = ServerInstant::from_unix_micros(*occurred_at);
    let event = match (event_type.as_str(), *version) {
        (LEARNING_UNIT_CREATED_V1, LEARNING_UNIT_CREATED_VERSION) => {
            LearningUnitEvent::Created(LearningUnitCreatedV1 {
                unit_id,
                sense_ids: sense_ids()?,
                occurred_at,
            })
        }
        (LEARNING_UNIT_SENSE_CONFIRMED_V1, LEARNING_UNIT_SENSE_CONFIRMED_VERSION) => {
            LearningUnitEvent::SenseConfirmed(LearningUnitSenseConfirmedV1 {
                unit_id,
                sense_id: sense(payload.get("sense_id")?)?,
                occurred_at,
            })
        }
        (LEARNING_UNIT_DELETED_V1, LEARNING_UNIT_DELETED_VERSION) => {
            LearningUnitEvent::Deleted(LearningUnitDeletedV1 {
                unit_id,
                sense_ids: sense_ids()?,
                occurred_at,
            })
        }
        _ => return None,
    };
    Some(ClaimedEvent {
        event_id: OutboxEventId::from_bytes(event_id.as_slice().try_into().ok()?),
        event,
        attempt_count: *attempt_count,
    })
}

/// Bytes of a canonical UUID string.
fn uuid(text: &str) -> Option<[u8; 16]> {
    hex::decode(text.replace('-', "")).ok()?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn row(event_type: &str, version: i32, payload: Value) -> EventRow {
        (
            vec![1; 16],
            event_type.to_owned(),
            version,
            vec![5; 16],
            payload,
            10,
            2,
        )
    }

    #[test]
    fn stored_events_decode_and_malformed_ones_are_refused() {
        let payload = json!({
            "unit_id": "05050505-0505-0505-0505-050505050505",
            "sense_ids": ["11111111-1111-1111-1111-111111111111"],
        });
        let unit_id = LearningUnitId::from_bytes([5; 16]);
        let sense_ids = vec![SenseId::from_bytes([0x11; 16])];
        let occurred_at = ServerInstant::from_unix_micros(10);
        assert_eq!(
            decode(&row("LearningUnitCreatedV1", 1, payload.clone())),
            Some(ClaimedEvent {
                event_id: OutboxEventId::from_bytes([1; 16]),
                event: LearningUnitEvent::Created(LearningUnitCreatedV1 {
                    unit_id,
                    sense_ids: sense_ids.clone(),
                    occurred_at,
                }),
                attempt_count: 2,
            })
        );
        assert_eq!(
            decode(&row("LearningUnitDeletedV1", 1, payload.clone())).map(|c| c.event),
            Some(LearningUnitEvent::Deleted(LearningUnitDeletedV1 {
                unit_id,
                sense_ids,
                occurred_at,
            }))
        );
        assert_eq!(decode(&row("LearningUnitCreatedV1", 2, payload)), None);
        let malformed = json!({ "sense_ids": ["not-a-uuid"] });
        assert_eq!(decode(&row("LearningUnitCreatedV1", 1, malformed)), None);
    }

    #[test]
    fn a_confirmed_sense_decodes_with_its_one_sense() {
        let payload = json!({
            "unit_id": "05050505-0505-0505-0505-050505050505",
            "sense_id": "11111111-1111-1111-1111-111111111111",
        });
        assert_eq!(
            decode(&row("LearningUnitSenseConfirmedV1", 1, payload.clone())).map(|c| c.event),
            Some(LearningUnitEvent::SenseConfirmed(
                LearningUnitSenseConfirmedV1 {
                    unit_id: LearningUnitId::from_bytes([5; 16]),
                    sense_id: SenseId::from_bytes([0x11; 16]),
                    occurred_at: ServerInstant::from_unix_micros(10),
                }
            ))
        );
        assert_eq!(
            decode(&row("LearningUnitSenseConfirmedV1", 2, payload)),
            None
        );
        let list = json!({ "sense_ids": ["11111111-1111-1111-1111-111111111111"] });
        assert_eq!(decode(&row("LearningUnitSenseConfirmedV1", 1, list)), None);
        let malformed = json!({ "sense_id": "not-a-uuid" });
        assert_eq!(
            decode(&row("LearningUnitSenseConfirmedV1", 1, malformed)),
            None
        );
    }
}
