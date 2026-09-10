//! SQLx owner-scoped identity export adapter (FR-SEC-006, ADR-0002).
//!
//! Lookup authority is solely [`ProductUserId`]. Authentication secrets, trust material,
//! digest keys, and deleted-identity tombstones are never queried. Issuer/subject are
//! returned only as the owner's own mapping identity and are never used as lookup keys.

use async_trait::async_trait;
use serde_json::Value;
use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};

use crate::application::export_contribution::{
    ExportedAccountPolicy, ExportedIdentityAuditRecord, ExportedIdentityMapping,
    IdentityExportContribution, IdentityExportRepository, IdentityExportRepositoryError,
    IdentityMappingId,
};
use crate::application::ports::identity_audit::{
    IdentityAuditCorrelationId, IdentityAuditDetail, IdentityAuditDetailValue, IdentityAuditLabel,
    IdentityAuditVersion,
};
use crate::application::ports::mapping_repository::MappingRuleVersion;
use crate::application::ports::provision_policy_principal::{
    AdultEligibilityDecision, AdultPolicyEvidence, PolicyLifecycle, ProductAccessDecision,
    RequiredConsentDecision,
};
use crate::domain::external_identity::ExternalIdentity;

use super::{parse_uuid_text, uuid_text};

const LOAD_PRODUCT_USER_SQL: &str = "
SELECT product_user_id::pg_catalog.text AS product_user_id,
       (EXTRACT(EPOCH FROM created_at) * 1000000)::bigint AS created_at_micros
  FROM identity_access.product_users
 WHERE product_user_id = $1::uuid
 LIMIT 2";

const LOAD_MAPPINGS_SQL: &str = "
SELECT m.mapping_id::pg_catalog.text AS mapping_id,
       m.product_user_id::pg_catalog.text AS product_user_id,
       (EXTRACT(EPOCH FROM m.created_at) * 1000000)::bigint AS created_at_micros,
       m.mapping_rule_version,
       p.issuer,
       p.subject,
       p.source_version,
       s.lifecycle_status,
       s.product_access,
       s.required_consent,
       s.adult_experiment_eligibility,
       s.adult_evidence_kind,
       s.adult_evidence_version,
       s.policy_version,
       (EXTRACT(EPOCH FROM s.decided_at) * 1000000)::bigint AS decided_at_micros,
       (EXTRACT(EPOCH FROM s.valid_until) * 1000000)::bigint AS valid_until_micros
  FROM identity_access.external_identity_mappings m
  LEFT JOIN identity_access.policy_principals p
         ON p.policy_principal_id = m.policy_principal_id
  LEFT JOIN identity_access.account_policy_states s
         ON s.policy_principal_id = m.policy_principal_id
 WHERE m.product_user_id = $1::uuid
 ORDER BY m.created_at ASC, m.mapping_id ASC";

const LOAD_AUDIT_RECORDS_SQL: &str = "
SELECT (EXTRACT(EPOCH FROM occurred_at) * 1000000)::bigint AS occurred_at_micros,
       category,
       outcome,
       reason,
       product_user_id::pg_catalog.text AS product_user_id,
       correlation_id::pg_catalog.text AS correlation_id,
       actor_kind,
       rule_version,
       details
  FROM identity_access.identity_audit_records
 WHERE product_user_id = $1::uuid
 ORDER BY occurred_at ASC, audit_id ASC";

/// PostgreSQL implementation of the owner-scoped identity export port.
#[derive(Clone)]
pub struct SqlxIdentityExportRepository {
    pool: PgPool,
}

impl SqlxIdentityExportRepository {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl IdentityExportRepository for SqlxIdentityExportRepository {
    async fn load_for_owner(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<IdentityExportContribution, IdentityExportRepositoryError> {
        let mut transaction = self.pool.begin().await.map_err(unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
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
) -> Result<IdentityExportContribution, IdentityExportRepositoryError> {
    let owner_key = uuid_text(product_user_id.as_bytes());
    let created_at = load_product_user(transaction, &owner_key).await?;
    let mappings = load_mappings(transaction, &owner_key, product_user_id).await?;
    let audit_records = load_audit_records(transaction, &owner_key, product_user_id).await?;
    assemble_contribution(product_user_id, created_at, mappings, audit_records)
}

fn assemble_contribution(
    product_user_id: ProductUserId,
    created_at: Option<ServerInstant>,
    mappings: Vec<ExportedIdentityMapping>,
    audit_records: Vec<ExportedIdentityAuditRecord>,
) -> Result<IdentityExportContribution, IdentityExportRepositoryError> {
    // Absent product-user is the non-enumerating unknown-owner case only when both
    // owner-linked mapping and audit sets are empty. Dangling rows (including
    // audit-only identifiers, which the schema allows without an FK) are corrupt.
    if created_at.is_none() && (!mappings.is_empty() || !audit_records.is_empty()) {
        return Err(IdentityExportRepositoryError::CorruptStoredState);
    }

    Ok(IdentityExportContribution::new(
        product_user_id,
        created_at,
        mappings,
        audit_records,
    ))
}

async fn load_product_user(
    connection: &mut PgConnection,
    owner_key: &str,
) -> Result<Option<ServerInstant>, IdentityExportRepositoryError> {
    let rows = sqlx::query(LOAD_PRODUCT_USER_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => Ok(Some(ServerInstant::from_unix_micros(column(
            row,
            "created_at_micros",
        )?))),
        _ => Err(IdentityExportRepositoryError::CorruptStoredState),
    }
}

async fn load_mappings(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Vec<ExportedIdentityMapping>, IdentityExportRepositoryError> {
    let rows = sqlx::query(LOAD_MAPPINGS_SQL)
        .bind(owner_key)
        .fetch_all(connection)
        .await
        .map_err(unavailable)?;
    let mut mappings = Vec::with_capacity(rows.len());
    for row in &rows {
        mappings.push(mapping_from_row(row, expected_owner)?);
    }
    Ok(mappings)
}

async fn load_audit_records(
    connection: &mut PgConnection,
    owner_key: &str,
    expected_owner: ProductUserId,
) -> Result<Vec<ExportedIdentityAuditRecord>, IdentityExportRepositoryError> {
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

fn mapping_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
) -> Result<ExportedIdentityMapping, IdentityExportRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(IdentityExportRepositoryError::CorruptStoredState);
    }

    let issuer: Option<String> = column(row, "issuer")?;
    let subject: Option<String> = column(row, "subject")?;
    let source_version: Option<String> = column(row, "source_version")?;
    let lifecycle: Option<String> = column(row, "lifecycle_status")?;
    let product_access: Option<String> = column(row, "product_access")?;
    let required_consent: Option<String> = column(row, "required_consent")?;
    let adult_eligibility: Option<String> = column(row, "adult_experiment_eligibility")?;
    let policy_version: Option<String> = column(row, "policy_version")?;
    let decided_at: Option<i64> = column(row, "decided_at_micros")?;
    let valid_until: Option<i64> = column(row, "valid_until_micros")?;

    let (
        issuer,
        subject,
        source_version,
        lifecycle,
        product_access,
        required_consent,
        adult_eligibility,
        policy_version,
        decided_at,
        valid_until,
    ) = match (
        issuer,
        subject,
        source_version,
        lifecycle,
        product_access,
        required_consent,
        adult_eligibility,
        policy_version,
        decided_at,
        valid_until,
    ) {
        (
            Some(issuer),
            Some(subject),
            Some(source_version),
            Some(lifecycle),
            Some(product_access),
            Some(required_consent),
            Some(adult_eligibility),
            Some(policy_version),
            Some(decided_at),
            Some(valid_until),
        ) => (
            issuer,
            subject,
            source_version,
            lifecycle,
            product_access,
            required_consent,
            adult_eligibility,
            policy_version,
            decided_at,
            valid_until,
        ),
        _ => return Err(IdentityExportRepositoryError::CorruptStoredState),
    };

    let adult_kind: Option<String> = column(row, "adult_evidence_kind")?;
    let adult_version: Option<String> = column(row, "adult_evidence_version")?;
    let adult_evidence = match (adult_kind, adult_version) {
        (Some(kind), Some(version)) => Some(AdultPolicyEvidence { kind, version }),
        (None, None) => None,
        _ => return Err(IdentityExportRepositoryError::CorruptStoredState),
    };

    let external_identity = ExternalIdentity::from_verified(issuer, subject)
        .map_err(|_| IdentityExportRepositoryError::CorruptStoredState)?;
    let mapping_rule_version = MappingRuleVersion::new(column(row, "mapping_rule_version")?)
        .map_err(|_| IdentityExportRepositoryError::CorruptStoredState)?;

    Ok(ExportedIdentityMapping::new(
        product_user_id,
        IdentityMappingId::from_bytes(parse_uuid(column::<String>(row, "mapping_id")?)?),
        ServerInstant::from_unix_micros(column(row, "created_at_micros")?),
        mapping_rule_version,
        external_identity,
        ExportedAccountPolicy::new(
            parse_lifecycle(&lifecycle)?,
            parse_product_access(&product_access)?,
            parse_required_consent(&required_consent)?,
            parse_adult_eligibility(&adult_eligibility)?,
            adult_evidence,
            source_version,
            policy_version,
            ServerInstant::from_unix_micros(decided_at),
            ServerInstant::from_unix_micros(valid_until),
        ),
    ))
}

fn audit_from_row(
    row: &PgRow,
    expected_owner: ProductUserId,
) -> Result<ExportedIdentityAuditRecord, IdentityExportRepositoryError> {
    let product_user_id = parse_product_user_id(column::<String>(row, "product_user_id")?)?;
    if product_user_id != expected_owner {
        return Err(IdentityExportRepositoryError::CorruptStoredState);
    }

    let correlation_id = match column::<Option<String>>(row, "correlation_id")? {
        Some(value) => Some(IdentityAuditCorrelationId(parse_uuid(value)?)),
        None => None,
    };

    Ok(ExportedIdentityAuditRecord::new(
        product_user_id,
        ServerInstant::from_unix_micros(column(row, "occurred_at_micros")?),
        parse_audit_label(column(row, "category")?)?,
        parse_audit_label(column(row, "outcome")?)?,
        parse_audit_label(column(row, "reason")?)?,
        correlation_id,
        parse_audit_label(column(row, "actor_kind")?)?,
        IdentityAuditVersion::new(column(row, "rule_version")?)
            .map_err(|_| IdentityExportRepositoryError::CorruptStoredState)?,
        parse_audit_details(column(row, "details")?)?,
    ))
}

fn parse_audit_details(
    value: Value,
) -> Result<Vec<IdentityAuditDetail>, IdentityExportRepositoryError> {
    let object = match value {
        Value::Object(map) => map,
        _ => return Err(IdentityExportRepositoryError::CorruptStoredState),
    };
    if object.len() > 16 {
        return Err(IdentityExportRepositoryError::CorruptStoredState);
    }

    let mut details = Vec::with_capacity(object.len());
    for (key, raw) in object {
        let text = raw
            .as_str()
            .ok_or(IdentityExportRepositoryError::CorruptStoredState)?;
        let bounded = IdentityAuditDetailValue::new(text.to_owned())
            .map_err(|_| IdentityExportRepositoryError::CorruptStoredState)?;
        details.push(match key.as_str() {
            "source_version" => IdentityAuditDetail::SourceVersion(bounded),
            "policy_version" => IdentityAuditDetail::PolicyVersion(bounded),
            "lifecycle" => IdentityAuditDetail::Lifecycle(bounded),
            "product_access" => IdentityAuditDetail::ProductAccess(bounded),
            "required_consent" => IdentityAuditDetail::RequiredConsent(bounded),
            "adult_eligibility" => IdentityAuditDetail::AdultEligibility(bounded),
            "mapping_rule_version" => IdentityAuditDetail::MappingRuleVersion(bounded),
            _ => return Err(IdentityExportRepositoryError::CorruptStoredState),
        });
    }
    Ok(details)
}

fn parse_audit_label(value: String) -> Result<IdentityAuditLabel, IdentityExportRepositoryError> {
    IdentityAuditLabel::new(value).map_err(|_| IdentityExportRepositoryError::CorruptStoredState)
}

fn parse_lifecycle(value: &str) -> Result<PolicyLifecycle, IdentityExportRepositoryError> {
    for candidate in [
        PolicyLifecycle::Active,
        PolicyLifecycle::Disabled,
        PolicyLifecycle::DeletionPending,
        PolicyLifecycle::Deleted,
    ] {
        if candidate.as_str() == value {
            return Ok(candidate);
        }
    }
    Err(IdentityExportRepositoryError::CorruptStoredState)
}

fn parse_product_access(
    value: &str,
) -> Result<ProductAccessDecision, IdentityExportRepositoryError> {
    for candidate in [
        ProductAccessDecision::Allowed,
        ProductAccessDecision::Denied,
        ProductAccessDecision::Unknown,
        ProductAccessDecision::Unavailable,
    ] {
        if candidate.as_str() == value {
            return Ok(candidate);
        }
    }
    Err(IdentityExportRepositoryError::CorruptStoredState)
}

fn parse_required_consent(
    value: &str,
) -> Result<RequiredConsentDecision, IdentityExportRepositoryError> {
    for candidate in [
        RequiredConsentDecision::Satisfied,
        RequiredConsentDecision::Unsatisfied,
        RequiredConsentDecision::Unknown,
        RequiredConsentDecision::Unavailable,
    ] {
        if candidate.as_str() == value {
            return Ok(candidate);
        }
    }
    Err(IdentityExportRepositoryError::CorruptStoredState)
}

fn parse_adult_eligibility(
    value: &str,
) -> Result<AdultEligibilityDecision, IdentityExportRepositoryError> {
    for candidate in [
        AdultEligibilityDecision::Confirmed,
        AdultEligibilityDecision::Ineligible,
        AdultEligibilityDecision::Unknown,
        AdultEligibilityDecision::Unavailable,
    ] {
        if candidate.as_str() == value {
            return Ok(candidate);
        }
    }
    Err(IdentityExportRepositoryError::CorruptStoredState)
}

fn parse_product_user_id(value: String) -> Result<ProductUserId, IdentityExportRepositoryError> {
    Ok(ProductUserId::from_bytes(parse_uuid(value)?))
}

fn parse_uuid(value: String) -> Result<[u8; 16], IdentityExportRepositoryError> {
    parse_uuid_text(&value).ok_or(IdentityExportRepositoryError::CorruptStoredState)
}

fn column<'r, T>(row: &'r PgRow, name: &str) -> Result<T, IdentityExportRepositoryError>
where
    T: sqlx::Decode<'r, Postgres> + sqlx::Type<Postgres>,
{
    row.try_get(name)
        .map_err(|_| IdentityExportRepositoryError::CorruptStoredState)
}

fn unavailable(_: sqlx::Error) -> IdentityExportRepositoryError {
    IdentityExportRepositoryError::Unavailable
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sql_bundle() -> String {
        format!("{LOAD_PRODUCT_USER_SQL}{LOAD_MAPPINGS_SQL}{LOAD_AUDIT_RECORDS_SQL}")
    }

    #[test]
    fn owner_lookup_sql_uses_only_product_user_id() {
        for sql in [
            LOAD_PRODUCT_USER_SQL,
            LOAD_MAPPINGS_SQL,
            LOAD_AUDIT_RECORDS_SQL,
        ] {
            assert!(
                sql.contains("product_user_id = $1::uuid"),
                "owner lookup must bind ProductUserId only"
            );
            assert!(!sql.contains("account_binding"));
        }
        assert!(!LOAD_PRODUCT_USER_SQL.contains("issuer"));
        assert!(!LOAD_PRODUCT_USER_SQL.contains("subject"));
        assert!(!LOAD_AUDIT_RECORDS_SQL.contains("issuer"));
        assert!(!LOAD_AUDIT_RECORDS_SQL.contains("subject"));
    }

    #[test]
    fn owner_lookup_sql_excludes_secrets_trust_material_and_tombstones() {
        let sql = sql_bundle();
        for forbidden in [
            "deleted_identity_tombstones",
            "identity_digest",
            "digest_key_id",
            "bearer",
            "token",
            "secret",
            "password",
            "certificate",
        ] {
            assert!(
                !sql.contains(forbidden),
                "export SQL must not read {forbidden}"
            );
        }
    }

    #[test]
    fn mapping_sql_reads_owner_mapping_metadata_without_using_it_as_lookup() {
        assert!(LOAD_MAPPINGS_SQL.contains("p.issuer"));
        assert!(LOAD_MAPPINGS_SQL.contains("p.subject"));
        assert!(LOAD_MAPPINGS_SQL.contains("WHERE m.product_user_id = $1::uuid"));
        assert!(!LOAD_MAPPINGS_SQL.contains("WHERE p.issuer"));
        assert!(!LOAD_MAPPINGS_SQL.contains("WHERE p.subject"));
        assert!(!LOAD_MAPPINGS_SQL.contains("WHERE issuer"));
        assert!(!LOAD_MAPPINGS_SQL.contains("AND subject"));
    }

    #[test]
    fn parse_audit_details_accepts_allowlisted_keys_only() {
        let details = parse_audit_details(json!({
            "source_version": "source-v1",
            "mapping_rule_version": "mapping-v1"
        }))
        .expect("allowlisted details");
        assert_eq!(details.len(), 2);
        let source = details
            .iter()
            .find(|detail| detail.key() == "source_version")
            .expect("source_version");
        let mapping = details
            .iter()
            .find(|detail| detail.key() == "mapping_rule_version")
            .expect("mapping_rule_version");
        assert_eq!(source.value().as_str(), "source-v1");
        assert_eq!(mapping.value().as_str(), "mapping-v1");
    }

    #[test]
    fn parse_audit_details_rejects_subject_token_and_unknown_keys() {
        for payload in [
            json!({"subject": "leaked-subject"}),
            json!({"issuer": "https://issuer.example"}),
            json!({"token": "secret-token"}),
            json!({"digest": "00"}),
            json!({"unknown_key": "value"}),
            json!(["not-an-object"]),
            json!("string"),
        ] {
            assert_eq!(
                parse_audit_details(payload),
                Err(IdentityExportRepositoryError::CorruptStoredState)
            );
        }
    }

    #[test]
    fn policy_parsers_fail_closed_on_unknown_stored_values() {
        assert_eq!(
            parse_lifecycle("reactivated"),
            Err(IdentityExportRepositoryError::CorruptStoredState)
        );
        assert_eq!(
            parse_product_access("permit"),
            Err(IdentityExportRepositoryError::CorruptStoredState)
        );
        assert_eq!(
            parse_required_consent("granted"),
            Err(IdentityExportRepositoryError::CorruptStoredState)
        );
        assert_eq!(
            parse_adult_eligibility("yes"),
            Err(IdentityExportRepositoryError::CorruptStoredState)
        );
        assert_eq!(parse_lifecycle("active"), Ok(PolicyLifecycle::Active));
        assert_eq!(
            parse_product_access("allowed"),
            Ok(ProductAccessDecision::Allowed)
        );
        assert_eq!(
            parse_required_consent("satisfied"),
            Ok(RequiredConsentDecision::Satisfied)
        );
        assert_eq!(
            parse_adult_eligibility("confirmed"),
            Ok(AdultEligibilityDecision::Confirmed)
        );
    }

    #[test]
    fn unavailable_mapper_is_credential_safe() {
        assert_eq!(
            unavailable(sqlx::Error::Protocol(
                "postgres://user:secret@host/db".into()
            )),
            IdentityExportRepositoryError::Unavailable
        );
        let rendered = IdentityExportRepositoryError::Unavailable.to_string();
        assert!(!rendered.contains("secret"));
        assert!(!rendered.contains("postgres://"));
        assert!(!rendered.contains("subject"));
    }

    fn dangling_owner() -> ProductUserId {
        ProductUserId::from_bytes([
            0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x40, 0x0a, 0x80, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a,
            0x0a, 0x0a,
        ])
    }

    fn dangling_audit(owner: ProductUserId) -> ExportedIdentityAuditRecord {
        ExportedIdentityAuditRecord::new(
            owner,
            ServerInstant::from_unix_micros(1_700_000_000_000_000),
            IdentityAuditLabel::new("mapping_creation".to_owned()).expect("category"),
            IdentityAuditLabel::new("created".to_owned()).expect("outcome"),
            IdentityAuditLabel::new("first_access".to_owned()).expect("reason"),
            None,
            IdentityAuditLabel::new("system".to_owned()).expect("actor"),
            IdentityAuditVersion::new("identity-audit-v1".to_owned()).expect("version"),
            Vec::new(),
        )
    }

    fn dangling_mapping(owner: ProductUserId) -> ExportedIdentityMapping {
        ExportedIdentityMapping::new(
            owner,
            IdentityMappingId::from_bytes([
                0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x40, 0x21, 0x80, 0x21, 0x21, 0x21, 0x21, 0x21,
                0x21, 0x21,
            ]),
            ServerInstant::from_unix_micros(1_700_000_000_000_000),
            MappingRuleVersion::new("mapping-v1".to_owned()).expect("mapping rule version"),
            ExternalIdentity::from_verified(
                "https://issuer.example".to_owned(),
                "owner-subject".to_owned(),
            )
            .expect("verified identity"),
            ExportedAccountPolicy::new(
                PolicyLifecycle::Active,
                ProductAccessDecision::Allowed,
                RequiredConsentDecision::Satisfied,
                AdultEligibilityDecision::Confirmed,
                None,
                "source-v1".to_owned(),
                "policy-v1".to_owned(),
                ServerInstant::from_unix_micros(1_700_000_000_000_000),
                ServerInstant::from_unix_micros(1_700_000_000_000_001),
            ),
        )
    }

    #[test]
    fn missing_product_user_with_no_rows_is_unknown_owner() {
        let owner = dangling_owner();
        let contribution = assemble_contribution(owner, None, Vec::new(), Vec::new())
            .expect("unknown owner is non-enumerating empty success");
        assert_eq!(contribution.product_user_id(), owner);
        assert_eq!(contribution.product_user_created_at(), None);
        assert!(contribution.mappings().is_empty());
        assert!(contribution.audit_records().is_empty());
    }

    #[test]
    fn missing_product_user_with_only_audit_records_is_corrupt() {
        let owner = dangling_owner();
        assert_eq!(
            assemble_contribution(owner, None, Vec::new(), vec![dangling_audit(owner)]),
            Err(IdentityExportRepositoryError::CorruptStoredState)
        );
    }

    #[test]
    fn missing_product_user_with_only_mappings_is_corrupt() {
        let owner = dangling_owner();
        assert_eq!(
            assemble_contribution(owner, None, vec![dangling_mapping(owner)], Vec::new()),
            Err(IdentityExportRepositoryError::CorruptStoredState)
        );
    }
}
