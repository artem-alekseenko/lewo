//! SQLx owner-scoped language-profile export adapter (FR-SEC-006, ADR-0002, ADR-0007).
//!
//! Lookup authority is solely [`ProductUserId`]. Profile-head and full-operation
//! [`AccountBindingId`] values are personal data in the contribution, never owner keys.
//! Tombstones have no binding column. Digest, HMAC, and key material are never queried.
//! Stored export-audit details reject binding keys and binding values.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde_json::Value;
use shared_kernel::{AccountBindingId, ProductUserId, ServerInstant};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};

use crate::application::authorize_profile_operation::{
    OnboardingSessionId, ProfileCorrelationId, ProfileOperationId, ScreenDocumentId,
};
use crate::application::compact_operations::OperationTombstoneContribution;
use crate::application::export_contribution::{
    ExportedFullProfileOperation, ExportedLanguageSet, ExportedProfileAuditRecord,
    ExportedProfileHead, LanguageProfileExportContribution, LanguageProfileExportRepository,
    LanguageProfileExportRepositoryError,
};
use crate::application::ports::profile_audit::{
    ProfileAuditCorrelationId, ProfileAuditDetail, ProfileAuditDetailValue, ProfileAuditLabel,
    ProfileAuditOperationId, ProfileAuditVersion,
};
use crate::application::read_language_profile::LanguageSetId;
use crate::domain::catalogue::{CatalogueVersion, LanguageOptionId};
use crate::domain::language_set::{LanguageSetVersion, MAX_TARGET_LANGUAGES};

const LOAD_PROFILE_HEAD_SQL: &str = "
SELECT product_user_id::pg_catalog.text AS product_user_id,
       account_binding_id::pg_catalog.text AS account_binding_id,
       active_language_set_id::pg_catalog.text AS active_language_set_id,
       active_version,
       (EXTRACT(EPOCH FROM updated_at) * 1000000)::bigint AS updated_at_micros
  FROM language_profile.language_profiles
 WHERE product_user_id = $1::uuid
 LIMIT 2";

const LOAD_LANGUAGE_SETS_SQL: &str = "
SELECT language_set_id::pg_catalog.text AS language_set_id,
       product_user_id::pg_catalog.text AS product_user_id,
       version,
       catalogue_version,
       normalization_rule_version,
       native_option_id::pg_catalog.text AS native_option_id,
       learning_option_id::pg_catalog.text AS learning_option_id,
       accepted_operation_id::pg_catalog.text AS accepted_operation_id,
       (EXTRACT(EPOCH FROM created_at) * 1000000)::bigint AS created_at_micros
  FROM language_profile.language_sets
 WHERE product_user_id = $1::uuid
 ORDER BY version ASC, language_set_id ASC";

const LOAD_LANGUAGE_SET_TARGETS_SQL: &str = "
SELECT s.language_set_id::pg_catalog.text AS language_set_id,
       t.target_option_id::pg_catalog.text AS target_option_id
  FROM language_profile.language_sets s
  JOIN language_profile.language_set_targets t
    ON t.language_set_id = s.language_set_id
 WHERE s.product_user_id = $1::uuid
 ORDER BY s.language_set_id ASC, t.target_option_id ASC";

const LOAD_FULL_OPERATIONS_SQL: &str = "
SELECT operation_id::pg_catalog.text AS operation_id,
       product_user_id::pg_catalog.text AS product_user_id,
       account_binding_id::pg_catalog.text AS account_binding_id,
       onboarding_session_id::pg_catalog.text AS onboarding_session_id,
       document_id::pg_catalog.text AS document_id,
       correlation_id::pg_catalog.text AS correlation_id,
       (EXTRACT(EPOCH FROM authorized_at) * 1000000)::bigint AS authorized_at_micros,
       (EXTRACT(EPOCH FROM expires_at) * 1000000)::bigint AS expires_at_micros,
       (EXTRACT(EPOCH FROM completed_at) * 1000000)::bigint AS completed_at_micros
  FROM language_profile.profile_operations
 WHERE product_user_id = $1::uuid
 ORDER BY authorized_at ASC, operation_id ASC";

const LOAD_TOMBSTONES_SQL: &str = "
SELECT operation_id::pg_catalog.text AS operation_id,
       product_user_id::pg_catalog.text AS product_user_id,
       (EXTRACT(EPOCH FROM expired_at) * 1000000)::bigint AS expired_at_micros
  FROM language_profile.operation_nonreuse_tombstones
 WHERE product_user_id = $1::uuid
 ORDER BY expired_at ASC, operation_id ASC";

const LOAD_AUDIT_RECORDS_SQL: &str = "
SELECT (EXTRACT(EPOCH FROM occurred_at) * 1000000)::bigint AS occurred_at_micros,
       category,
       outcome,
       reason,
       product_user_id::pg_catalog.text AS product_user_id,
       operation_id::pg_catalog.text AS operation_id,
       correlation_id::pg_catalog.text AS correlation_id,
       rule_version,
       details
  FROM language_profile.profile_audit_records
 WHERE product_user_id = $1::uuid
 ORDER BY occurred_at ASC, audit_id ASC";

/// PostgreSQL requires a comma between transaction modes (F001 / RV-CORE-001).
const SET_EXPORT_SNAPSHOT_SQL: &str = "SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY";

/// PostgreSQL implementation of the owner-scoped language-profile export port.
#[derive(Clone)]
pub(crate) struct SqlxLanguageProfileExportRepository {
    pool: PgPool,
}

impl SqlxLanguageProfileExportRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl LanguageProfileExportRepository for SqlxLanguageProfileExportRepository {
    async fn load_for_owner(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<LanguageProfileExportContribution, LanguageProfileExportRepositoryError> {
        let mut transaction = self.pool.begin().await.map_err(unavailable)?;
        sqlx::query(SET_EXPORT_SNAPSHOT_SQL)
            .execute(&mut *transaction)
            .await
            .map_err(unavailable)?;

        let contribution = load_contribution(&mut transaction, product_user_id).await?;

        transaction.commit().await.map_err(unavailable)?;
        Ok(contribution)
    }
}

async fn load_contribution(
    transaction: &mut Transaction<'_, Postgres>,
    product_user_id: ProductUserId,
) -> Result<LanguageProfileExportContribution, LanguageProfileExportRepositoryError> {
    let owner_key = uuid_text(product_user_id.as_bytes());
    let profile_head = load_profile_head(transaction, &owner_key, product_user_id).await?;
    let language_sets = load_language_sets(transaction, &owner_key, product_user_id).await?;
    let full_operations = load_full_operations(transaction, &owner_key, product_user_id).await?;
    let tombstones = load_tombstones(transaction, &owner_key, product_user_id).await?;
    let audit_records = load_audit_records(transaction, &owner_key, product_user_id).await?;
    Ok(LanguageProfileExportContribution::new(
        product_user_id,
        profile_head,
        language_sets,
        full_operations,
        tombstones,
        audit_records,
    ))
}

async fn load_profile_head(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Option<ExportedProfileHead>, LanguageProfileExportRepositoryError> {
    let rows = sqlx::query(LOAD_PROFILE_HEAD_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => Ok(Some(profile_head_from_row(row, expected_owner)?)),
        _ => Err(LanguageProfileExportRepositoryError::CorruptStoredState),
    }
}

async fn load_language_sets(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Vec<ExportedLanguageSet>, LanguageProfileExportRepositoryError> {
    let set_rows = sqlx::query(LOAD_LANGUAGE_SETS_SQL)
        .bind(owner_key)
        .fetch_all(&mut *connection)
        .await
        .map_err(unavailable)?;
    let target_rows = sqlx::query(LOAD_LANGUAGE_SET_TARGETS_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    let targets_by_set = group_targets(&target_rows)?;
    let mut language_sets = Vec::with_capacity(set_rows.len());
    for row in &set_rows {
        language_sets.push(language_set_from_row(row, expected_owner, &targets_by_set)?);
    }
    if targets_by_set.len() != language_sets.len() {
        return Err(LanguageProfileExportRepositoryError::CorruptStoredState);
    }
    Ok(language_sets)
}

async fn load_full_operations(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Vec<ExportedFullProfileOperation>, LanguageProfileExportRepositoryError> {
    let rows = sqlx::query(LOAD_FULL_OPERATIONS_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    let mut operations = Vec::with_capacity(rows.len());
    for row in &rows {
        operations.push(full_operation_from_row(row, expected_owner)?);
    }
    Ok(operations)
}

async fn load_tombstones(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Vec<OperationTombstoneContribution>, LanguageProfileExportRepositoryError> {
    let rows = sqlx::query(LOAD_TOMBSTONES_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    let mut tombstones = Vec::with_capacity(rows.len());
    for row in &rows {
        tombstones.push(tombstone_from_row(row, expected_owner)?);
    }
    Ok(tombstones)
}

async fn load_audit_records(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Vec<ExportedProfileAuditRecord>, LanguageProfileExportRepositoryError> {
    let rows = sqlx::query(LOAD_AUDIT_RECORDS_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    let mut records = Vec::with_capacity(rows.len());
    for row in &rows {
        records.push(audit_from_row(row, expected_owner)?);
    }
    Ok(records)
}

fn profile_head_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
) -> Result<ExportedProfileHead, LanguageProfileExportRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(LanguageProfileExportRepositoryError::CorruptStoredState);
    }

    let active_language_set_id = match column::<Option<String>>(row, "active_language_set_id")? {
        Some(value) => Some(LanguageSetId::from_bytes(parse_uuid(value)?)),
        None => None,
    };
    let active_version = parse_non_negative_u64(column(row, "active_version")?)?;
    match (active_language_set_id, active_version) {
        (None, 0) | (Some(_), 1..) => {}
        _ => return Err(LanguageProfileExportRepositoryError::CorruptStoredState),
    }

    Ok(ExportedProfileHead::new(
        product_user_id,
        parse_account_binding_id(column::<String>(row, "account_binding_id")?)?,
        active_language_set_id,
        active_version,
        ServerInstant::from_unix_micros(column(row, "updated_at_micros")?),
    ))
}

fn language_set_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
    targets_by_set: &BTreeMap<[u8; 16], Vec<LanguageOptionId>>,
) -> Result<ExportedLanguageSet, LanguageProfileExportRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(LanguageProfileExportRepositoryError::CorruptStoredState);
    }

    let language_set_id =
        LanguageSetId::from_bytes(parse_uuid(column::<String>(row, "language_set_id")?)?);
    let target_option_ids = targets_by_set
        .get(&language_set_id.as_bytes())
        .cloned()
        .ok_or(LanguageProfileExportRepositoryError::CorruptStoredState)?;
    if target_option_ids.is_empty() || target_option_ids.len() > MAX_TARGET_LANGUAGES {
        return Err(LanguageProfileExportRepositoryError::CorruptStoredState);
    }

    Ok(ExportedLanguageSet::new(
        product_user_id,
        language_set_id,
        LanguageSetVersion::new(parse_positive_u64(column(row, "version")?)?)
            .map_err(|_| LanguageProfileExportRepositoryError::CorruptStoredState)?,
        CatalogueVersion::new(parse_positive_u64(column(row, "catalogue_version")?)?)
            .map_err(|_| LanguageProfileExportRepositoryError::CorruptStoredState)?,
        column(row, "normalization_rule_version")?,
        parse_language_option_id(column(row, "native_option_id")?)?,
        parse_language_option_id(column(row, "learning_option_id")?)?,
        target_option_ids,
        ProfileOperationId::from_bytes(parse_uuid(column::<String>(
            row,
            "accepted_operation_id",
        )?)?),
        ServerInstant::from_unix_micros(column(row, "created_at_micros")?),
    ))
}

fn group_targets(
    rows: &[PgRow],
) -> Result<BTreeMap<[u8; 16], Vec<LanguageOptionId>>, LanguageProfileExportRepositoryError> {
    let mut targets_by_set = BTreeMap::<[u8; 16], Vec<LanguageOptionId>>::new();
    for row in rows {
        let language_set_id = parse_uuid(column::<String>(row, "language_set_id")?)?;
        let target = parse_language_option_id(column(row, "target_option_id")?)?;
        let targets = targets_by_set.entry(language_set_id).or_default();
        if targets.contains(&target) {
            return Err(LanguageProfileExportRepositoryError::CorruptStoredState);
        }
        targets.push(target);
        if targets.len() > MAX_TARGET_LANGUAGES {
            return Err(LanguageProfileExportRepositoryError::CorruptStoredState);
        }
    }
    Ok(targets_by_set)
}

fn full_operation_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
) -> Result<ExportedFullProfileOperation, LanguageProfileExportRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(LanguageProfileExportRepositoryError::CorruptStoredState);
    }

    let completed_at =
        column::<Option<i64>>(row, "completed_at_micros")?.map(ServerInstant::from_unix_micros);

    Ok(ExportedFullProfileOperation::new(
        product_user_id,
        ProfileOperationId::from_bytes(parse_uuid(column::<String>(row, "operation_id")?)?),
        parse_account_binding_id(column::<String>(row, "account_binding_id")?)?,
        OnboardingSessionId::from_bytes(parse_uuid(column::<String>(
            row,
            "onboarding_session_id",
        )?)?),
        ScreenDocumentId::from_bytes(parse_uuid(column::<String>(row, "document_id")?)?),
        ProfileCorrelationId::from_bytes(parse_uuid(column::<String>(row, "correlation_id")?)?),
        ServerInstant::from_unix_micros(column(row, "authorized_at_micros")?),
        ServerInstant::from_unix_micros(column(row, "expires_at_micros")?),
        completed_at,
    ))
}

fn tombstone_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
) -> Result<OperationTombstoneContribution, LanguageProfileExportRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(LanguageProfileExportRepositoryError::CorruptStoredState);
    }

    Ok(OperationTombstoneContribution::new(
        product_user_id,
        ProfileOperationId::from_bytes(parse_uuid(column::<String>(row, "operation_id")?)?),
        ServerInstant::from_unix_micros(column(row, "expired_at_micros")?),
    ))
}

fn audit_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
) -> Result<ExportedProfileAuditRecord, LanguageProfileExportRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(LanguageProfileExportRepositoryError::CorruptStoredState);
    }

    let operation_id = match column::<Option<String>>(row, "operation_id")? {
        Some(value) => Some(ProfileAuditOperationId::from_bytes(parse_uuid(value)?)),
        None => None,
    };
    let correlation_id = match column::<Option<String>>(row, "correlation_id")? {
        Some(value) => Some(ProfileAuditCorrelationId::from_bytes(parse_uuid(value)?)),
        None => None,
    };

    Ok(ExportedProfileAuditRecord::new(
        product_user_id,
        ServerInstant::from_unix_micros(column(row, "occurred_at_micros")?),
        parse_audit_label(column(row, "category")?)?,
        parse_audit_label(column(row, "outcome")?)?,
        parse_audit_label(column(row, "reason")?)?,
        operation_id,
        correlation_id,
        ProfileAuditVersion::new(column(row, "rule_version")?)
            .map_err(|_| LanguageProfileExportRepositoryError::CorruptStoredState)?,
        parse_audit_details(column(row, "details")?)?,
    ))
}

fn parse_audit_details(
    value: Value,
) -> Result<Vec<ProfileAuditDetail>, LanguageProfileExportRepositoryError> {
    let object = match value {
        Value::Object(map) => map,
        _ => return Err(LanguageProfileExportRepositoryError::CorruptStoredState),
    };
    if object.len() > 16 {
        return Err(LanguageProfileExportRepositoryError::CorruptStoredState);
    }

    let mut details = Vec::with_capacity(object.len());
    for (key, raw) in object {
        if key_names_binding(&key) {
            return Err(LanguageProfileExportRepositoryError::CorruptStoredState);
        }
        let text = raw
            .as_str()
            .ok_or(LanguageProfileExportRepositoryError::CorruptStoredState)?;
        if value_contains_account_binding(text) {
            return Err(LanguageProfileExportRepositoryError::CorruptStoredState);
        }
        let bounded = ProfileAuditDetailValue::new(text.to_owned())
            .map_err(|_| LanguageProfileExportRepositoryError::CorruptStoredState)?;
        details.push(match key.as_str() {
            "operation_state" => ProfileAuditDetail::OperationState(bounded),
            "mutation_result" => ProfileAuditDetail::MutationResult(bounded),
            "error_code" => ProfileAuditDetail::ErrorCode(bounded),
            "observed_version" => ProfileAuditDetail::ObservedVersion(bounded),
            "current_version" => ProfileAuditDetail::CurrentVersion(bounded),
            "resulting_version" => ProfileAuditDetail::ResultingVersion(bounded),
            "catalogue_version" => ProfileAuditDetail::CatalogueVersion(bounded),
            "normalization_rule_version" => ProfileAuditDetail::NormalizationRuleVersion(bounded),
            "retention_action" => ProfileAuditDetail::RetentionAction(bounded),
            _ => return Err(LanguageProfileExportRepositoryError::CorruptStoredState),
        });
    }
    Ok(details)
}

fn key_names_binding(key: &str) -> bool {
    let normalized = key.to_ascii_lowercase();
    normalized.contains("account_binding") || normalized == "binding"
}

/// Fail closed when a stored audit-detail value is a canonical [`AccountBindingId`]
/// or embeds one (ADR-0007: binding MUST NOT appear as an audit detail).
fn value_contains_account_binding(text: &str) -> bool {
    if AccountBindingId::try_from_canonical_uuid_text(text).is_ok() {
        return true;
    }
    let bytes = text.as_bytes();
    if bytes.len() < 36 {
        return false;
    }
    for start in 0..=bytes.len() - 36 {
        let Ok(candidate) = std::str::from_utf8(&bytes[start..start + 36]) else {
            continue;
        };
        if AccountBindingId::try_from_canonical_uuid_text(candidate).is_ok() {
            return true;
        }
    }
    false
}

fn parse_audit_label(
    value: String,
) -> Result<ProfileAuditLabel, LanguageProfileExportRepositoryError> {
    ProfileAuditLabel::new(value)
        .map_err(|_| LanguageProfileExportRepositoryError::CorruptStoredState)
}

fn parse_product_user_id(
    value: String,
) -> Result<ProductUserId, LanguageProfileExportRepositoryError> {
    Ok(ProductUserId::from_bytes(parse_uuid(value)?))
}

fn parse_account_binding_id(
    value: String,
) -> Result<AccountBindingId, LanguageProfileExportRepositoryError> {
    AccountBindingId::try_from_canonical_uuid_text(&value)
        .map_err(|_| LanguageProfileExportRepositoryError::CorruptStoredState)
}

fn parse_language_option_id(
    value: String,
) -> Result<LanguageOptionId, LanguageProfileExportRepositoryError> {
    LanguageOptionId::parse(&value)
        .map_err(|_| LanguageProfileExportRepositoryError::CorruptStoredState)
}

fn parse_uuid(value: String) -> Result<[u8; 16], LanguageProfileExportRepositoryError> {
    parse_uuid_text(&value).ok_or(LanguageProfileExportRepositoryError::CorruptStoredState)
}

fn parse_positive_u64(value: i64) -> Result<u64, LanguageProfileExportRepositoryError> {
    let parsed = u64::try_from(value)
        .map_err(|_| LanguageProfileExportRepositoryError::CorruptStoredState)?;
    if parsed == 0 {
        return Err(LanguageProfileExportRepositoryError::CorruptStoredState);
    }
    Ok(parsed)
}

fn parse_non_negative_u64(value: i64) -> Result<u64, LanguageProfileExportRepositoryError> {
    u64::try_from(value).map_err(|_| LanguageProfileExportRepositoryError::CorruptStoredState)
}

fn column<'r, T>(row: &'r PgRow, name: &str) -> Result<T, LanguageProfileExportRepositoryError>
where
    T: sqlx::Decode<'r, Postgres> + sqlx::Type<Postgres>,
{
    row.try_get(name)
        .map_err(|_| LanguageProfileExportRepositoryError::CorruptStoredState)
}

fn unavailable(_: sqlx::Error) -> LanguageProfileExportRepositoryError {
    LanguageProfileExportRepositoryError::Unavailable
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn owner_lookup_sql() -> [&'static str; 6] {
        [
            LOAD_PROFILE_HEAD_SQL,
            LOAD_LANGUAGE_SETS_SQL,
            LOAD_LANGUAGE_SET_TARGETS_SQL,
            LOAD_FULL_OPERATIONS_SQL,
            LOAD_TOMBSTONES_SQL,
            LOAD_AUDIT_RECORDS_SQL,
        ]
    }

    fn sql_bundle() -> String {
        owner_lookup_sql().concat()
    }

    #[test]
    fn repository_implements_the_owner_scoped_export_port() {
        fn assert_port<T: LanguageProfileExportRepository>() {}
        assert_port::<SqlxLanguageProfileExportRepository>();
    }

    #[test]
    fn export_snapshot_sets_repeatable_read_read_only_with_required_comma() {
        assert_eq!(
            SET_EXPORT_SNAPSHOT_SQL,
            "SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY"
        );
        assert!(
            SET_EXPORT_SNAPSHOT_SQL.contains("REPEATABLE READ, READ ONLY"),
            "PostgreSQL requires a comma between ISOLATION LEVEL and READ ONLY"
        );
    }

    #[test]
    fn owner_lookup_sql_uses_only_product_user_id() {
        for sql in owner_lookup_sql() {
            assert!(
                sql.contains("product_user_id = $1::uuid"),
                "owner lookup must bind ProductUserId only: {sql}"
            );
            assert!(
                !sql.contains("account_binding_id ="),
                "binding must not be an owner lookup predicate: {sql}"
            );
            assert!(!sql.contains("WHERE account_binding"));
            assert!(!sql.contains("AND account_binding"));
        }
    }

    #[test]
    fn head_and_full_operation_sql_read_copied_binding_as_personal_data() {
        assert!(LOAD_PROFILE_HEAD_SQL.contains("account_binding_id::pg_catalog.text"));
        assert!(LOAD_FULL_OPERATIONS_SQL.contains("account_binding_id::pg_catalog.text"));
        assert!(LOAD_PROFILE_HEAD_SQL.contains("WHERE product_user_id = $1::uuid"));
        assert!(LOAD_FULL_OPERATIONS_SQL.contains("WHERE product_user_id = $1::uuid"));
    }

    #[test]
    fn tombstone_sql_excludes_binding_fields() {
        assert!(!LOAD_TOMBSTONES_SQL.contains("account_binding"));
        assert!(!LOAD_TOMBSTONES_SQL.contains("binding"));
        assert!(LOAD_TOMBSTONES_SQL.contains("operation_nonreuse_tombstones"));
        assert!(LOAD_TOMBSTONES_SQL.contains("product_user_id = $1::uuid"));
    }

    #[test]
    fn export_sql_excludes_digest_hmac_keys_and_secrets() {
        let sql = sql_bundle();
        for forbidden in [
            "canonical_payload_hmac",
            "payload_hmac_key_id",
            "hash_rule_version",
            "digest",
            "hmac",
            "secret",
            "bearer",
            "token",
            "password",
        ] {
            assert!(
                !sql.to_ascii_lowercase().contains(forbidden),
                "export SQL must not read {forbidden}"
            );
        }
    }

    #[test]
    fn parse_audit_details_accepts_allowlisted_keys_only() {
        let details = parse_audit_details(json!({
            "mutation_result": "changed",
            "retention_action": "export"
        }))
        .expect("allowlisted details");
        assert_eq!(details.len(), 2);
        let mutation = details
            .iter()
            .find(|detail| detail.key() == "mutation_result")
            .expect("mutation_result");
        let retention = details
            .iter()
            .find(|detail| detail.key() == "retention_action")
            .expect("retention_action");
        assert_eq!(mutation.value().as_str(), "changed");
        assert_eq!(retention.value().as_str(), "export");
    }

    #[test]
    fn parse_audit_details_rejects_binding_and_unknown_keys() {
        for payload in [
            json!({"account_binding_id": "11111111-1111-4111-8111-111111111111"}),
            json!({"account_binding": "leaked"}),
            json!({"binding": "leaked"}),
            json!({"subject": "leaked-subject"}),
            json!({"token": "secret-token"}),
            json!({"digest": "00"}),
            json!({"unknown_key": "value"}),
            json!(["not-an-object"]),
            json!("string"),
        ] {
            assert_eq!(
                parse_audit_details(payload),
                Err(LanguageProfileExportRepositoryError::CorruptStoredState)
            );
        }
    }

    #[test]
    fn parse_audit_details_rejects_allowlisted_key_carrying_binding_value() {
        let leaked_binding = AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(0x21))
            .expect("synthetic UUIDv4 binding")
            .to_canonical_uuid_text();
        for payload in [
            json!({"mutation_result": leaked_binding.clone()}),
            json!({"error_code": leaked_binding.clone()}),
            json!({"retention_action": format!("export-{leaked_binding}")}),
            json!({"observed_version": format!("{leaked_binding}-tail")}),
        ] {
            assert_eq!(
                parse_audit_details(payload),
                Err(LanguageProfileExportRepositoryError::CorruptStoredState)
            );
        }
        assert!(!value_contains_account_binding("changed"));
        assert!(!value_contains_account_binding("export"));
        assert!(value_contains_account_binding(&leaked_binding));
    }

    #[test]
    fn unavailable_mapper_is_credential_safe_and_omits_binding() {
        assert_eq!(
            unavailable(sqlx::Error::Protocol(
                "postgres://user:secret@host/db account_binding_id=11111111-1111-4111-8111-111111111111"
                    .into()
            )),
            LanguageProfileExportRepositoryError::Unavailable
        );
        let rendered = LanguageProfileExportRepositoryError::Unavailable.to_string();
        assert!(!rendered.contains("secret"));
        assert!(!rendered.contains("postgres://"));
        assert!(!rendered.contains("account_binding"));
        assert!(!rendered.contains("11111111"));
    }

    #[test]
    fn empty_owner_contribution_is_non_enumerating_success() {
        let owner = ProductUserId::from_bytes(uuid_bytes(0x0a));
        let contribution = LanguageProfileExportContribution::new(
            owner,
            None,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        assert_eq!(contribution.product_user_id(), owner);
        assert!(contribution.profile_head().is_none());
        assert!(contribution.language_sets().is_empty());
        assert!(contribution.full_operations().is_empty());
        assert!(contribution.tombstones().is_empty());
        assert!(contribution.audit_records().is_empty());
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }
}
