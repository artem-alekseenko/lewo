//! SQLx adapter for sticky layout-experiment assignments.
//!
//! Reads and inserts `onboarding.experiment_assignments` for
//! `language-profile-onboarding-layout` version `1`. Feature configuration is a
//! separate persistence concept (FR-EXP-001, ADR-0002) and is never joined,
//! loaded, or interpreted here. Bucket hashing and adult-eligibility
//! decisions remain the T152 application service. Missing assignment is
//! `Ok(None)`. Insert is sticky: a unique `(product_user_id, experiment_id,
//! experiment_version)` conflict returns the stored row unchanged (DM-010).
//! Persist inserts only from an Active version-1 experiment configuration in
//! the same statement, and sticky reuse in that transaction is refused unless
//! the row is still Active (T154, FR-EXP-015). Insert takes a share row lock on
//! that configuration through the table-owner persist trigger so a concurrent
//! stop cannot commit after this transaction has inserted from an observed
//! Active row and before persist commits. The adapter never overwrites a
//! stored assignment.
//!
//! Production module registration remains T151.

use async_trait::async_trait;
use shared_kernel::{ProductUserId, ServerInstant};
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Postgres, Row, Transaction};

use crate::application::ports::assignment_repository::{
    AssignmentRuleVersion, EligibilityPolicyVersion, ExperimentAssignment,
    ExperimentAssignmentBucket, ExperimentAssignmentId, ExperimentAssignmentRepository,
    ExperimentAssignmentRepositoryError, ExperimentAssignmentVariant,
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
    LanguageProfileOnboardingExperimentId, LanguageProfileOnboardingExperimentVersion,
    PersistExperimentAssignment, PersistExperimentAssignmentOutcome,
};

/// Insert one sticky row only when the matching configuration is Active.
///
/// The BEFORE INSERT trigger takes a share lock on that configuration row for
/// the rest of the persist transaction (T154, FR-EXP-015).
pub(crate) const INSERT_LANGUAGE_PROFILE_ONBOARDING_ASSIGNMENT_WHILE_ACTIVE: &str =
    "INSERT INTO onboarding.experiment_assignments(
                assignment_id, product_user_id, experiment_id, experiment_version,
                variant, bucket, assignment_rule_version, eligibility_policy_version,
                assigned_at)
             SELECT pg_catalog.gen_random_uuid(), $1::uuid, $2, $3, $4, $5, $6, $7,
                    pg_catalog.clock_timestamp()
               FROM onboarding.experiment_configurations
              WHERE experiment_id = $2
                AND experiment_version = $3
                AND status = 'active'
              LIMIT 1
             ON CONFLICT (product_user_id, experiment_id, experiment_version) DO NOTHING
             RETURNING assignment_id::pg_catalog.text AS assignment_id,
                       product_user_id::pg_catalog.text AS product_user_id,
                       experiment_id,
                       experiment_version,
                       variant,
                       bucket,
                       assignment_rule_version,
                       eligibility_policy_version,
                       (EXTRACT(EPOCH FROM assigned_at) * 1000000)::bigint AS assigned_at_micros";

/// PostgreSQL implementation of [`ExperimentAssignmentRepository`].
///
/// Composition supplies the onboarding schema-scoped pool's inner [`PgPool`]
/// through [`crate::interface::onboarding_runtime::OnboardingRuntime`].
#[derive(Clone)]
pub(crate) struct SqlxExperimentAssignmentRepository {
    pool: PgPool,
}

impl SqlxExperimentAssignmentRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ExperimentAssignmentRepository for SqlxExperimentAssignmentRepository {
    async fn load_language_profile_onboarding_assignment(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<Option<ExperimentAssignment>, ExperimentAssignmentRepositoryError> {
        let rows = sqlx::query(
            "SELECT assignment_id::pg_catalog.text AS assignment_id,
                    product_user_id::pg_catalog.text AS product_user_id,
                    experiment_id,
                    experiment_version,
                    variant,
                    bucket,
                    assignment_rule_version,
                    eligibility_policy_version,
                    (EXTRACT(EPOCH FROM assigned_at) * 1000000)::bigint AS assigned_at_micros
               FROM onboarding.experiment_assignments
              WHERE product_user_id = $1::uuid
                AND experiment_id = $2
                AND experiment_version = $3
              LIMIT 2",
        )
        .bind(uuid_text(product_user_id.as_bytes()))
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
        .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| ExperimentAssignmentRepositoryError::Unavailable)?;

        match rows.as_slice() {
            [] => Ok(None),
            [row] => Ok(Some(parse_assignment(row)?)),
            _ => Err(ExperimentAssignmentRepositoryError::CorruptStoredState),
        }
    }

    async fn persist_language_profile_onboarding_assignment(
        &self,
        command: PersistExperimentAssignment,
    ) -> Result<PersistExperimentAssignmentOutcome, ExperimentAssignmentRepositoryError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| ExperimentAssignmentRepositoryError::Unavailable)?;

        let inserted = insert_assignment_while_active(&mut transaction, &command).await?;
        if let Some(assignment) = inserted {
            transaction
                .commit()
                .await
                .map_err(|_| ExperimentAssignmentRepositoryError::Unavailable)?;
            return Ok(PersistExperimentAssignmentOutcome::Inserted(assignment));
        }

        if !experiment_is_active(&mut transaction).await? {
            transaction
                .rollback()
                .await
                .map_err(|_| ExperimentAssignmentRepositoryError::Unavailable)?;
            return Ok(PersistExperimentAssignmentOutcome::ExperimentInactive);
        }

        let existing = load_assignment_on(&mut transaction, command.product_user_id).await?;
        transaction
            .commit()
            .await
            .map_err(|_| ExperimentAssignmentRepositoryError::Unavailable)?;
        match existing {
            Some(assignment) => Ok(PersistExperimentAssignmentOutcome::AlreadyPresent(
                assignment,
            )),
            None => Err(ExperimentAssignmentRepositoryError::CorruptStoredState),
        }
    }
}

async fn experiment_is_active(
    transaction: &mut Transaction<'_, Postgres>,
) -> Result<bool, ExperimentAssignmentRepositoryError> {
    let rows = sqlx::query(
        "SELECT status
           FROM onboarding.experiment_configurations
          WHERE experiment_id = $1
            AND experiment_version = $2
          LIMIT 2",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .fetch_all(&mut **transaction)
    .await
    .map_err(|_| ExperimentAssignmentRepositoryError::Unavailable)?;

    match rows.as_slice() {
        [] => Ok(false),
        [row] => {
            let status: String = row
                .try_get("status")
                .map_err(|_| ExperimentAssignmentRepositoryError::CorruptStoredState)?;
            Ok(status == "active")
        }
        _ => Err(ExperimentAssignmentRepositoryError::CorruptStoredState),
    }
}

async fn insert_assignment_while_active(
    transaction: &mut Transaction<'_, Postgres>,
    command: &PersistExperimentAssignment,
) -> Result<Option<ExperimentAssignment>, ExperimentAssignmentRepositoryError> {
    let result = sqlx::query(INSERT_LANGUAGE_PROFILE_ONBOARDING_ASSIGNMENT_WHILE_ACTIVE)
        .bind(uuid_text(command.product_user_id.as_bytes()))
        .bind(command.experiment_id.as_str())
        .bind(command.experiment_version.as_i32())
        .bind(command.variant.as_str())
        .bind(command.bucket.as_i32())
        .bind(command.assignment_rule_version.as_str())
        .bind(command.eligibility_policy_version.as_str())
        .fetch_optional(&mut **transaction)
        .await;

    match result {
        Ok(Some(row)) => Ok(Some(parse_assignment(&row)?)),
        Ok(None) => Ok(None),
        Err(error) => Err(classify_write(error)),
    }
}

async fn load_assignment_on(
    transaction: &mut Transaction<'_, Postgres>,
    product_user_id: ProductUserId,
) -> Result<Option<ExperimentAssignment>, ExperimentAssignmentRepositoryError> {
    let rows = sqlx::query(
        "SELECT assignment_id::pg_catalog.text AS assignment_id,
                product_user_id::pg_catalog.text AS product_user_id,
                experiment_id,
                experiment_version,
                variant,
                bucket,
                assignment_rule_version,
                eligibility_policy_version,
                (EXTRACT(EPOCH FROM assigned_at) * 1000000)::bigint AS assigned_at_micros
           FROM onboarding.experiment_assignments
          WHERE product_user_id = $1::uuid
            AND experiment_id = $2
            AND experiment_version = $3
          LIMIT 2",
    )
    .bind(uuid_text(product_user_id.as_bytes()))
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .fetch_all(&mut **transaction)
    .await
    .map_err(|_| ExperimentAssignmentRepositoryError::Unavailable)?;

    match rows.as_slice() {
        [] => Ok(None),
        [row] => Ok(Some(parse_assignment(row)?)),
        _ => Err(ExperimentAssignmentRepositoryError::CorruptStoredState),
    }
}

fn parse_assignment(
    row: &PgRow,
) -> Result<ExperimentAssignment, ExperimentAssignmentRepositoryError> {
    let assignment_id_text: String = row
        .try_get("assignment_id")
        .map_err(|_| ExperimentAssignmentRepositoryError::CorruptStoredState)?;
    let assignment_id = ExperimentAssignmentId::from_bytes(
        parse_uuid_text(&assignment_id_text)
            .ok_or(ExperimentAssignmentRepositoryError::CorruptStoredState)?,
    );
    let product_user_text: String = row
        .try_get("product_user_id")
        .map_err(|_| ExperimentAssignmentRepositoryError::CorruptStoredState)?;
    let product_user_id = ProductUserId::from_bytes(
        parse_uuid_text(&product_user_text)
            .ok_or(ExperimentAssignmentRepositoryError::CorruptStoredState)?,
    );
    let experiment_id_text: String = row
        .try_get("experiment_id")
        .map_err(|_| ExperimentAssignmentRepositoryError::CorruptStoredState)?;
    let experiment_id = LanguageProfileOnboardingExperimentId::try_from_stored(&experiment_id_text)
        .map_err(|_| ExperimentAssignmentRepositoryError::CorruptStoredState)?;
    let experiment_version_value: i32 = row
        .try_get("experiment_version")
        .map_err(|_| ExperimentAssignmentRepositoryError::CorruptStoredState)?;
    let experiment_version =
        LanguageProfileOnboardingExperimentVersion::try_from_stored(experiment_version_value)
            .map_err(|_| ExperimentAssignmentRepositoryError::CorruptStoredState)?;
    let variant_text: String = row
        .try_get("variant")
        .map_err(|_| ExperimentAssignmentRepositoryError::CorruptStoredState)?;
    let variant = ExperimentAssignmentVariant::try_from_stored(&variant_text)?;
    let bucket_value: i32 = row
        .try_get("bucket")
        .map_err(|_| ExperimentAssignmentRepositoryError::CorruptStoredState)?;
    let bucket = ExperimentAssignmentBucket::try_from_stored(bucket_value)?;
    let assignment_rule_version_text: String = row
        .try_get("assignment_rule_version")
        .map_err(|_| ExperimentAssignmentRepositoryError::CorruptStoredState)?;
    let assignment_rule_version =
        AssignmentRuleVersion::try_from_stored(&assignment_rule_version_text)
            .map_err(|_| ExperimentAssignmentRepositoryError::CorruptStoredState)?;
    let eligibility_policy_version_text: String = row
        .try_get("eligibility_policy_version")
        .map_err(|_| ExperimentAssignmentRepositoryError::CorruptStoredState)?;
    let eligibility_policy_version =
        EligibilityPolicyVersion::try_from_stored(&eligibility_policy_version_text)?;
    let assigned_at_micros: i64 = row
        .try_get("assigned_at_micros")
        .map_err(|_| ExperimentAssignmentRepositoryError::CorruptStoredState)?;
    Ok(ExperimentAssignment::new(
        assignment_id,
        product_user_id,
        experiment_id,
        experiment_version,
        variant,
        bucket,
        assignment_rule_version,
        eligibility_policy_version,
        ServerInstant::from_unix_micros(assigned_at_micros),
    ))
}

fn classify_write(error: sqlx::Error) -> ExperimentAssignmentRepositoryError {
    match &error {
        sqlx::Error::Database(database)
            if matches!(
                database.code().as_deref(),
                Some("23503" | "23505" | "23514")
            ) =>
        {
            ExperimentAssignmentRepositoryError::Conflict
        }
        _ => ExperimentAssignmentRepositoryError::Unavailable,
    }
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-\
         {:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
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
    let mut bytes = [0_u8; 16];
    let compact: String = value
        .chars()
        .filter(|character| *character != '-')
        .collect();
    if compact.len() != 32 {
        return None;
    }
    for (index, chunk) in compact.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let high = hex_nibble(chunk[0])?;
        let low = hex_nibble(chunk[1])?;
        bytes[index] = (high << 4) | low;
    }
    Some(bytes)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
