//! SQLx deleted-identity tombstone adapter using only the owned digest API.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use sqlx::{PgConnection, PgPool, QueryBuilder, Row};
use tokio::sync::Mutex;

use crate::application::ports::ExternalIdentity;
use crate::application::ports::tombstone_repository::{
    TombstoneLookupResult, TombstoneRepository, TombstoneRepositoryError, TombstoneWriteResult,
};
use crate::infrastructure::crypto::deleted_identity_digest::{
    DeletedIdentityDigest, DeletedIdentityDigestError, StoredDeletedIdentityDigest,
};

const MAXIMUM_LOOKUP_KEYS: usize = 32;

/// PostgreSQL non-rebinding tombstone repository.
///
/// `created_at` is the immutable time at which the physical row was first
/// inserted. `blocked_until` is the sole authoritative timestamp for the
/// current non-rebinding protection window and the only column changed by a
/// re-arm. Future retention eligibility must therefore use `blocked_until`;
/// an old `created_at` alone never makes a re-armed row eligible for cleanup.
#[derive(Clone)]
pub struct SqlxTombstoneRepository {
    pool: PgPool,
    digest: DeletedIdentityDigest,
    non_rebinding_horizon: Duration,
    coverage_validated: Arc<AtomicBool>,
    coverage_validation_lock: Arc<Mutex<()>>,
}

impl SqlxTombstoneRepository {
    pub fn new(
        pool: PgPool,
        digest: DeletedIdentityDigest,
        non_rebinding_horizon: Duration,
    ) -> Result<Self, TombstoneRepositoryError> {
        if non_rebinding_horizon.is_zero()
            || i64::try_from(non_rebinding_horizon.as_micros()).is_err()
        {
            return Err(TombstoneRepositoryError::CryptoConfiguration);
        }
        Ok(Self {
            pool,
            digest,
            non_rebinding_horizon,
            coverage_validated: Arc::new(AtomicBool::new(false)),
            coverage_validation_lock: Arc::new(Mutex::new(())),
        })
    }

    pub fn coverage_validated_handle(&self) -> Arc<AtomicBool> {
        self.coverage_validated.clone()
    }

    #[must_use]
    pub fn digest(&self) -> DeletedIdentityDigest {
        self.digest.clone()
    }
}

#[async_trait]
impl TombstoneRepository for SqlxTombstoneRepository {
    async fn validate_active_key_coverage(&self) -> Result<(), TombstoneRepositoryError> {
        // Cloned repository handles share this lock, so concurrent readiness
        // checks cannot publish stale success after a later serialized failure.
        let _validation = self.coverage_validation_lock.lock().await;
        self.coverage_validated.store(false, Ordering::Release);
        ensure_complete_active_key_coverage(&self.pool, &self.digest, self.digest.now()).await?;
        self.coverage_validated.store(true, Ordering::Release);
        Ok(())
    }

    async fn create(
        &self,
        external_identity: &ExternalIdentity,
    ) -> Result<TombstoneWriteResult, TombstoneRepositoryError> {
        let artifact = self.digest.create(external_identity).map_err(map_crypto)?;
        let candidates = self
            .digest
            .lookup_candidates(external_identity)
            .map_err(map_crypto)?;
        let created_at = self.digest.now();
        let horizon_micros = i64::try_from(self.non_rebinding_horizon.as_micros())
            .map_err(|_| TombstoneRepositoryError::CryptoConfiguration)?;
        let blocked_until_micros = created_at
            .as_unix_micros()
            .checked_add(horizon_micros)
            .ok_or(TombstoneRepositoryError::CryptoConfiguration)?;
        let blocked_until = ServerInstant::from_unix_micros(blocked_until_micros);

        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| TombstoneRepositoryError::Unavailable)?;
        lock_candidate_digests(&mut transaction, &candidates).await?;
        let rows = load_matching_rows(&mut transaction, &candidates).await?;
        let mut authoritative_existing = None;
        for row in &rows {
            verify_stored_row(&self.digest, row, external_identity)?;
            let blocked_until = ServerInstant::from_unix_micros(row.blocked_until_micros);
            if blocked_until > created_at {
                authoritative_existing = Some(
                    authoritative_existing.map_or(blocked_until, |current: ServerInstant| {
                        current.max(blocked_until)
                    }),
                );
            }
        }
        if let Some(blocked_until) = authoritative_existing {
            transaction
                .commit()
                .await
                .map_err(|_| TombstoneRepositoryError::Unavailable)?;
            return Ok(TombstoneWriteResult::AlreadyProtected { blocked_until });
        }

        if let Some(row) = rows
            .iter()
            .find(|row| row.identity_digest.as_slice() == artifact.digest_bytes())
        {
            if row.digest_key_id != artifact.key_id().as_str() {
                return Err(TombstoneRepositoryError::CorruptStoredState);
            }
            let updated = sqlx::query(
                "UPDATE identity_access.deleted_identity_tombstones
                    SET blocked_until =
                            TIMESTAMPTZ 'epoch' + $3 * INTERVAL '1 microsecond'
                  WHERE identity_digest = $1
                    AND digest_key_id = $2
                    AND blocked_until <=
                        TIMESTAMPTZ 'epoch' + $4 * INTERVAL '1 microsecond'
                    AND blocked_until <
                        TIMESTAMPTZ 'epoch' + $3 * INTERVAL '1 microsecond'",
            )
            .bind(artifact.digest_bytes().as_slice())
            .bind(artifact.key_id().as_str())
            .bind(blocked_until_micros)
            .bind(created_at.as_unix_micros())
            .execute(&mut *transaction)
            .await
            .map_err(|_| TombstoneRepositoryError::Unavailable)?
            .rows_affected();
            if updated != 1 {
                return Err(TombstoneRepositoryError::CorruptStoredState);
            }
            transaction
                .commit()
                .await
                .map_err(|_| TombstoneRepositoryError::Unavailable)?;
            return Ok(TombstoneWriteResult::Created { blocked_until });
        }

        let inserted = sqlx::query(
            "INSERT INTO identity_access.deleted_identity_tombstones(
                identity_digest, digest_key_id, blocked_until, created_at)
             VALUES (
                $1, $2,
                TIMESTAMPTZ 'epoch' + $3 * INTERVAL '1 microsecond',
                TIMESTAMPTZ 'epoch' + $4 * INTERVAL '1 microsecond')
             ON CONFLICT (identity_digest) DO NOTHING",
        )
        .bind(artifact.digest_bytes().as_slice())
        .bind(artifact.key_id().as_str())
        .bind(blocked_until_micros)
        .bind(created_at.as_unix_micros())
        .execute(&mut *transaction)
        .await
        .map_err(|_| TombstoneRepositoryError::Unavailable)?
        .rows_affected();

        if inserted == 1 {
            transaction
                .commit()
                .await
                .map_err(|_| TombstoneRepositoryError::Unavailable)?;
            return Ok(TombstoneWriteResult::Created { blocked_until });
        }
        if inserted != 0 {
            return Err(TombstoneRepositoryError::CorruptStoredState);
        }

        let row = sqlx::query(
            "SELECT identity_digest, digest_key_id,
                    (EXTRACT(EPOCH FROM blocked_until) * 1000000)::bigint
                        AS blocked_until_micros
               FROM identity_access.deleted_identity_tombstones
              WHERE identity_digest = $1",
        )
        .bind(artifact.digest_bytes().as_slice())
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| TombstoneRepositoryError::Unavailable)?
        .ok_or(TombstoneRepositoryError::Conflict)?;
        let row = stored_row_from_pg(&row)?;
        verify_stored_row(&self.digest, &row, external_identity)?;
        if row.digest_key_id != artifact.key_id().as_str()
            || row.blocked_until_micros <= created_at.as_unix_micros()
        {
            return Err(TombstoneRepositoryError::CorruptStoredState);
        }
        transaction
            .commit()
            .await
            .map_err(|_| TombstoneRepositoryError::Unavailable)?;
        Ok(TombstoneWriteResult::AlreadyProtected {
            blocked_until: ServerInstant::from_unix_micros(row.blocked_until_micros),
        })
    }

    async fn lookup(
        &self,
        external_identity: &ExternalIdentity,
    ) -> Result<TombstoneLookupResult, TombstoneRepositoryError> {
        if !self.coverage_validated.load(Ordering::Acquire) {
            return Err(TombstoneRepositoryError::VerificationCoverageGap);
        }
        let now = self.digest.now();
        let known_key_ids = self.digest.verifiable_key_ids_at(now);
        let candidates = self
            .digest
            .lookup_candidates_at(external_identity, now)
            .map_err(map_crypto)?;

        // The guard and identity-specific lookup share one repeatable-read
        // snapshot. An unknown-key insertion concurrent with this transaction
        // therefore linearizes either before the guard (and fails closed) or
        // after this lookup; readiness evidence alone is never used to justify
        // NotBlocked.
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| TombstoneRepositoryError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(|_| TombstoneRepositoryError::Unavailable)?;
        ensure_no_unknown_active_keys(&mut transaction, now, &known_key_ids).await?;

        let mut query = QueryBuilder::new(
            "SELECT identity_digest, digest_key_id,
                    (EXTRACT(EPOCH FROM blocked_until) * 1000000)::bigint
                        AS blocked_until_micros
               FROM identity_access.deleted_identity_tombstones
              WHERE blocked_until > TIMESTAMPTZ 'epoch' + ",
        );
        query.push_bind(now.as_unix_micros());
        query.push(" * INTERVAL '1 microsecond' AND (");
        for (index, candidate) in candidates.iter().enumerate() {
            if index > 0 {
                query.push(" OR ");
            }
            query.push("identity_digest = ");
            query.push_bind(candidate.digest_bytes().as_slice());
        }
        query.push(") ORDER BY blocked_until DESC LIMIT ");
        query.push_bind(i64::try_from(MAXIMUM_LOOKUP_KEYS + 1).unwrap_or(33));
        let rows = query
            .build()
            .fetch_all(&mut *transaction)
            .await
            .map_err(|_| TombstoneRepositoryError::Unavailable)?;
        if rows.len() > MAXIMUM_LOOKUP_KEYS {
            return Err(TombstoneRepositoryError::CorruptStoredState);
        }

        let mut blocked_until = None;
        for row in rows {
            let row = stored_row_from_pg(&row)?;
            verify_stored_row(&self.digest, &row, external_identity)?;
            let value = ServerInstant::from_unix_micros(row.blocked_until_micros);
            blocked_until =
                Some(blocked_until.map_or(value, |current: ServerInstant| current.max(value)));
        }

        let result = match blocked_until {
            Some(value) => TombstoneLookupResult::BlockedUntil(value),
            None => TombstoneLookupResult::NotBlocked,
        };
        transaction
            .commit()
            .await
            .map_err(|_| TombstoneRepositoryError::Unavailable)?;
        Ok(result)
    }
}

/// Tombstone protection lookup inside an open transaction.
///
/// Requires the same readiness evidence as [`TombstoneRepository::lookup`].
pub(crate) async fn lookup_tombstone_blocked_in_connection(
    connection: &mut PgConnection,
    digest: &DeletedIdentityDigest,
    external_identity: &ExternalIdentity,
    coverage_validated: &AtomicBool,
) -> Result<bool, TombstoneRepositoryError> {
    if !coverage_validated.load(Ordering::Acquire) {
        return Err(TombstoneRepositoryError::VerificationCoverageGap);
    }
    let now = digest.now();
    let known_key_ids = digest.verifiable_key_ids_at(now);
    let candidates = digest
        .lookup_candidates_at(external_identity, now)
        .map_err(map_crypto)?;
    ensure_no_unknown_active_keys(connection, now, &known_key_ids).await?;

    let mut query = QueryBuilder::new(
        "SELECT identity_digest, digest_key_id,
                (EXTRACT(EPOCH FROM blocked_until) * 1000000)::bigint
                    AS blocked_until_micros
           FROM identity_access.deleted_identity_tombstones
          WHERE blocked_until > TIMESTAMPTZ 'epoch' + ",
    );
    query.push_bind(now.as_unix_micros());
    query.push(" * INTERVAL '1 microsecond' AND (");
    for (index, candidate) in candidates.iter().enumerate() {
        if index > 0 {
            query.push(" OR ");
        }
        query.push("identity_digest = ");
        query.push_bind(candidate.digest_bytes().as_slice());
    }
    query.push(") ORDER BY blocked_until DESC LIMIT ");
    query.push_bind(i64::try_from(MAXIMUM_LOOKUP_KEYS + 1).unwrap_or(33));
    let rows = query
        .build()
        .fetch_all(connection)
        .await
        .map_err(|_| TombstoneRepositoryError::Unavailable)?;
    if rows.len() > MAXIMUM_LOOKUP_KEYS {
        return Err(TombstoneRepositoryError::CorruptStoredState);
    }

    let mut blocked_until = None;
    for row in rows {
        let row = stored_row_from_pg(&row)?;
        verify_stored_row(digest, &row, external_identity)?;
        let value = ServerInstant::from_unix_micros(row.blocked_until_micros);
        blocked_until =
            Some(blocked_until.map_or(value, |current: ServerInstant| current.max(value)));
    }

    Ok(blocked_until.is_some())
}

struct StoredTombstoneRow {
    identity_digest: Vec<u8>,
    digest_key_id: String,
    blocked_until_micros: i64,
}

async fn lock_candidate_digests(
    connection: &mut PgConnection,
    candidates: &[crate::infrastructure::crypto::deleted_identity_digest::DeletedIdentityDigestCandidate],
) -> Result<(), TombstoneRepositoryError> {
    let mut lock_ids: Vec<i64> = candidates
        .iter()
        .map(|candidate| {
            i64::from_be_bytes(
                candidate.digest_bytes()[..8]
                    .try_into()
                    .expect("SHA-256 candidate always has eight prefix bytes"),
            )
        })
        .collect();
    lock_ids.sort_unstable();
    lock_ids.dedup();
    sqlx::query(
        "SELECT pg_catalog.pg_advisory_xact_lock(candidate_lock)
           FROM pg_catalog.unnest($1::bigint[]) AS candidate_lock
          ORDER BY candidate_lock",
    )
    .bind(lock_ids)
    .fetch_all(connection)
    .await
    .map_err(|_| TombstoneRepositoryError::Unavailable)?;
    Ok(())
}

async fn load_matching_rows(
    connection: &mut PgConnection,
    candidates: &[crate::infrastructure::crypto::deleted_identity_digest::DeletedIdentityDigestCandidate],
) -> Result<Vec<StoredTombstoneRow>, TombstoneRepositoryError> {
    let mut query = QueryBuilder::new(
        "SELECT identity_digest, digest_key_id,
                (EXTRACT(EPOCH FROM blocked_until) * 1000000)::bigint
                    AS blocked_until_micros
           FROM identity_access.deleted_identity_tombstones
          WHERE ",
    );
    for (index, candidate) in candidates.iter().enumerate() {
        if index > 0 {
            query.push(" OR ");
        }
        query.push("identity_digest = ");
        query.push_bind(candidate.digest_bytes().as_slice());
    }
    query.push(" ORDER BY blocked_until DESC LIMIT ");
    query.push_bind(i64::try_from(MAXIMUM_LOOKUP_KEYS + 1).unwrap_or(33));
    let rows = query
        .build()
        .fetch_all(connection)
        .await
        .map_err(|_| TombstoneRepositoryError::Unavailable)?;
    if rows.len() > MAXIMUM_LOOKUP_KEYS {
        return Err(TombstoneRepositoryError::CorruptStoredState);
    }
    rows.iter().map(stored_row_from_pg).collect()
}

fn stored_row_from_pg(
    row: &sqlx::postgres::PgRow,
) -> Result<StoredTombstoneRow, TombstoneRepositoryError> {
    Ok(StoredTombstoneRow {
        identity_digest: row
            .try_get("identity_digest")
            .map_err(|_| TombstoneRepositoryError::CorruptStoredState)?,
        digest_key_id: row
            .try_get("digest_key_id")
            .map_err(|_| TombstoneRepositoryError::CorruptStoredState)?,
        blocked_until_micros: row
            .try_get("blocked_until_micros")
            .map_err(|_| TombstoneRepositoryError::CorruptStoredState)?,
    })
}

fn verify_stored_row(
    digest: &DeletedIdentityDigest,
    row: &StoredTombstoneRow,
    external_identity: &ExternalIdentity,
) -> Result<(), TombstoneRepositoryError> {
    let artifact = StoredDeletedIdentityDigest::from_persisted(
        &row.identity_digest,
        row.digest_key_id.clone(),
    )
    .map_err(map_crypto)?;
    digest
        .verify(&artifact, external_identity)
        .map_err(map_crypto)
}

async fn ensure_no_unknown_active_keys(
    connection: &mut PgConnection,
    now: ServerInstant,
    known_key_ids: &[String],
) -> Result<(), TombstoneRepositoryError> {
    let unknown_key_exists: Option<i32> = sqlx::query_scalar(
        "SELECT 1::integer
           FROM identity_access.deleted_identity_tombstones
          WHERE blocked_until >
                TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'
            AND NOT (digest_key_id = ANY($2::text[]))
          LIMIT 1",
    )
    .bind(now.as_unix_micros())
    .bind(known_key_ids)
    .fetch_optional(connection)
    .await
    .map_err(|_| TombstoneRepositoryError::Unavailable)?;
    if unknown_key_exists.is_some() {
        return Err(TombstoneRepositoryError::VerificationCoverageGap);
    }
    Ok(())
}

async fn ensure_complete_active_key_coverage(
    pool: &PgPool,
    digest: &DeletedIdentityDigest,
    now: ServerInstant,
) -> Result<(), TombstoneRepositoryError> {
    let rows = sqlx::query(
        "SELECT digest_key_id,
                (EXTRACT(EPOCH FROM MAX(blocked_until)) * 1000000)::bigint
                    AS required_until_micros
           FROM identity_access.deleted_identity_tombstones
          WHERE blocked_until > TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond'
          GROUP BY digest_key_id
          ORDER BY digest_key_id
          LIMIT 33",
    )
    .bind(now.as_unix_micros())
    .fetch_all(pool)
    .await
    .map_err(|_| TombstoneRepositoryError::Unavailable)?;
    if rows.len() > MAXIMUM_LOOKUP_KEYS {
        return Err(TombstoneRepositoryError::VerificationCoverageGap);
    }
    for row in rows {
        let key_id: String = row
            .try_get("digest_key_id")
            .map_err(|_| TombstoneRepositoryError::CorruptStoredState)?;
        let required_until = ServerInstant::from_unix_micros(
            row.try_get("required_until_micros")
                .map_err(|_| TombstoneRepositoryError::CorruptStoredState)?,
        );
        digest
            .ensure_key_is_verifiable_through(&key_id, required_until)
            .map_err(map_crypto)?;
    }
    Ok(())
}

fn map_crypto(error: DeletedIdentityDigestError) -> TombstoneRepositoryError {
    match error {
        DeletedIdentityDigestError::UnknownKeyId
        | DeletedIdentityDigestError::ExpiredRetainedKey => {
            TombstoneRepositoryError::VerificationCoverageGap
        }
        DeletedIdentityDigestError::InvalidConfiguration
        | DeletedIdentityDigestError::WrongPurpose => TombstoneRepositoryError::CryptoConfiguration,
        DeletedIdentityDigestError::MalformedDigest
        | DeletedIdentityDigestError::BindingMismatch => {
            TombstoneRepositoryError::CorruptStoredState
        }
    }
}
