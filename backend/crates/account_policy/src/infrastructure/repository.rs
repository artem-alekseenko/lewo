use crate::application::{
    Document, DocumentRegistryStatus, Mutation, PolicyError, PolicyRepository, PolicySession,
    RegistryEntry, Revision, Snapshot,
    rights::{
        PolicyOwnerRightsRepository, PolicyRetentionRepository, PolicyRightsRepositoryError,
        RetentionBatchOutcome,
    },
};
use crate::domain::{Access, Consent, Decision, Entitlement};
use async_trait::async_trait;
use serde_json::Value;
use shared_kernel::ServerInstant;
use sqlx::{PgConnection, PgPool, Postgres, Row, pool::PoolConnection};

#[derive(Clone)]
pub(crate) struct Repository {
    pool: PgPool,
    source_pattern: &'static str,
}

impl Repository {
    pub(crate) fn new(pool: PgPool, source_pattern: &'static str) -> Self {
        Self {
            pool,
            source_pattern,
        }
    }

    pub(crate) fn production(pool: PgPool) -> Self {
        Self::new(
            pool,
            crate::application::document_origin::PRODUCTION_SOURCE_PATTERN,
        )
    }
}

const LOAD_OWNED_EXPORT_SQL: &str = "SELECT jsonb_build_object('evidence',COALESCE((SELECT jsonb_agg(to_jsonb(e)-'principal_key') FROM account_policy.evidence_events e WHERE principal_key=$1),'[]'::jsonb),'entitlements',COALESCE((SELECT jsonb_agg(to_jsonb(e)-'principal_key'-'operator_id'-'reason') FROM account_policy.entitlement_revisions e WHERE principal_key=$1),'[]'::jsonb),'decisions',COALESCE((SELECT jsonb_agg(to_jsonb(e)-'principal_key') FROM account_policy.decision_revisions e WHERE principal_key=$1),'[]'::jsonb))::text";
const ERASE_OWNED_SQL: &str = "SELECT account_policy.erase_principal($1)";
const EXPIRE_SECURITY_AUDIT_SQL: &str = "SELECT account_policy.expire_security_audit($1, $2)";

#[async_trait]
impl PolicyOwnerRightsRepository for Repository {
    async fn load_owned_export(
        &self,
        principal_key: &str,
    ) -> Result<Value, PolicyRightsRepositoryError> {
        let output: String = sqlx::query_scalar(LOAD_OWNED_EXPORT_SQL)
            .bind(principal_key)
            .fetch_one(&self.pool)
            .await
            .map_err(rights_unavailable)?;
        serde_json::from_str(&output).map_err(|_| PolicyRightsRepositoryError::CorruptStoredState)
    }

    async fn erase_owned(&self, principal_key: &str) -> Result<u64, PolicyRightsRepositoryError> {
        let removed: i64 = sqlx::query_scalar(ERASE_OWNED_SQL)
            .bind(principal_key)
            .fetch_one(&self.pool)
            .await
            .map_err(rights_unavailable)?;
        u64::try_from(removed).map_err(|_| PolicyRightsRepositoryError::CorruptStoredState)
    }
}

#[async_trait]
impl PolicyRetentionRepository for Repository {
    async fn expire_security_audits(
        &self,
        occurred_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, PolicyRightsRepositoryError> {
        if batch_limit == 0 {
            return Err(PolicyRightsRepositoryError::InvalidBatchLimit);
        }
        let limit = i32::try_from(batch_limit)
            .map_err(|_| PolicyRightsRepositoryError::InvalidBatchLimit)?;
        let removed: i64 = sqlx::query_scalar(EXPIRE_SECURITY_AUDIT_SQL)
            .bind(occurred_at_cutoff.as_unix_micros())
            .bind(limit)
            .fetch_one(&self.pool)
            .await
            .map_err(rights_unavailable)?;
        Ok(RetentionBatchOutcome::new(u64::try_from(removed).map_err(
            |_| PolicyRightsRepositoryError::CorruptStoredState,
        )?))
    }
}

fn rights_unavailable(_: sqlx::Error) -> PolicyRightsRepositoryError {
    PolicyRightsRepositoryError::Unavailable
}
struct Session {
    connection: PoolConnection<Postgres>,
    key: String,
    source_pattern: &'static str,
}
fn unavailable(_: sqlx::Error) -> PolicyError {
    PolicyError::Unavailable
}

impl Repository {
    /// Validity of the registry at the database clock, outside any principal lock.
    pub(crate) async fn document_registry(&self) -> Result<DocumentRegistryStatus, PolicyError> {
        let mut connection = self.pool.acquire().await.map_err(unavailable)?;
        // The timeout is session state; never return the connection to the pool.
        connection.close_on_drop();
        sqlx::query("SET statement_timeout = '5s'")
            .execute(&mut *connection)
            .await
            .map_err(unavailable)?;
        let now: i64 =
            sqlx::query_scalar("SELECT (extract(epoch FROM clock_timestamp())*1000000)::bigint")
                .fetch_one(&mut *connection)
                .await
                .map_err(unavailable)?;
        let (_, registry) = current_documents(&mut connection, now, self.source_pattern).await?;
        Ok(registry)
    }
}

/// Current document per purpose at `now` for `source_pattern`, and the registry
/// validity that decides whether they may be presented.
async fn current_documents(
    connection: &mut PgConnection,
    now: i64,
    source_pattern: &str,
) -> Result<(Vec<Document>, DocumentRegistryStatus), PolicyError> {
    let rows = sqlx::query(
        "SELECT DISTINCT ON (purpose) purpose,version,digest,locale,source,required,approved,applicability
           FROM account_policy.documents
          WHERE effective_at <= $1
            AND source ~ $2
          ORDER BY purpose,effective_at DESC",
    )
    .bind(now)
    .bind(source_pattern)
    .fetch_all(&mut *connection)
    .await
    .map_err(unavailable)?;
    let mut documents = Vec::with_capacity(rows.len());
    let mut validity = Vec::with_capacity(rows.len());
    for row in rows {
        let approved: bool = row.try_get("approved").map_err(unavailable)?;
        let applicability: String = row.try_get("applicability").map_err(unavailable)?;
        validity.push((approved, applicability));
        documents.push(Document {
            purpose: row.try_get("purpose").map_err(unavailable)?,
            version: row.try_get("version").map_err(unavailable)?,
            digest: row.try_get("digest").map_err(unavailable)?,
            locale: row.try_get("locale").map_err(unavailable)?,
            source: row.try_get("source").map_err(unavailable)?,
            required: row.try_get("required").map_err(unavailable)?,
        });
    }
    let entries: Vec<RegistryEntry<'_>> = documents
        .iter()
        .zip(&validity)
        .map(|(document, (approved, applicability))| RegistryEntry {
            purpose: &document.purpose,
            approved: *approved,
            applicability,
        })
        .collect();
    let registry = DocumentRegistryStatus::from_current(&entries);
    Ok((documents, registry))
}

fn write_error(error: sqlx::Error) -> PolicyError {
    if let sqlx::Error::Database(database) = &error
        && database.code().as_deref() == Some("23505")
    {
        return PolicyError::Conflict;
    }
    PolicyError::Unavailable
}

fn decision_from_row(row: &sqlx::postgres::PgRow) -> Result<Revision, PolicyError> {
    Ok(Revision {
        id: row.try_get("revision").map_err(unavailable)?,
        policy_version: row.try_get("policy_version").map_err(unavailable)?,
        decided_at: row.try_get("decided_at").map_err(unavailable)?,
        applied: row.try_get("applied").map_err(unavailable)?,
        superseded: row.try_get("superseded").map_err(unavailable)?,
        decision: Decision {
            access: match row
                .try_get::<String, _>("product_access")
                .map_err(unavailable)?
                .as_str()
            {
                "allowed" => Access::Allowed,
                "denied" => Access::Denied,
                _ => Access::Unavailable,
            },
            consent: match row
                .try_get::<String, _>("required_consent")
                .map_err(unavailable)?
                .as_str()
            {
                "satisfied" => Consent::Satisfied,
                "unsatisfied" => Consent::Unsatisfied,
                _ => Consent::Unavailable,
            },
            valid_until: row.try_get("valid_until").map_err(unavailable)?,
        },
    })
}

#[async_trait]
impl PolicyRepository for Repository {
    async fn lock(&self, key: &str) -> Result<Box<dyn PolicySession>, PolicyError> {
        let mut connection = self.pool.acquire().await.map_err(unavailable)?;
        // Closing (also on cancellation) releases all session locks; never return them to pool.
        connection.close_on_drop();
        sqlx::query("SET statement_timeout = '5s'")
            .execute(&mut *connection)
            .await
            .map_err(unavailable)?;
        sqlx::query("SELECT pg_advisory_lock(hashtextextended($1, 4004))")
            .bind(key)
            .execute(&mut *connection)
            .await
            .map_err(unavailable)?;
        Ok(Box::new(Session {
            connection,
            key: key.to_owned(),
            source_pattern: self.source_pattern,
        }))
    }
}
#[async_trait]
impl PolicySession for Session {
    async fn snapshot(&mut self) -> Result<Snapshot, PolicyError> {
        let now: i64 =
            sqlx::query_scalar("SELECT (extract(epoch FROM clock_timestamp())*1000000)::bigint")
                .fetch_one(&mut *self.connection)
                .await
                .map_err(unavailable)?;
        let beta_end = sqlx::query_scalar(
            "SELECT ends_at FROM account_policy.beta_revisions ORDER BY revision DESC LIMIT 1",
        )
        .fetch_optional(&mut *self.connection)
        .await
        .map_err(unavailable)?;
        let (mut documents, registry) =
            current_documents(&mut self.connection, now, self.source_pattern).await?;
        let registry_valid = registry.is_valid();
        // Never present draft documents for acceptance.
        if !registry_valid {
            documents.clear();
        }
        let next_document_change: Option<i64> = sqlx::query_scalar(
            "SELECT min(effective_at) FROM account_policy.documents WHERE effective_at > $1 AND source ~ $2",
        )
        .bind(now)
        .bind(self.source_pattern)
        .fetch_one(&mut *self.connection)
        .await
        .map_err(unavailable)?;
        let entitlement = sqlx::query(
            "SELECT starts_at,ends_at,status
               FROM account_policy.entitlement_revisions
              WHERE principal_key=$1
              ORDER BY revision DESC LIMIT 1",
        )
        .bind(&self.key)
        .fetch_optional(&mut *self.connection)
        .await
        .map_err(unavailable)?
        .map(|r| {
            Ok::<_, PolicyError>(Entitlement {
                starts_at: r.try_get("starts_at").map_err(unavailable)?,
                ends_at: r.try_get("ends_at").map_err(unavailable)?,
                revoked: r.try_get::<String, _>("status").map_err(unavailable)? == "revoked",
            })
        })
        .transpose()?;
        let payloads: Vec<String> = sqlx::query_scalar(
            "SELECT payload::text FROM account_policy.evidence_events
              WHERE principal_key=$1 ORDER BY revision",
        )
        .bind(&self.key)
        .fetch_all(&mut *self.connection)
        .await
        .map_err(unavailable)?;
        let events = payloads
            .iter()
            .map(|p| serde_json::from_str(p).map_err(|_| PolicyError::Unavailable))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Snapshot {
            now,
            beta_end,
            documents,
            registry_valid,
            next_document_change,
            entitlement,
            events,
        })
    }
    async fn stored_event(&mut self, id: &str) -> Result<Option<Mutation>, PolicyError> {
        let payload: Option<String> = sqlx::query_scalar(
            "SELECT payload::text FROM account_policy.evidence_events
              WHERE principal_key=$1 AND operation_id=$2::uuid",
        )
        .bind(&self.key)
        .bind(id)
        .fetch_optional(&mut *self.connection)
        .await
        .map_err(unavailable)?;
        payload
            .map(|payload| serde_json::from_str(&payload).map_err(|_| PolicyError::Unavailable))
            .transpose()
    }
    async fn append_event(&mut self, id: &str, event: &Mutation) -> Result<(), PolicyError> {
        let payload = serde_json::to_string(event).map_err(|_| PolicyError::InvalidRequest)?;
        if let Some(old) = self.stored_event(id).await? {
            return if old == *event {
                Ok(())
            } else {
                Err(PolicyError::Conflict)
            };
        }
        sqlx::query(
            "INSERT INTO account_policy.evidence_events(principal_key,operation_id,payload)
             VALUES($1,$2::uuid,$3::jsonb)",
        )
        .bind(&self.key)
        .bind(id)
        .bind(payload)
        .execute(&mut *self.connection)
        .await
        .map_err(write_error)?;
        Ok(())
    }
    async fn latest(&mut self) -> Result<Option<Revision>, PolicyError> {
        let row = sqlx::query(
            "SELECT revision,policy_version,decided_at,valid_until,product_access,required_consent,
                    applied_at IS NOT NULL AS applied,
                    superseded_at IS NOT NULL AS superseded
               FROM account_policy.decision_revisions
              WHERE principal_key=$1
              ORDER BY revision DESC LIMIT 1",
        )
        .bind(&self.key)
        .fetch_optional(&mut *self.connection)
        .await
        .map_err(unavailable)?;
        row.map(|r| decision_from_row(&r)).transpose()
    }
    async fn append_revision(
        &mut self,
        now: i64,
        decision: Decision,
    ) -> Result<Revision, PolicyError> {
        let access = match decision.access {
            Access::Allowed => "allowed",
            Access::Denied => "denied",
            Access::Unavailable => "unavailable",
        };
        let consent = match decision.consent {
            Consent::Satisfied => "satisfied",
            Consent::Unsatisfied => "unsatisfied",
            Consent::Unavailable => "unavailable",
        };
        // Runtime may UPDATE only applied_at/superseded_at, so unique policy_version
        // must be issued in the same INSERT as the identity revision (FR-007).
        let row = sqlx::query(
            "WITH issued AS (
               SELECT nextval('account_policy.decision_revisions_revision_seq') AS revision
             )
             INSERT INTO account_policy.decision_revisions(
               revision, principal_key, policy_version, product_access, required_consent,
               decided_at, valid_until
             )
             OVERRIDING SYSTEM VALUE
             SELECT
               revision,
               $1,
               'account-policy-v1-' || revision::text,
               $2, $3, $4, $5
             FROM issued
             RETURNING revision, policy_version, decided_at, valid_until, product_access,
                       required_consent, false AS applied, false AS superseded",
        )
        .bind(&self.key)
        .bind(access)
        .bind(consent)
        .bind(now)
        .bind(decision.valid_until)
        .fetch_one(&mut *self.connection)
        .await
        .map_err(unavailable)?;
        decision_from_row(&row)
    }
    async fn attempt(&mut self, id: i64, outcome: &str) -> Result<(), PolicyError> {
        use sqlx::Acquire;
        let mut tx = self.connection.begin().await.map_err(unavailable)?;
        sqlx::query(
            "INSERT INTO account_policy.application_attempts(decision_revision,outcome)
             VALUES($1,$2)",
        )
        .bind(id)
        .bind(outcome)
        .execute(&mut *tx)
        .await
        .map_err(unavailable)?;
        if outcome == "applied" {
            sqlx::query(
                "UPDATE account_policy.decision_revisions
                    SET applied_at=clock_timestamp()
                  WHERE revision=$1 AND principal_key=$2",
            )
            .bind(id)
            .bind(&self.key)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        } else if outcome == "expired" {
            sqlx::query(
                "UPDATE account_policy.decision_revisions
                    SET superseded_at=clock_timestamp()
                  WHERE revision=$1 AND principal_key=$2",
            )
            .bind(id)
            .bind(&self.key)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        }
        tx.commit().await.map_err(unavailable)
    }
}
