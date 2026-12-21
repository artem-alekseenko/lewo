//! PostgreSQL adapter of [`UnitStore`] over the runtime `lewo_learning` pool
//! (migrations 7001/7002, FR-006, FR-010, FR-025).
//!
//! A session is one transaction holding a transaction-scoped advisory lock on the
//! owner, so retries of one operation and the unit limit are serialized per owner.
//! Its time is PostgreSQL `clock_timestamp()` read after the lock. Only schema
//! `learning` is named; knowledge identifiers are opaque UUIDs. Audit records hold
//! no typed form. Outbox events carry no user id (research R8).

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde_json::{Map, Value, json};
use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::{PgPool, Postgres, Transaction};

use crate::application::outbox::{
    LEARNING_UNIT_CREATED_V1, LEARNING_UNIT_CREATED_VERSION, LearningUnitCreatedV1,
};
use crate::application::ports::{EntryRecord, PortUnavailable, SavedEntry, UnitSession, UnitStore};
use crate::domain::learning_unit::{
    ConceptId, LanguageSetId, LanguageSetVersion, LanguageTag, LearningUnit, LearningUnitId,
    SenseId,
};
use crate::domain::operation::{OperationId, OperationKind, PayloadDigest, VocabularyOperation};

const LOCK_SQL: &str = "\
SELECT pg_catalog.pg_advisory_xact_lock(
    pg_catalog.hashtextextended('learning.owner:' || pg_catalog.encode($1::bytea, 'hex'), 0))";

const NOW_SQL: &str = "SELECT (extract(epoch FROM pg_catalog.clock_timestamp()) * 1000000)::bigint";

const NEW_ID_SQL: &str = "SELECT pg_catalog.uuid_send(pg_catalog.uuidv7())";

/// `$n` microseconds since the epoch as `timestamptz`, exactly.
macro_rules! at {
    ($n:literal) => {
        concat!(
            "(pg_catalog.to_timestamp(0) + $",
            $n,
            "::bigint * interval '1 microsecond')"
        )
    };
}

macro_rules! id {
    ($n:literal) => {
        concat!("pg_catalog.encode($", $n, "::bytea, 'hex')::uuid")
    };
}

const OPERATION_SQL: &str = concat!(
    "SELECT kind, payload_digest, result, ",
    "(extract(epoch FROM created_at) * 1000000)::bigint ",
    "FROM learning.vocabulary_operations WHERE product_user_id = ",
    id!(1),
    " AND operation_id = ",
    id!(2)
);

const DELETE_OPERATION_SQL: &str = concat!(
    "DELETE FROM learning.vocabulary_operations WHERE product_user_id = ",
    id!(1),
    " AND operation_id = ",
    id!(2)
);

const UNIT_BY_CONCEPT_SQL: &str = concat!(
    "SELECT pg_catalog.uuid_send(unit_id), pg_catalog.uuid_send(concept_id), ",
    "pg_catalog.uuid_send(language_set_id), language_set_version, typed_lang, ",
    "(extract(epoch FROM created_at) * 1000000)::bigint ",
    "FROM learning.learning_units WHERE product_user_id = ",
    id!(1),
    " AND concept_id = ",
    id!(2)
);

const UNIT_SQL: &str = concat!(
    "SELECT pg_catalog.uuid_send(unit_id), pg_catalog.uuid_send(concept_id), ",
    "pg_catalog.uuid_send(language_set_id), language_set_version, typed_lang, ",
    "(extract(epoch FROM created_at) * 1000000)::bigint ",
    "FROM learning.learning_units WHERE product_user_id = ",
    id!(1),
    " AND unit_id = ",
    id!(2)
);

const SELECTIONS_SQL: &str = concat!(
    "SELECT lang, pg_catalog.uuid_send(sense_id) FROM learning.unit_selections ",
    "WHERE unit_id = ",
    id!(1),
    " ORDER BY lang"
);

const COUNT_SQL: &str = concat!(
    "SELECT count(*) FROM learning.learning_units WHERE product_user_id = ",
    id!(1)
);

const INSERT_UNIT_SQL: &str = concat!(
    "INSERT INTO learning.learning_units (unit_id, product_user_id, concept_id, ",
    "language_set_id, language_set_version, typed_lang, created_at) VALUES (",
    id!(1),
    ", ",
    id!(2),
    ", ",
    id!(3),
    ", ",
    id!(4),
    ", $5, $6, ",
    at!(7),
    ")"
);

const INSERT_SELECTIONS_SQL: &str = concat!(
    "INSERT INTO learning.unit_selections (unit_id, lang, sense_id) SELECT ",
    id!(1),
    ", t.lang, pg_catalog.encode(t.sense, 'hex')::uuid ",
    "FROM unnest($2::text[], $3::bytea[]) AS t(lang, sense)"
);

const INSERT_OPERATION_SQL: &str = concat!(
    "INSERT INTO learning.vocabulary_operations (product_user_id, operation_id, kind, ",
    "payload_digest, result, created_at, expires_at) VALUES (",
    id!(1),
    ", ",
    id!(2),
    ", $3, $4, $5, ",
    at!(6),
    ", ",
    at!(7),
    ")"
);

const INSERT_AUDIT_SQL: &str = concat!(
    "INSERT INTO learning.learning_audit_records (audit_id, occurred_at, kind, ",
    "product_user_id, operation_id, unit_id) VALUES (pg_catalog.uuidv7(), ",
    at!(1),
    ", $2, ",
    id!(3),
    ", ",
    id!(4),
    ", ",
    id!(5),
    ")"
);

/// Payload `{unit_id, sense_ids}` with canonical UUID strings, senses in the given order.
const INSERT_OUTBOX_SQL: &str = concat!(
    "INSERT INTO learning.learning_outbox (event_id, event_type, event_version, unit_id, ",
    "occurred_at, payload, available_at, attempt_count) SELECT pg_catalog.uuidv7(), $1, $2, ",
    "e.unit_id, e.at, pg_catalog.jsonb_build_object('unit_id', e.unit_id, 'sense_ids', ",
    "(SELECT COALESCE(pg_catalog.jsonb_agg(pg_catalog.encode(t.sense, 'hex')::uuid ",
    "ORDER BY t.n), '[]'::jsonb) FROM unnest($5::bytea[]) WITH ORDINALITY AS t(sense, n))), ",
    "e.at, 0 FROM (SELECT ",
    id!(4),
    " AS unit_id, ",
    at!(3),
    " AS at) AS e"
);

/// Unit store over the runtime `lewo_learning` pool.
#[derive(Debug, Clone)]
pub struct PgUnitStore {
    pool: PgPool,
}

impl PgUnitStore {
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl UnitStore for PgUnitStore {
    async fn begin(&self, owner: ProductUserId) -> Result<Box<dyn UnitSession>, PortUnavailable> {
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        sqlx::query(LOCK_SQL)
            .bind(owner.as_bytes().as_slice())
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        let now: i64 = sqlx::query_scalar(NOW_SQL)
            .fetch_one(&mut *tx)
            .await
            .map_err(unavailable)?;
        Ok(Box::new(PgUnitSession {
            tx,
            owner,
            now: ServerInstant::from_unix_micros(now),
        }))
    }
}

/// One owner-scoped transaction holding the owner's advisory lock.
struct PgUnitSession {
    tx: Transaction<'static, Postgres>,
    owner: ProductUserId,
    now: ServerInstant,
}

/// `unit_id`, `concept_id`, `language_set_id`, set version, typed language, created at.
type UnitRow = (Vec<u8>, Vec<u8>, Vec<u8>, i64, String, i64);

impl PgUnitSession {
    /// The owner's unit found by `sql` with `key` as its second bind.
    async fn load_unit(
        &mut self,
        sql: &'static str,
        key: &[u8; 16],
    ) -> Result<Option<EntryRecord>, PortUnavailable> {
        let row: Option<UnitRow> = sqlx::query_as(sql)
            .bind(self.owner.as_bytes().as_slice())
            .bind(key.as_slice())
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(unavailable)?;
        let Some((unit_id, concept_id, set_id, version, typed, created_at)) = row else {
            return Ok(None);
        };
        let rows: Vec<(String, Vec<u8>)> = sqlx::query_as(SELECTIONS_SQL)
            .bind(unit_id.as_slice())
            .fetch_all(&mut *self.tx)
            .await
            .map_err(unavailable)?;
        let mut selections = BTreeMap::new();
        for (language, sense_id) in rows {
            selections.insert(tag(&language)?, SenseId::from_bytes(uuid(&sense_id)?));
        }
        Ok(Some(EntryRecord {
            unit_id: LearningUnitId::from_bytes(uuid(&unit_id)?),
            concept_id: ConceptId::from_bytes(uuid(&concept_id)?),
            language_set_id: LanguageSetId::from_bytes(uuid(&set_id)?),
            language_set_version: version_of(version)?,
            typed_language: tag(&typed)?,
            selections,
            created_at: ServerInstant::from_unix_micros(created_at),
        }))
    }
}

#[async_trait]
impl UnitSession for PgUnitSession {
    fn now(&self) -> ServerInstant {
        self.now
    }

    async fn new_unit_id(&mut self) -> Result<LearningUnitId, PortUnavailable> {
        let bytes: Vec<u8> = sqlx::query_scalar(NEW_ID_SQL)
            .fetch_one(&mut *self.tx)
            .await
            .map_err(unavailable)?;
        Ok(LearningUnitId::from_bytes(uuid(&bytes)?))
    }

    async fn operation(
        &mut self,
        id: OperationId,
    ) -> Result<Option<VocabularyOperation<Option<SavedEntry>>>, PortUnavailable> {
        let row: Option<(String, Vec<u8>, Value, i64)> = sqlx::query_as(OPERATION_SQL)
            .bind(self.owner.as_bytes().as_slice())
            .bind(id.as_bytes().as_slice())
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(unavailable)?;
        let Some((kind, digest, result, created_at)) = row else {
            return Ok(None);
        };
        let kind = kind_of(&kind)?;
        let result = match kind {
            OperationKind::Save | OperationKind::Confirm => {
                Some(decode_saved(&result).ok_or(PortUnavailable)?)
            }
            OperationKind::Delete => None,
        };
        let digest = PayloadDigest(digest.try_into().map_err(|_| PortUnavailable)?);
        Ok(Some(VocabularyOperation::record(
            self.owner,
            id,
            kind,
            digest,
            result,
            ServerInstant::from_unix_micros(created_at),
        )))
    }

    async fn delete_operation(&mut self, id: OperationId) -> Result<(), PortUnavailable> {
        sqlx::query(DELETE_OPERATION_SQL)
            .bind(self.owner.as_bytes().as_slice())
            .bind(id.as_bytes().as_slice())
            .execute(&mut *self.tx)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn unit_by_concept(
        &mut self,
        concept_id: ConceptId,
    ) -> Result<Option<EntryRecord>, PortUnavailable> {
        self.load_unit(UNIT_BY_CONCEPT_SQL, concept_id.as_bytes())
            .await
    }

    async fn unit(&mut self, id: LearningUnitId) -> Result<Option<EntryRecord>, PortUnavailable> {
        self.load_unit(UNIT_SQL, id.as_bytes()).await
    }

    async fn unit_count(&mut self) -> Result<u64, PortUnavailable> {
        let count: i64 = sqlx::query_scalar(COUNT_SQL)
            .bind(self.owner.as_bytes().as_slice())
            .fetch_one(&mut *self.tx)
            .await
            .map_err(unavailable)?;
        u64::try_from(count).map_err(|_| PortUnavailable)
    }

    async fn insert_unit(&mut self, unit: &LearningUnit) -> Result<(), PortUnavailable> {
        let version =
            i64::try_from(unit.language_set().version().get()).map_err(|_| PortUnavailable)?;
        sqlx::query(INSERT_UNIT_SQL)
            .bind(unit.id().as_bytes().as_slice())
            .bind(unit.owner().as_bytes().as_slice())
            .bind(unit.concept_id().as_bytes().as_slice())
            .bind(unit.language_set().id().as_bytes().as_slice())
            .bind(version)
            .bind(unit.typed_language().as_str())
            .bind(unit.created_at().as_unix_micros())
            .execute(&mut *self.tx)
            .await
            .map_err(unavailable)?;
        let (languages, senses): (Vec<&str>, Vec<&[u8]>) = unit
            .selections()
            .iter()
            .map(|(language, sense)| (language.as_str(), sense.as_bytes().as_slice()))
            .unzip();
        sqlx::query(INSERT_SELECTIONS_SQL)
            .bind(unit.id().as_bytes().as_slice())
            .bind(languages)
            .bind(senses)
            .execute(&mut *self.tx)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn insert_selection(
        &mut self,
        unit_id: LearningUnitId,
        language: &LanguageTag,
        sense_id: SenseId,
    ) -> Result<(), PortUnavailable> {
        sqlx::query(INSERT_SELECTIONS_SQL)
            .bind(unit_id.as_bytes().as_slice())
            .bind(vec![language.as_str()])
            .bind(vec![sense_id.as_bytes().as_slice()])
            .execute(&mut *self.tx)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn insert_operation(
        &mut self,
        operation: &VocabularyOperation<SavedEntry>,
    ) -> Result<(), PortUnavailable> {
        sqlx::query(INSERT_OPERATION_SQL)
            .bind(self.owner.as_bytes().as_slice())
            .bind(operation.id().as_bytes().as_slice())
            .bind(kind_str(operation.kind()))
            .bind(operation.payload_digest().0.as_slice())
            .bind(encode_saved(operation.result()))
            .bind(operation.created_at().as_unix_micros())
            .bind(operation.expires_at().as_unix_micros())
            .execute(&mut *self.tx)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn insert_audit(
        &mut self,
        kind: OperationKind,
        operation_id: OperationId,
        unit_id: LearningUnitId,
    ) -> Result<(), PortUnavailable> {
        sqlx::query(INSERT_AUDIT_SQL)
            .bind(self.now.as_unix_micros())
            .bind(kind_str(kind))
            .bind(self.owner.as_bytes().as_slice())
            .bind(operation_id.as_bytes().as_slice())
            .bind(unit_id.as_bytes().as_slice())
            .execute(&mut *self.tx)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn insert_created_event(
        &mut self,
        event: &LearningUnitCreatedV1,
    ) -> Result<(), PortUnavailable> {
        let senses: Vec<&[u8]> = event
            .sense_ids
            .iter()
            .map(|sense| sense.as_bytes().as_slice())
            .collect();
        sqlx::query(INSERT_OUTBOX_SQL)
            .bind(LEARNING_UNIT_CREATED_V1)
            .bind(LEARNING_UNIT_CREATED_VERSION)
            .bind(event.occurred_at.as_unix_micros())
            .bind(event.unit_id.as_bytes().as_slice())
            .bind(senses)
            .execute(&mut *self.tx)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn commit(self: Box<Self>) -> Result<(), PortUnavailable> {
        self.tx.commit().await.map_err(unavailable)
    }
}

fn unavailable(_: sqlx::Error) -> PortUnavailable {
    PortUnavailable
}

fn uuid(bytes: &[u8]) -> Result<[u8; 16], PortUnavailable> {
    bytes.try_into().map_err(|_| PortUnavailable)
}

fn tag(value: &str) -> Result<LanguageTag, PortUnavailable> {
    LanguageTag::new(value).map_err(|_| PortUnavailable)
}

fn version_of(value: i64) -> Result<LanguageSetVersion, PortUnavailable> {
    let value = u64::try_from(value).map_err(|_| PortUnavailable)?;
    LanguageSetVersion::new(value).map_err(|_| PortUnavailable)
}

const fn kind_str(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Save => "save",
        OperationKind::Confirm => "confirm",
        OperationKind::Delete => "delete",
    }
}

fn kind_of(value: &str) -> Result<OperationKind, PortUnavailable> {
    match value {
        "save" => Ok(OperationKind::Save),
        "confirm" => Ok(OperationKind::Confirm),
        "delete" => Ok(OperationKind::Delete),
        _ => Err(PortUnavailable),
    }
}

/// Stored `save` or `confirm` result: the returned unit and whether the operation created it.
fn encode_saved(saved: &SavedEntry) -> Value {
    let entry = &saved.entry;
    let selections: Map<String, Value> = entry
        .selections
        .iter()
        .map(|(language, sense)| {
            (
                language.as_str().to_owned(),
                hex::encode(sense.as_bytes()).into(),
            )
        })
        .collect();
    json!({
        "created": saved.created,
        "unitId": hex::encode(entry.unit_id.as_bytes()),
        "conceptId": hex::encode(entry.concept_id.as_bytes()),
        "languageSetId": hex::encode(entry.language_set_id.as_bytes()),
        "languageSetVersion": entry.language_set_version.get(),
        "typedLanguage": entry.typed_language.as_str(),
        "selections": selections,
        "createdAt": entry.created_at.as_unix_micros(),
    })
}

fn decode_saved(value: &Value) -> Option<SavedEntry> {
    let id = |key: &str| -> Option<[u8; 16]> {
        hex::decode(value.get(key)?.as_str()?).ok()?.try_into().ok()
    };
    let mut selections = BTreeMap::new();
    for (language, sense) in value.get("selections")?.as_object()? {
        let sense: [u8; 16] = hex::decode(sense.as_str()?).ok()?.try_into().ok()?;
        selections.insert(LanguageTag::new(language).ok()?, SenseId::from_bytes(sense));
    }
    Some(SavedEntry {
        created: value.get("created")?.as_bool()?,
        entry: EntryRecord {
            unit_id: LearningUnitId::from_bytes(id("unitId")?),
            concept_id: ConceptId::from_bytes(id("conceptId")?),
            language_set_id: LanguageSetId::from_bytes(id("languageSetId")?),
            language_set_version: LanguageSetVersion::new(
                value.get("languageSetVersion")?.as_u64()?,
            )
            .ok()?,
            typed_language: LanguageTag::new(value.get("typedLanguage")?.as_str()?).ok()?,
            selections,
            created_at: ServerInstant::from_unix_micros(value.get("createdAt")?.as_i64()?),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_result_round_trips_through_json() {
        let tag = |value: &str| LanguageTag::new(value).expect("tag");
        let saved = SavedEntry {
            created: true,
            entry: EntryRecord {
                unit_id: LearningUnitId::from_bytes([1; 16]),
                concept_id: ConceptId::from_bytes([2; 16]),
                language_set_id: LanguageSetId::from_bytes([3; 16]),
                language_set_version: LanguageSetVersion::new(4).expect("version"),
                typed_language: tag("en"),
                selections: BTreeMap::from([
                    (tag("en"), SenseId::from_bytes([5; 16])),
                    (tag("ru"), SenseId::from_bytes([6; 16])),
                ]),
                created_at: ServerInstant::from_unix_micros(7),
            },
        };
        assert_eq!(decode_saved(&encode_saved(&saved)), Some(saved));
    }
}
