//! SQLx adapter for the `ReadLanguageProfile` and `ReadLanguageSetVersion`
//! application-owned persistence ports.
//!
//! SQL row decoding stays below the application boundary. The adapter uses the
//! authenticated `ProductUserId` only in its owner-scoped query and deliberately omits
//! it from the returned application record.

use async_trait::async_trait;
use shared_kernel::{AccountBindingId, ProductUserId, ServerInstant};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Row};

use crate::application::read_language_profile::{
    LanguageProfileReadRepository, LanguageProfileReadRepositoryError, LanguageSetId,
    StoredActiveLanguageProfile, StoredImmutableLanguageSet,
};
use crate::application::read_language_set_version::LanguageSetVersionRepository;
use crate::domain::catalogue::{CatalogueVersion, LanguageOptionId};
use crate::domain::language_set::LanguageSetVersion;

/// Private PostgreSQL implementation of the owner-scoped profile-read port.
#[derive(Clone)]
pub(crate) struct SqlxLanguageProfileReadRepository {
    pool: PgPool,
}

impl SqlxLanguageProfileReadRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl LanguageProfileReadRepository for SqlxLanguageProfileReadRepository {
    async fn load_active_language_profile(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<Option<StoredActiveLanguageProfile>, LanguageProfileReadRepositoryError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| LanguageProfileReadRepositoryError::Unavailable)?;
        let row = sqlx::query(
            "SELECT p.account_binding_id::pg_catalog.text AS account_binding_id,
                    p.active_version,
                    (EXTRACT(EPOCH FROM p.updated_at) * 1000000)::bigint AS updated_at_micros,
                    s.language_set_id::pg_catalog.text AS language_set_id,
                    s.version,
                    s.catalogue_version,
                    s.native_option_id::pg_catalog.text AS native_option_id,
                    s.learning_option_id::pg_catalog.text AS learning_option_id
               FROM language_profile.language_profiles p
               JOIN language_profile.language_sets s
                 ON s.product_user_id = p.product_user_id
                AND s.language_set_id = p.active_language_set_id
              WHERE p.product_user_id = $1::uuid",
        )
        .bind(uuid_text(product_user_id.as_bytes()))
        .fetch_optional(&mut *connection)
        .await
        .map_err(|_| LanguageProfileReadRepositoryError::Unavailable)?;
        let Some(row) = row else {
            return Ok(None);
        };

        let language_set = immutable_set(&mut connection, &row).await?;
        let active_version: i64 = required_column(&row, "active_version")?;
        let stored_version: i64 = required_column(&row, "version")?;
        if active_version != stored_version {
            return Err(LanguageProfileReadRepositoryError::CorruptStoredState);
        }
        let binding_text: String = required_column(&row, "account_binding_id")?;
        let updated_at_micros: i64 = required_column(&row, "updated_at_micros")?;

        Ok(Some(StoredActiveLanguageProfile::new(
            AccountBindingId::try_from_canonical_uuid_text(&binding_text)
                .map_err(|_| LanguageProfileReadRepositoryError::CorruptStoredState)?,
            language_set,
            ServerInstant::from_unix_micros(updated_at_micros),
        )))
    }
}

#[async_trait]
impl LanguageSetVersionRepository for SqlxLanguageProfileReadRepository {
    async fn load_language_set(
        &self,
        product_user_id: ProductUserId,
        language_set_id: LanguageSetId,
    ) -> Result<Option<StoredImmutableLanguageSet>, LanguageProfileReadRepositoryError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| LanguageProfileReadRepositoryError::Unavailable)?;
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
        .bind(uuid_text(&language_set_id.as_bytes()))
        .fetch_optional(&mut *connection)
        .await
        .map_err(|_| LanguageProfileReadRepositoryError::Unavailable)?;
        match row {
            Some(row) => immutable_set(&mut connection, &row).await.map(Some),
            None => Ok(None),
        }
    }
}

/// Decodes the `language_sets` columns of `row` and loads the targets of that set.
async fn immutable_set(
    connection: &mut PgConnection,
    row: &PgRow,
) -> Result<StoredImmutableLanguageSet, LanguageProfileReadRepositoryError> {
    let language_set_text: String = required_column(row, "language_set_id")?;
    let language_set_bytes = parse_uuid_text(&language_set_text)
        .ok_or(LanguageProfileReadRepositoryError::CorruptStoredState)?;
    let target_rows = sqlx::query(
        "SELECT target_option_id::pg_catalog.text AS target_option_id
           FROM language_profile.language_set_targets
          WHERE language_set_id = $1::uuid
          ORDER BY target_option_id",
    )
    .bind(&language_set_text)
    .fetch_all(connection)
    .await
    .map_err(|_| LanguageProfileReadRepositoryError::Unavailable)?;
    let target_option_ids = target_rows
        .iter()
        .map(|target| parse_language_option_id(target, "target_option_id"))
        .collect::<Result<Vec<_>, _>>()?;
    let version = LanguageSetVersion::new(positive_u64(required_column(row, "version")?)?)
        .map_err(|_| LanguageProfileReadRepositoryError::CorruptStoredState)?;
    let accepted_catalogue_version =
        CatalogueVersion::new(positive_u64(required_column(row, "catalogue_version")?)?)
            .map_err(|_| LanguageProfileReadRepositoryError::CorruptStoredState)?;
    Ok(StoredImmutableLanguageSet::new(
        LanguageSetId::from_bytes(language_set_bytes),
        version,
        accepted_catalogue_version,
        parse_language_option_id(row, "native_option_id")?,
        parse_language_option_id(row, "learning_option_id")?,
        target_option_ids,
    ))
}

fn required_column<T>(row: &PgRow, column: &str) -> Result<T, LanguageProfileReadRepositoryError>
where
    for<'decode> T: sqlx::Decode<'decode, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
{
    row.try_get(column)
        .map_err(|_| LanguageProfileReadRepositoryError::CorruptStoredState)
}

fn parse_language_option_id(
    row: &PgRow,
    column: &str,
) -> Result<LanguageOptionId, LanguageProfileReadRepositoryError> {
    let value: String = required_column(row, column)?;
    LanguageOptionId::parse(&value)
        .map_err(|_| LanguageProfileReadRepositoryError::CorruptStoredState)
}

fn positive_u64(value: i64) -> Result<u64, LanguageProfileReadRepositoryError> {
    u64::try_from(value).map_err(|_| LanguageProfileReadRepositoryError::CorruptStoredState)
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
