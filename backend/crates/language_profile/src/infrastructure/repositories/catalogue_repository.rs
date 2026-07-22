//! SQLx/PostgreSQL implementation of the catalogue repository port.

use async_trait::async_trait;
use std::collections::HashMap;

use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Row};

use crate::application::ports::catalogue_repository::{
    CataloguePublicationResult, CatalogueRepository, CatalogueRepositoryError,
};
use crate::domain::catalogue::{
    CatalogueInput, CatalogueVersion, LanguageOptionId, LanguageOptionInput, RoleSupport,
    ValidatedCatalogue,
};

/// Fixed transaction-scoped lock dedicated solely to catalogue publication.
///
/// The hexadecimal bytes spell `LEWOCAT1`. The value is compile-time fixed and
/// is never derived from catalogue or request input.
const CATALOGUE_PUBLICATION_ADVISORY_LOCK: i64 = 0x4c45_574f_4341_5431;
const STORED_SCHEMA_VERSION: u32 = 1;

/// PostgreSQL catalogue repository. Construction is exposed later through a
/// module-owned public interface, never by exporting this private adapter path.
#[derive(Clone)]
pub(crate) struct SqlxCatalogueRepository {
    pool: PgPool,
}

impl SqlxCatalogueRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

struct StoredVersion {
    catalogue_version: i64,
    status: String,
    content_digest: Vec<u8>,
}

impl StoredVersion {
    fn from_row(row: &PgRow) -> Result<Self, CatalogueRepositoryError> {
        Ok(Self {
            catalogue_version: row
                .try_get("catalogue_version")
                .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
            status: row
                .try_get("status")
                .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
            content_digest: row
                .try_get("content_digest")
                .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
        })
    }
}

struct StoredOption {
    language_option_id: String,
    language_subtag: String,
    script_subtag: Option<String>,
    region_subtag: Option<String>,
    bcp47_tag: String,
    direction: String,
    native_supported: bool,
    learning_supported: bool,
    target_supported: bool,
    requires_script_selection: bool,
    localized_name_key: String,
    autonym_nfc: String,
}

impl StoredOption {
    fn from_row(row: &PgRow) -> Result<Self, CatalogueRepositoryError> {
        Ok(Self {
            language_option_id: row
                .try_get("language_option_id")
                .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
            language_subtag: row
                .try_get("language_subtag")
                .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
            script_subtag: row
                .try_get("script_subtag")
                .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
            region_subtag: row
                .try_get("region_subtag")
                .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
            bcp47_tag: row
                .try_get("bcp47_tag")
                .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
            direction: row
                .try_get("direction")
                .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
            native_supported: row
                .try_get("native_supported")
                .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
            learning_supported: row
                .try_get("learning_supported")
                .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
            target_supported: row
                .try_get("target_supported")
                .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
            requires_script_selection: row
                .try_get("requires_script_selection")
                .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
            localized_name_key: row
                .try_get("localized_name_key")
                .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
            autonym_nfc: row
                .try_get("autonym_nfc")
                .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
        })
    }

    fn into_domain_input(self) -> LanguageOptionInput {
        LanguageOptionInput {
            language_option_id: self.language_option_id,
            language_subtag: self.language_subtag,
            script_subtag: self.script_subtag,
            region_subtag: self.region_subtag,
            bcp47_tag: self.bcp47_tag,
            direction: self.direction,
            native_supported: self.native_supported,
            learning_supported: self.learning_supported,
            target_supported: self.target_supported,
            requires_script_selection: self.requires_script_selection,
            localized_name_key: self.localized_name_key,
            autonym_nfc: self.autonym_nfc,
        }
    }
}

#[async_trait]
impl CatalogueRepository for SqlxCatalogueRepository {
    async fn load_active_published_catalogue(
        &self,
    ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| CatalogueRepositoryError::Unavailable)?;
        begin_consistent_read(&mut transaction).await?;
        let catalogue = load_active(&mut transaction).await?;
        transaction
            .commit()
            .await
            .map_err(|_| CatalogueRepositoryError::Unavailable)?;
        Ok(catalogue)
    }

    async fn load_published_version(
        &self,
        catalogue_version: CatalogueVersion,
    ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| CatalogueRepositoryError::Unavailable)?;
        begin_consistent_read(&mut transaction).await?;

        let stored = load_version_row(&mut transaction, catalogue_version.as_i64()).await?;
        let catalogue = match stored {
            Some(version) => Some(load_catalogue(&mut transaction, version).await?),
            None => None,
        };

        transaction
            .commit()
            .await
            .map_err(|_| CatalogueRepositoryError::Unavailable)?;
        Ok(catalogue)
    }

    async fn load_current_option_support(
        &self,
        language_option_id: LanguageOptionId,
    ) -> Result<Option<RoleSupport>, CatalogueRepositoryError> {
        let catalogue = self.load_active_published_catalogue().await?;
        Ok(catalogue.and_then(|catalogue| {
            catalogue
                .options()
                .iter()
                .find(|option| option.language_option_id() == language_option_id)
                .map(|option| option.role_support())
        }))
    }

    async fn publish(
        &self,
        catalogue: &ValidatedCatalogue,
    ) -> Result<CataloguePublicationResult, CatalogueRepositoryError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| CatalogueRepositoryError::Unavailable)?;

        sqlx::query("SELECT pg_catalog.pg_advisory_xact_lock($1)")
            .bind(CATALOGUE_PUBLICATION_ADVISORY_LOCK)
            .execute(&mut *transaction)
            .await
            .map_err(|_| CatalogueRepositoryError::Unavailable)?;

        let versions = load_all_version_rows(&mut transaction).await?;
        let active_count = versions
            .iter()
            .filter(|version| version.status == "active")
            .count();
        if active_count > 1 {
            return Err(CatalogueRepositoryError::CorruptStoredCatalogue);
        }
        if versions
            .iter()
            .any(|version| !matches!(version.status.as_str(), "draft" | "active" | "retired"))
        {
            return Err(CatalogueRepositoryError::CorruptStoredCatalogue);
        }
        if versions.iter().any(|version| {
            matches!(version.status.as_str(), "active" | "retired")
                && version.content_digest.len() != 32
        }) {
            return Err(CatalogueRepositoryError::CorruptStoredCatalogue);
        }

        let candidate_version = catalogue.catalogue_version().as_i64();
        let candidate_digest_value = catalogue.digest();
        let candidate_digest = candidate_digest_value.as_bytes();

        if let Some(existing) = versions
            .iter()
            .find(|version| version.catalogue_version == candidate_version)
        {
            if existing.content_digest.as_slice() != &candidate_digest[..] {
                return Err(CatalogueRepositoryError::DigestConflict);
            }
            if existing.status != "active" {
                return Err(match existing.status.as_str() {
                    "retired" => CatalogueRepositoryError::VersionConflict,
                    _ => CatalogueRepositoryError::PublicationConflict,
                });
            }

            let stored = load_catalogue(
                &mut transaction,
                StoredVersion {
                    catalogue_version: existing.catalogue_version,
                    status: existing.status.clone(),
                    content_digest: existing.content_digest.clone(),
                },
            )
            .await?;
            if stored != *catalogue {
                return Err(CatalogueRepositoryError::DigestConflict);
            }
            if versions.iter().any(|version| version.status == "draft") {
                return Err(CatalogueRepositoryError::PublicationConflict);
            }

            transaction
                .commit()
                .await
                .map_err(|_| CatalogueRepositoryError::Unavailable)?;
            return Ok(CataloguePublicationResult::AlreadyCurrent);
        }

        if versions.iter().any(|version| {
            version.catalogue_version != candidate_version
                && version.content_digest.as_slice() == candidate_digest
        }) {
            return Err(CatalogueRepositoryError::DigestConflict);
        }

        if versions.iter().any(|version| version.status == "draft") {
            return Err(CatalogueRepositoryError::PublicationConflict);
        }

        let highest_published = versions
            .iter()
            .filter(|version| matches!(version.status.as_str(), "active" | "retired"))
            .map(|version| version.catalogue_version)
            .max();
        if highest_published.is_some_and(|highest| candidate_version <= highest) {
            return Err(CatalogueRepositoryError::VersionConflict);
        }

        validate_stable_identity_evolution(&mut transaction, &versions, catalogue).await?;

        insert_draft(&mut transaction, catalogue).await?;
        insert_options(&mut transaction, catalogue).await?;

        let retired = sqlx::query(
            "UPDATE language_profile.language_catalogue_versions
                SET status = 'retired'
              WHERE status = 'active'",
        )
        .execute(&mut *transaction)
        .await
        .map_err(classify_publication_error)?
        .rows_affected();
        let expected_retired = u64::from(active_count == 1);
        if retired != expected_retired {
            return Err(CatalogueRepositoryError::PublicationConflict);
        }

        let activated = sqlx::query(
            "UPDATE language_profile.language_catalogue_versions
                SET status = 'active',
                    published_at = pg_catalog.clock_timestamp()
              WHERE catalogue_version = $1
                AND status = 'draft'",
        )
        .bind(candidate_version)
        .execute(&mut *transaction)
        .await
        .map_err(classify_publication_error)?
        .rows_affected();
        if activated != 1 {
            return Err(CatalogueRepositoryError::PublicationConflict);
        }

        let active = load_active(&mut transaction)
            .await?
            .ok_or(CatalogueRepositoryError::PublicationConflict)?;
        if active != *catalogue {
            return Err(CatalogueRepositoryError::PublicationConflict);
        }

        transaction
            .commit()
            .await
            .map_err(|_| CatalogueRepositoryError::Unavailable)?;
        Ok(CataloguePublicationResult::Published)
    }
}

async fn begin_consistent_read(
    connection: &mut PgConnection,
) -> Result<(), CatalogueRepositoryError> {
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(connection)
        .await
        .map_err(|_| CatalogueRepositoryError::Unavailable)?;
    Ok(())
}

async fn load_active(
    connection: &mut PgConnection,
) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
    let rows = sqlx::query(
        "SELECT catalogue_version, status, content_digest
           FROM language_profile.language_catalogue_versions
          WHERE status = 'active'
          ORDER BY catalogue_version
          LIMIT 2",
    )
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| CatalogueRepositoryError::Unavailable)?;

    match rows.as_slice() {
        [] => Ok(None),
        [row] => load_catalogue(connection, StoredVersion::from_row(row)?)
            .await
            .map(Some),
        _ => Err(CatalogueRepositoryError::CorruptStoredCatalogue),
    }
}

async fn load_version_row(
    connection: &mut PgConnection,
    catalogue_version: i64,
) -> Result<Option<StoredVersion>, CatalogueRepositoryError> {
    let row = sqlx::query(
        "SELECT catalogue_version, status, content_digest
           FROM language_profile.language_catalogue_versions
          WHERE catalogue_version = $1
            AND status IN ('active', 'retired')",
    )
    .bind(catalogue_version)
    .fetch_optional(connection)
    .await
    .map_err(|_| CatalogueRepositoryError::Unavailable)?;
    row.as_ref().map(StoredVersion::from_row).transpose()
}

async fn load_all_version_rows(
    connection: &mut PgConnection,
) -> Result<Vec<StoredVersion>, CatalogueRepositoryError> {
    let rows = sqlx::query(
        "SELECT catalogue_version, status, content_digest
           FROM language_profile.language_catalogue_versions
          ORDER BY catalogue_version",
    )
    .fetch_all(connection)
    .await
    .map_err(|_| CatalogueRepositoryError::Unavailable)?;
    rows.iter().map(StoredVersion::from_row).collect()
}

async fn load_catalogue(
    connection: &mut PgConnection,
    version: StoredVersion,
) -> Result<ValidatedCatalogue, CatalogueRepositoryError> {
    if !matches!(version.status.as_str(), "active" | "retired") {
        return Err(CatalogueRepositoryError::CorruptStoredCatalogue);
    }
    if version.content_digest.len() != 32 {
        return Err(CatalogueRepositoryError::CorruptStoredCatalogue);
    }

    let rows = sqlx::query(
        "SELECT language_option_id::pg_catalog.text AS language_option_id,
                language_subtag,
                script_subtag,
                region_subtag,
                bcp47_tag,
                direction,
                native_supported,
                learning_supported,
                target_supported,
                requires_script_selection,
                localized_name_key,
                autonym_nfc
           FROM language_profile.language_option_revisions
          WHERE catalogue_version = $1
          ORDER BY language_option_id",
    )
    .bind(version.catalogue_version)
    .fetch_all(connection)
    .await
    .map_err(|_| CatalogueRepositoryError::Unavailable)?;

    let options = rows
        .iter()
        .map(StoredOption::from_row)
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(StoredOption::into_domain_input)
        .collect();
    ValidatedCatalogue::try_from_input(CatalogueInput {
        schema_version: STORED_SCHEMA_VERSION,
        catalogue_version: u64::try_from(version.catalogue_version)
            .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)?,
        content_digest: hex::encode(version.content_digest),
        options,
    })
    .map_err(|_| CatalogueRepositoryError::CorruptStoredCatalogue)
}

async fn validate_stable_identity_evolution(
    connection: &mut PgConnection,
    versions: &[StoredVersion],
    candidate: &ValidatedCatalogue,
) -> Result<(), CatalogueRepositoryError> {
    let mut identity_by_id = HashMap::new();
    let mut id_by_identity = HashMap::new();

    for version in versions
        .iter()
        .filter(|version| matches!(version.status.as_str(), "active" | "retired"))
    {
        let stored = load_catalogue(
            connection,
            StoredVersion {
                catalogue_version: version.catalogue_version,
                status: version.status.clone(),
                content_digest: version.content_digest.clone(),
            },
        )
        .await?;
        for historical in stored.options() {
            register_identity_mapping(
                &mut identity_by_id,
                &mut id_by_identity,
                historical.language_option_id(),
                historical.identity(),
            )?;
        }
    }

    for proposed in candidate.options() {
        register_identity_mapping(
            &mut identity_by_id,
            &mut id_by_identity,
            proposed.language_option_id(),
            proposed.identity(),
        )?;
    }
    Ok(())
}

fn register_identity_mapping(
    identity_by_id: &mut HashMap<
        LanguageOptionId,
        crate::domain::catalogue::LanguageOptionIdentity,
    >,
    id_by_identity: &mut HashMap<
        crate::domain::catalogue::LanguageOptionIdentity,
        LanguageOptionId,
    >,
    id: LanguageOptionId,
    identity: crate::domain::catalogue::LanguageOptionIdentity,
) -> Result<(), CatalogueRepositoryError> {
    if identity_by_id
        .get(&id)
        .is_some_and(|stored| stored != &identity)
        || id_by_identity
            .get(&identity)
            .is_some_and(|stored| *stored != id)
    {
        return Err(CatalogueRepositoryError::StableIdentityConflict);
    }
    identity_by_id.entry(id).or_insert_with(|| identity.clone());
    id_by_identity.entry(identity).or_insert(id);
    Ok(())
}

async fn insert_draft(
    connection: &mut PgConnection,
    catalogue: &ValidatedCatalogue,
) -> Result<(), CatalogueRepositoryError> {
    let inserted = sqlx::query(
        "INSERT INTO language_profile.language_catalogue_versions (
             catalogue_version,
             status,
             published_at,
             content_digest
         ) VALUES ($1, 'draft', NULL, $2)",
    )
    .bind(catalogue.catalogue_version().as_i64())
    .bind(catalogue.digest().as_bytes().to_vec())
    .execute(connection)
    .await
    .map_err(classify_publication_error)?
    .rows_affected();
    if inserted != 1 {
        return Err(CatalogueRepositoryError::PublicationConflict);
    }
    Ok(())
}

async fn insert_options(
    connection: &mut PgConnection,
    catalogue: &ValidatedCatalogue,
) -> Result<(), CatalogueRepositoryError> {
    for option in catalogue.options() {
        let support = option.role_support();
        let inserted = sqlx::query(
            "INSERT INTO language_profile.language_option_revisions (
                 catalogue_version,
                 language_option_id,
                 language_subtag,
                 script_subtag,
                 region_subtag,
                 bcp47_tag,
                 direction,
                 native_supported,
                 learning_supported,
                 target_supported,
                 requires_script_selection,
                 localized_name_key,
                 autonym_nfc
             ) VALUES (
                 $1,
                 $2::pg_catalog.text::pg_catalog.uuid,
                 $3,
                 $4,
                 $5,
                 $6,
                 $7,
                 $8,
                 $9,
                 $10,
                 $11,
                 $12,
                 $13
             )",
        )
        .bind(catalogue.catalogue_version().as_i64())
        .bind(option.language_option_id().canonical())
        .bind(option.language_subtag().as_str())
        .bind(option.script_subtag().map(|value| value.as_str()))
        .bind(option.region_subtag().map(|value| value.as_str()))
        .bind(option.bcp47_tag().as_str())
        .bind(option.direction().as_str())
        .bind(support.native())
        .bind(support.learning())
        .bind(support.target())
        .bind(option.requires_script_selection())
        .bind(option.localized_name_key())
        .bind(option.autonym_nfc())
        .execute(&mut *connection)
        .await
        .map_err(classify_publication_error)?
        .rows_affected();
        if inserted != 1 {
            return Err(CatalogueRepositoryError::PublicationConflict);
        }
    }
    Ok(())
}

fn classify_publication_error(error: sqlx::Error) -> CatalogueRepositoryError {
    if error.as_database_error().is_some() {
        CatalogueRepositoryError::PublicationConflict
    } else {
        CatalogueRepositoryError::Unavailable
    }
}
