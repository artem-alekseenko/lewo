//! SQLx ProductUser/mapping adapter with deterministic concurrency-loser resolution.

#[cfg(feature = "phase10-test-support")]
use std::sync::Arc;

#[cfg(feature = "phase10-test-support")]
use async_trait::async_trait;
use shared_kernel::ProductUserId;
#[cfg(feature = "phase10-test-support")]
use shared_kernel::ServerClock;
#[cfg(feature = "phase10-test-support")]
use sqlx::PgPool;
use sqlx::{PgConnection, Row};

use crate::application::ports::mapping_repository::MappingRepositoryError;
#[cfg(feature = "phase10-test-support")]
use crate::application::ports::mapping_repository::{
    MappingCreateOutcome, MappingRepository, MappingResolution, MappingRuleVersion,
};
use crate::application::ports::policy_repository::PolicyPrincipalId;

#[cfg(feature = "phase10-test-support")]
use super::generate_uuid_v4;
use super::{parse_uuid_text, uuid_text};

/// PostgreSQL mapping repository.
#[cfg(feature = "phase10-test-support")]
#[derive(Clone)]
pub struct SqlxMappingRepository {
    pool: PgPool,
    clock: Arc<dyn ServerClock + Send + Sync>,
}

#[cfg(feature = "phase10-test-support")]
impl SqlxMappingRepository {
    #[must_use]
    pub fn new(pool: PgPool, clock: Arc<dyn ServerClock + Send + Sync>) -> Self {
        Self { pool, clock }
    }
}

#[cfg(feature = "phase10-test-support")]
#[async_trait]
impl MappingRepository for SqlxMappingRepository {
    async fn find_by_policy_principal(
        &self,
        policy_principal_id: PolicyPrincipalId,
    ) -> Result<Option<ProductUserId>, MappingRepositoryError> {
        load_mapping(
            self.pool.acquire().await.map_err(unavailable)?.as_mut(),
            policy_principal_id,
        )
        .await
    }

    async fn create_or_resolve(
        &self,
        policy_principal_id: PolicyPrincipalId,
        mapping_rule_version: &MappingRuleVersion,
    ) -> Result<MappingResolution, MappingRepositoryError> {
        let mut transaction = self.pool.begin().await.map_err(unavailable)?;
        let principal_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1
                  FROM identity_access.policy_principals
                 WHERE policy_principal_id = $1::uuid
                 FOR KEY SHARE)",
        )
        .bind(uuid_text(&policy_principal_id.as_bytes()))
        .fetch_one(&mut *transaction)
        .await
        .map_err(unavailable)?;
        if !principal_exists {
            return Err(MappingRepositoryError::Conflict);
        }

        if let Some(product_user_id) = load_mapping(&mut transaction, policy_principal_id).await? {
            transaction.commit().await.map_err(unavailable)?;
            return Ok(MappingResolution {
                product_user_id,
                outcome: MappingCreateOutcome::AuthoritativeWinner,
            });
        }

        sqlx::query("SAVEPOINT identity_mapping_candidate")
            .execute(&mut *transaction)
            .await
            .map_err(unavailable)?;

        let candidate_product_user = ProductUserId::from_bytes(generate_uuid_v4());
        let mapping_id = generate_uuid_v4();
        let now = self.clock.now().as_unix_micros();
        sqlx::query(
            "INSERT INTO identity_access.product_users(product_user_id, created_at)
             VALUES (
                $1::uuid,
                TIMESTAMPTZ 'epoch' + $2 * INTERVAL '1 microsecond')",
        )
        .bind(uuid_text(candidate_product_user.as_bytes()))
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(classify_mapping_write)?;

        let mapping_insert = sqlx::query(
            "INSERT INTO identity_access.external_identity_mappings(
                mapping_id, policy_principal_id, product_user_id, created_at,
                mapping_rule_version)
             VALUES (
                $1::uuid, $2::uuid, $3::uuid,
                TIMESTAMPTZ 'epoch' + $4 * INTERVAL '1 microsecond', $5)",
        )
        .bind(uuid_text(&mapping_id))
        .bind(uuid_text(&policy_principal_id.as_bytes()))
        .bind(uuid_text(candidate_product_user.as_bytes()))
        .bind(now)
        .bind(mapping_rule_version.as_str())
        .execute(&mut *transaction)
        .await;

        match mapping_insert {
            Ok(result) if result.rows_affected() == 1 => {
                sqlx::query("RELEASE SAVEPOINT identity_mapping_candidate")
                    .execute(&mut *transaction)
                    .await
                    .map_err(unavailable)?;
                transaction.commit().await.map_err(unavailable)?;
                Ok(MappingResolution {
                    product_user_id: candidate_product_user,
                    outcome: MappingCreateOutcome::Created,
                })
            }
            Ok(_) => Err(MappingRepositoryError::CorruptStoredState),
            Err(error) if is_principal_unique_conflict(&error) => {
                sqlx::query("ROLLBACK TO SAVEPOINT identity_mapping_candidate")
                    .execute(&mut *transaction)
                    .await
                    .map_err(unavailable)?;
                let winner = load_mapping(&mut transaction, policy_principal_id)
                    .await?
                    .ok_or(MappingRepositoryError::Conflict)?;
                transaction.commit().await.map_err(unavailable)?;
                Ok(MappingResolution {
                    product_user_id: winner,
                    outcome: MappingCreateOutcome::AuthoritativeWinner,
                })
            }
            Err(error) => Err(classify_mapping_write(error)),
        }
    }
}

pub(crate) async fn load_mapping(
    connection: &mut PgConnection,
    policy_principal_id: PolicyPrincipalId,
) -> Result<Option<ProductUserId>, MappingRepositoryError> {
    let rows = sqlx::query(
        "SELECT product_user_id::pg_catalog.text AS product_user_id
           FROM identity_access.external_identity_mappings
          WHERE policy_principal_id = $1::uuid
          LIMIT 2",
    )
    .bind(uuid_text(&policy_principal_id.as_bytes()))
    .fetch_all(connection)
    .await
    .map_err(unavailable)?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => {
            let value: String = row
                .try_get("product_user_id")
                .map_err(|_| MappingRepositoryError::CorruptStoredState)?;
            Ok(Some(ProductUserId::from_bytes(
                parse_uuid_text(&value).ok_or(MappingRepositoryError::CorruptStoredState)?,
            )))
        }
        _ => Err(MappingRepositoryError::CorruptStoredState),
    }
}

pub(crate) fn is_principal_unique_conflict(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::Database(database) => {
            database.code().as_deref() == Some("23505")
                && database.constraint() == Some("external_identity_mappings_principal_key")
        }
        _ => false,
    }
}

pub(crate) fn classify_mapping_write(error: sqlx::Error) -> MappingRepositoryError {
    match &error {
        sqlx::Error::Database(database)
            if matches!(
                database.code().as_deref(),
                Some("23503" | "23505" | "23514")
            ) =>
        {
            MappingRepositoryError::Conflict
        }
        _ => MappingRepositoryError::Unavailable,
    }
}

fn unavailable(_: sqlx::Error) -> MappingRepositoryError {
    MappingRepositoryError::Unavailable
}
