//! SQLx persistence for the stable profile head and immutable `LanguageSet` rows.
//!
//! Head creation is the only place in this adapter that generates an
//! [`AccountBindingId`]. It first reads by authoritative [`ProductUserId`], then inserts
//! one independently generated candidate. Concurrent candidates converge on the
//! committed primary-key winner; the losing candidate is discarded and never written
//! over the winner. No SQL default generates or rotates a binding.
//!
//! Mutation callers retain transaction ownership so the operation row can be locked
//! before the profile head. [`SqlxProfileRepository::store_immutable_language_set`]
//! expects that caller-owned connection, locks the head, detects an unchanged normalized
//! selection, and otherwise inserts the immutable set/targets and advances the one head
//! pointer in that same transaction.

use shared_kernel::{AccountBindingId, ProductUserId};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Row};
use thiserror::Error;

use crate::domain::language_set::LanguageSet;

const BINDING_COLLISION_RETRIES: usize = 3;

/// Current persisted profile head. The binding deliberately has no unredacted `Debug`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProfileHead {
    product_user_id: ProductUserId,
    account_binding_id: AccountBindingId,
    active_language_set_id: Option<[u8; 16]>,
    active_version: u64,
}

impl ProfileHead {
    #[must_use]
    pub(crate) const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub(crate) const fn account_binding_id(self) -> AccountBindingId {
        self.account_binding_id
    }

    #[must_use]
    pub(crate) const fn active_language_set_id(self) -> Option<[u8; 16]> {
        self.active_language_set_id
    }

    #[must_use]
    pub(crate) const fn active_version(self) -> u64 {
        self.active_version
    }
}

/// Persistence identities accompanying an already validated domain `LanguageSet`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct NewLanguageSetIds {
    language_set_id: [u8; 16],
    accepted_operation_id: [u8; 16],
}

impl NewLanguageSetIds {
    #[must_use]
    pub(crate) const fn new(language_set_id: [u8; 16], accepted_operation_id: [u8; 16]) -> Self {
        Self {
            language_set_id,
            accepted_operation_id,
        }
    }
}

/// Owner-scoped immutable set fields restored for mutation replay projection.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PersistedImmutableLanguageSet {
    language_set_id: [u8; 16],
    version: u64,
    catalogue_version: u64,
    native_option_id: String,
    learning_option_id: String,
    target_option_ids: Vec<String>,
}

impl PersistedImmutableLanguageSet {
    #[must_use]
    pub(crate) const fn language_set_id(&self) -> [u8; 16] {
        self.language_set_id
    }

    #[must_use]
    pub(crate) const fn version(&self) -> u64 {
        self.version
    }

    #[must_use]
    pub(crate) const fn catalogue_version(&self) -> u64 {
        self.catalogue_version
    }

    #[must_use]
    pub(crate) fn native_option_id(&self) -> &str {
        &self.native_option_id
    }

    #[must_use]
    pub(crate) fn learning_option_id(&self) -> &str {
        &self.learning_option_id
    }

    #[must_use]
    pub(crate) fn target_option_ids(&self) -> &[String] {
        &self.target_option_ids
    }
}

/// Result of storing a normalized selection while the caller owns the transaction.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StoreLanguageSetOutcome {
    /// The active stored selection was identical; no row or version was created.
    Unchanged(ProfileHead),
    /// A new immutable row was inserted and the head advanced exactly once.
    Inserted(ProfileHead),
}

/// Bounded repository failures. No variant contains owner or binding identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(crate) enum ProfileRepositoryError {
    #[error("profile repository unavailable")]
    Unavailable,
    #[error("stored profile state is invalid")]
    CorruptStoredState,
    #[error("profile version conflict")]
    VersionConflict,
    #[error("profile persistence conflict")]
    Conflict,
}

/// PostgreSQL adapter for the `language_profile`-owned profile aggregate.
#[derive(Clone)]
pub(crate) struct SqlxProfileRepository {
    pool: PgPool,
}

impl SqlxProfileRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Read a profile head without creating one.
    pub(crate) async fn load_head(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<Option<ProfileHead>, ProfileRepositoryError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| ProfileRepositoryError::Unavailable)?;
        load_head_on(&mut connection, product_user_id, false).await
    }

    /// Return the existing head, or create it with one fresh stable binding.
    ///
    /// A normal retry reads first and therefore does not even generate a replacement
    /// candidate. Concurrent absent-head calls may generate multiple candidates, but the
    /// primary-key conflict waits for the winner and every loser returns that committed
    /// row. An independent binding-uniqueness collision generates a fresh candidate.
    pub(crate) async fn create_or_read_head(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<ProfileHead, ProfileRepositoryError> {
        if let Some(head) = self.load_head(product_user_id).await? {
            return Ok(head);
        }

        for _ in 0..BINDING_COLLISION_RETRIES {
            let candidate = AccountBindingId::generate();
            let mut transaction = self
                .pool
                .begin()
                .await
                .map_err(|_| ProfileRepositoryError::Unavailable)?;
            let inserted = sqlx::query(
                "INSERT INTO language_profile.language_profiles(
                    product_user_id, account_binding_id, active_language_set_id,
                    active_version, updated_at)
                 VALUES ($1::uuid, $2::uuid, NULL, 0, clock_timestamp())
                 ON CONFLICT (product_user_id) DO NOTHING",
            )
            .bind(uuid_text(product_user_id.as_bytes()))
            .bind(candidate.to_canonical_uuid_text())
            .execute(&mut *transaction)
            .await;

            match inserted {
                Ok(_) => {
                    let head = load_head_on(&mut transaction, product_user_id, false)
                        .await?
                        .ok_or(ProfileRepositoryError::CorruptStoredState)?;
                    transaction
                        .commit()
                        .await
                        .map_err(|_| ProfileRepositoryError::Unavailable)?;
                    return Ok(head);
                }
                Err(error) if is_binding_unique_conflict(&error) => {
                    transaction
                        .rollback()
                        .await
                        .map_err(|_| ProfileRepositoryError::Unavailable)?;
                }
                Err(error) => return Err(classify_write(error)),
            }
        }

        Err(ProfileRepositoryError::Conflict)
    }

    /// Read the owner's profile head on a caller-owned connection without locking it.
    pub(crate) async fn load_head_on_connection(
        &self,
        connection: &mut PgConnection,
        product_user_id: ProductUserId,
    ) -> Result<Option<ProfileHead>, ProfileRepositoryError> {
        load_head_on(connection, product_user_id, false).await
    }

    /// Lock the owner's profile head. Mutation callers must lock the operation row first.
    pub(crate) async fn lock_head_for_update(
        &self,
        connection: &mut PgConnection,
        product_user_id: ProductUserId,
    ) -> Result<ProfileHead, ProfileRepositoryError> {
        load_head_on(connection, product_user_id, true)
            .await?
            .ok_or(ProfileRepositoryError::CorruptStoredState)
    }

    /// Load one owner-scoped immutable set. Used to project replayed mutation results.
    pub(crate) async fn load_immutable_language_set(
        &self,
        connection: &mut PgConnection,
        product_user_id: ProductUserId,
        language_set_id: [u8; 16],
    ) -> Result<Option<PersistedImmutableLanguageSet>, ProfileRepositoryError> {
        let row = sqlx::query(
            "SELECT language_set_id::pg_catalog.text AS language_set_id,
                    version,
                    catalogue_version,
                    native_option_id::pg_catalog.text AS native_option_id,
                    learning_option_id::pg_catalog.text AS learning_option_id
               FROM language_profile.language_sets
              WHERE product_user_id = $1::uuid
                AND language_set_id = $2::uuid",
        )
        .bind(uuid_text(product_user_id.as_bytes()))
        .bind(uuid_text(&language_set_id))
        .fetch_optional(&mut *connection)
        .await
        .map_err(|_| ProfileRepositoryError::Unavailable)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let selection = load_selection(connection, product_user_id, language_set_id)
            .await?
            .ok_or(ProfileRepositoryError::CorruptStoredState)?;
        let stored_id: String = row
            .try_get("language_set_id")
            .map_err(|_| ProfileRepositoryError::CorruptStoredState)?;
        let version: i64 = row
            .try_get("version")
            .map_err(|_| ProfileRepositoryError::CorruptStoredState)?;
        let catalogue_version: i64 = row
            .try_get("catalogue_version")
            .map_err(|_| ProfileRepositoryError::CorruptStoredState)?;
        Ok(Some(PersistedImmutableLanguageSet {
            language_set_id: parse_uuid_text(&stored_id)
                .ok_or(ProfileRepositoryError::CorruptStoredState)?,
            version: u64::try_from(version)
                .map_err(|_| ProfileRepositoryError::CorruptStoredState)?,
            catalogue_version: u64::try_from(catalogue_version)
                .map_err(|_| ProfileRepositoryError::CorruptStoredState)?,
            native_option_id: selection.native_option_id,
            learning_option_id: selection.learning_option_id,
            target_option_ids: selection.target_option_ids,
        }))
    }

    /// Store a validated immutable set and advance the locked head in the caller's
    /// transaction. The caller must lock any operation row before invoking this method.
    pub(crate) async fn store_immutable_language_set(
        &self,
        connection: &mut PgConnection,
        product_user_id: ProductUserId,
        ids: NewLanguageSetIds,
        language_set: &LanguageSet,
    ) -> Result<StoreLanguageSetOutcome, ProfileRepositoryError> {
        let head = load_head_on(connection, product_user_id, true)
            .await?
            .ok_or(ProfileRepositoryError::CorruptStoredState)?;

        if let Some(active_language_set_id) = head.active_language_set_id {
            let active = load_selection(connection, product_user_id, active_language_set_id)
                .await?
                .ok_or(ProfileRepositoryError::CorruptStoredState)?;
            if active.matches(language_set) {
                return Ok(StoreLanguageSetOutcome::Unchanged(head));
            }
        } else if head.active_version != 0 {
            return Err(ProfileRepositoryError::CorruptStoredState);
        }

        let expected_version = head
            .active_version
            .checked_add(1)
            .ok_or(ProfileRepositoryError::CorruptStoredState)?;
        if language_set.version().get() != expected_version {
            return Err(ProfileRepositoryError::VersionConflict);
        }

        sqlx::query(
            "INSERT INTO language_profile.language_sets(
                language_set_id, product_user_id, version, native_option_id,
                learning_option_id, catalogue_version, normalization_rule_version,
                accepted_operation_id, created_at)
             VALUES (
                $1::uuid, $2::uuid, $3, $4::uuid, $5::uuid, $6, $7,
                $8::uuid, clock_timestamp())",
        )
        .bind(uuid_text(&ids.language_set_id))
        .bind(uuid_text(product_user_id.as_bytes()))
        .bind(
            i64::try_from(language_set.version().get())
                .map_err(|_| ProfileRepositoryError::CorruptStoredState)?,
        )
        .bind(language_set.native_option_id().canonical())
        .bind(language_set.learning_option_id().canonical())
        .bind(language_set.catalogue_version().as_i64())
        .bind(language_set.normalization_rule_version())
        .bind(uuid_text(&ids.accepted_operation_id))
        .execute(&mut *connection)
        .await
        .map_err(classify_write)?;

        for target_option_id in language_set.target_option_ids() {
            sqlx::query(
                "INSERT INTO language_profile.language_set_targets(
                    language_set_id, target_option_id)
                 VALUES ($1::uuid, $2::uuid)",
            )
            .bind(uuid_text(&ids.language_set_id))
            .bind(target_option_id.canonical())
            .execute(&mut *connection)
            .await
            .map_err(classify_write)?;
        }

        let updated = sqlx::query(
            "UPDATE language_profile.language_profiles
                SET active_language_set_id = $1::uuid,
                    active_version = $2,
                    updated_at = clock_timestamp()
              WHERE product_user_id = $3::uuid
                AND active_version = $4
                AND active_language_set_id IS NOT DISTINCT FROM $5::uuid",
        )
        .bind(uuid_text(&ids.language_set_id))
        .bind(
            i64::try_from(expected_version)
                .map_err(|_| ProfileRepositoryError::CorruptStoredState)?,
        )
        .bind(uuid_text(product_user_id.as_bytes()))
        .bind(
            i64::try_from(head.active_version)
                .map_err(|_| ProfileRepositoryError::CorruptStoredState)?,
        )
        .bind(head.active_language_set_id.map(|value| uuid_text(&value)))
        .execute(&mut *connection)
        .await
        .map_err(classify_write)?;
        if updated.rows_affected() != 1 {
            return Err(ProfileRepositoryError::VersionConflict);
        }

        Ok(StoreLanguageSetOutcome::Inserted(ProfileHead {
            product_user_id,
            account_binding_id: head.account_binding_id,
            active_language_set_id: Some(ids.language_set_id),
            active_version: expected_version,
        }))
    }
}

async fn load_head_on(
    connection: &mut PgConnection,
    product_user_id: ProductUserId,
    for_update: bool,
) -> Result<Option<ProfileHead>, ProfileRepositoryError> {
    let suffix = if for_update { " FOR UPDATE" } else { "" };
    let sql = format!(
        "SELECT product_user_id::pg_catalog.text AS product_user_id,
                account_binding_id::pg_catalog.text AS account_binding_id,
                active_language_set_id::pg_catalog.text AS active_language_set_id,
                active_version
           FROM language_profile.language_profiles
          WHERE product_user_id = $1::uuid{suffix}"
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(uuid_text(product_user_id.as_bytes()))
        .fetch_optional(connection)
        .await
        .map_err(|_| ProfileRepositoryError::Unavailable)?;
    row.as_ref().map(ProfileHead::from_row).transpose()
}

impl ProfileHead {
    fn from_row(row: &PgRow) -> Result<Self, ProfileRepositoryError> {
        let stored_product_user_id: String = row
            .try_get("product_user_id")
            .map_err(|_| ProfileRepositoryError::CorruptStoredState)?;
        let stored_binding: String = row
            .try_get("account_binding_id")
            .map_err(|_| ProfileRepositoryError::CorruptStoredState)?;
        let active_language_set_id: Option<String> = row
            .try_get("active_language_set_id")
            .map_err(|_| ProfileRepositoryError::CorruptStoredState)?;
        let active_version: i64 = row
            .try_get("active_version")
            .map_err(|_| ProfileRepositoryError::CorruptStoredState)?;

        Ok(Self {
            product_user_id: ProductUserId::from_bytes(
                parse_uuid_text(&stored_product_user_id)
                    .ok_or(ProfileRepositoryError::CorruptStoredState)?,
            ),
            account_binding_id: AccountBindingId::try_from_canonical_uuid_text(&stored_binding)
                .map_err(|_| ProfileRepositoryError::CorruptStoredState)?,
            active_language_set_id: active_language_set_id
                .map(|value| {
                    parse_uuid_text(&value).ok_or(ProfileRepositoryError::CorruptStoredState)
                })
                .transpose()?,
            active_version: u64::try_from(active_version)
                .map_err(|_| ProfileRepositoryError::CorruptStoredState)?,
        })
    }
}

struct StoredSelection {
    native_option_id: String,
    learning_option_id: String,
    target_option_ids: Vec<String>,
}

impl StoredSelection {
    fn matches(&self, language_set: &LanguageSet) -> bool {
        self.native_option_id == language_set.native_option_id().canonical()
            && self.learning_option_id == language_set.learning_option_id().canonical()
            && self.target_option_ids
                == language_set
                    .target_option_ids()
                    .iter()
                    .map(|option_id| option_id.canonical())
                    .collect::<Vec<_>>()
    }
}

async fn load_selection(
    connection: &mut PgConnection,
    product_user_id: ProductUserId,
    language_set_id: [u8; 16],
) -> Result<Option<StoredSelection>, ProfileRepositoryError> {
    let row = sqlx::query(
        "SELECT native_option_id::pg_catalog.text AS native_option_id,
                learning_option_id::pg_catalog.text AS learning_option_id
           FROM language_profile.language_sets
          WHERE product_user_id = $1::uuid
            AND language_set_id = $2::uuid",
    )
    .bind(uuid_text(product_user_id.as_bytes()))
    .bind(uuid_text(&language_set_id))
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| ProfileRepositoryError::Unavailable)?;
    let Some(row) = row else {
        return Ok(None);
    };

    let target_rows = sqlx::query(
        "SELECT target_option_id::pg_catalog.text AS target_option_id
           FROM language_profile.language_set_targets
          WHERE language_set_id = $1::uuid
          ORDER BY target_option_id",
    )
    .bind(uuid_text(&language_set_id))
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| ProfileRepositoryError::Unavailable)?;
    let target_option_ids = target_rows
        .iter()
        .map(|target| {
            target
                .try_get("target_option_id")
                .map_err(|_| ProfileRepositoryError::CorruptStoredState)
        })
        .collect::<Result<Vec<String>, _>>()?;

    Ok(Some(StoredSelection {
        native_option_id: row
            .try_get("native_option_id")
            .map_err(|_| ProfileRepositoryError::CorruptStoredState)?,
        learning_option_id: row
            .try_get("learning_option_id")
            .map_err(|_| ProfileRepositoryError::CorruptStoredState)?,
        target_option_ids,
    }))
}

fn is_binding_unique_conflict(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::Database(database) => {
            database.code().as_deref() == Some("23505")
                && database.constraint() == Some("language_profiles_account_binding_id_key")
        }
        _ => false,
    }
}

fn classify_write(error: sqlx::Error) -> ProfileRepositoryError {
    match &error {
        sqlx::Error::Database(database)
            if matches!(
                database.code().as_deref(),
                Some("23503" | "23505" | "23514")
            ) =>
        {
            ProfileRepositoryError::Conflict
        }
        _ => ProfileRepositoryError::Unavailable,
    }
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    let encoded = hex::encode(bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &encoded[0..8],
        &encoded[8..12],
        &encoded[12..16],
        &encoded[16..20],
        &encoded[20..32]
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
    hex::decode_to_slice(compact, &mut bytes).ok()?;
    Some(bytes)
}
