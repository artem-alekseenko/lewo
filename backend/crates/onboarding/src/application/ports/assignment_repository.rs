//! Persistence boundary for sticky layout-experiment assignments.
//!
//! One [`ProductUserId`] and experiment version `1` of
//! `language-profile-onboarding-layout` has at most one stored assignment
//! (FR-EXP-004, DM-010). The port does not hash buckets, evaluate adult
//! eligibility, or interpret feature enablement. SHA-256 assignment and
//! guided-without-assignment policy remain the T152 application service.
//! Persist and sticky reuse are refused unless the version-1 experiment row
//! is Active in the same transactional operation (T154, FR-EXP-015).
//!
//! The port contains application/domain types only. SQLx, pools, transactions,
//! SQL text, credentials, and schema-qualified table names remain adapter
//! concerns (ADR-0001).

use async_trait::async_trait;
use shared_kernel::{ProductUserId, ServerInstant};
use thiserror::Error;

/// Bounded eligibility-policy version length accepted by the persistence contract.
const MAXIMUM_ELIGIBILITY_POLICY_VERSION_CHARS: usize = 128;

/// Inclusive maximum assignment bucket (`0..=9999`).
pub const MAXIMUM_ASSIGNMENT_BUCKET: i32 = 9_999;

pub use super::experiment_configuration_repository::{
    AssignmentRuleVersion, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION, LanguageProfileOnboardingExperimentId,
    LanguageProfileOnboardingExperimentVersion,
};

/// Opaque server-issued assignment identity.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ExperimentAssignmentId([u8; 16]);

impl ExperimentAssignmentId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl core::fmt::Debug for ExperimentAssignmentId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ExperimentAssignmentId(REDACTED)")
    }
}

/// Stored guided or compact variant for version `1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExperimentAssignmentVariant {
    Guided,
    Compact,
}

impl ExperimentAssignmentVariant {
    /// Canonical persisted variant token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Guided => "guided",
            Self::Compact => "compact",
        }
    }

    /// Accept only reviewed variants; any other stored value is corruption.
    pub fn try_from_stored(value: &str) -> Result<Self, ExperimentAssignmentRepositoryError> {
        match value {
            "guided" => Ok(Self::Guided),
            "compact" => Ok(Self::Compact),
            _ => Err(ExperimentAssignmentRepositoryError::CorruptStoredState),
        }
    }
}

/// Deterministic assignment bucket in `0..=9999`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExperimentAssignmentBucket(i32);

impl ExperimentAssignmentBucket {
    /// Accept only buckets in `0..=9999`.
    pub fn try_from_stored(value: i32) -> Result<Self, ExperimentAssignmentRepositoryError> {
        if (0..=MAXIMUM_ASSIGNMENT_BUCKET).contains(&value) {
            Ok(Self(value))
        } else {
            Err(ExperimentAssignmentRepositoryError::CorruptStoredState)
        }
    }

    #[must_use]
    pub const fn as_i32(self) -> i32 {
        self.0
    }
}

/// Bounded eligibility-policy version stored with the sticky row.
#[derive(Clone, PartialEq, Eq)]
pub struct EligibilityPolicyVersion(Box<str>);

impl EligibilityPolicyVersion {
    /// Accept a stored version of 1..=128 Unicode scalars.
    pub fn try_from_stored(value: &str) -> Result<Self, ExperimentAssignmentRepositoryError> {
        let chars = value.chars().count();
        if chars == 0 || chars > MAXIMUM_ELIGIBILITY_POLICY_VERSION_CHARS {
            return Err(ExperimentAssignmentRepositoryError::CorruptStoredState);
        }
        Ok(Self(value.into()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for EligibilityPolicyVersion {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("EligibilityPolicyVersion(BOUNDED)")
    }
}

/// Candidate sticky assignment persisted only when no row exists for the user/version.
///
/// `assignment_id` and `assigned_at` are issued by storage. Callers MUST NOT supply
/// them. A conflicting insert returns the already-stored row unchanged (DM-010).
#[derive(Clone, PartialEq, Eq)]
pub struct PersistExperimentAssignment {
    pub product_user_id: ProductUserId,
    pub experiment_id: LanguageProfileOnboardingExperimentId,
    pub experiment_version: LanguageProfileOnboardingExperimentVersion,
    pub variant: ExperimentAssignmentVariant,
    pub bucket: ExperimentAssignmentBucket,
    pub assignment_rule_version: AssignmentRuleVersion,
    pub eligibility_policy_version: EligibilityPolicyVersion,
}

impl PersistExperimentAssignment {
    #[must_use]
    pub fn new(
        product_user_id: ProductUserId,
        experiment_id: LanguageProfileOnboardingExperimentId,
        experiment_version: LanguageProfileOnboardingExperimentVersion,
        variant: ExperimentAssignmentVariant,
        bucket: ExperimentAssignmentBucket,
        assignment_rule_version: AssignmentRuleVersion,
        eligibility_policy_version: EligibilityPolicyVersion,
    ) -> Self {
        Self {
            product_user_id,
            experiment_id,
            experiment_version,
            variant,
            bucket,
            assignment_rule_version,
            eligibility_policy_version,
        }
    }
}

impl core::fmt::Debug for PersistExperimentAssignment {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PersistExperimentAssignment")
            .field("product_user_id", &"REDACTED")
            .field("experiment_id", &self.experiment_id)
            .field("experiment_version", &self.experiment_version)
            .field("variant", &self.variant)
            .field("bucket", &self.bucket)
            .field("assignment_rule_version", &self.assignment_rule_version)
            .field(
                "eligibility_policy_version",
                &self.eligibility_policy_version,
            )
            .finish()
    }
}

/// Loaded sticky assignment for version `1`.
#[derive(Clone, PartialEq, Eq)]
pub struct ExperimentAssignment {
    pub assignment_id: ExperimentAssignmentId,
    pub product_user_id: ProductUserId,
    pub experiment_id: LanguageProfileOnboardingExperimentId,
    pub experiment_version: LanguageProfileOnboardingExperimentVersion,
    pub variant: ExperimentAssignmentVariant,
    pub bucket: ExperimentAssignmentBucket,
    pub assignment_rule_version: AssignmentRuleVersion,
    pub eligibility_policy_version: EligibilityPolicyVersion,
    pub assigned_at: ServerInstant,
}

impl ExperimentAssignment {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        assignment_id: ExperimentAssignmentId,
        product_user_id: ProductUserId,
        experiment_id: LanguageProfileOnboardingExperimentId,
        experiment_version: LanguageProfileOnboardingExperimentVersion,
        variant: ExperimentAssignmentVariant,
        bucket: ExperimentAssignmentBucket,
        assignment_rule_version: AssignmentRuleVersion,
        eligibility_policy_version: EligibilityPolicyVersion,
        assigned_at: ServerInstant,
    ) -> Self {
        Self {
            assignment_id,
            product_user_id,
            experiment_id,
            experiment_version,
            variant,
            bucket,
            assignment_rule_version,
            eligibility_policy_version,
            assigned_at,
        }
    }
}

impl core::fmt::Debug for ExperimentAssignment {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ExperimentAssignment")
            .field("assignment_id", &self.assignment_id)
            .field("product_user_id", &"REDACTED")
            .field("experiment_id", &self.experiment_id)
            .field("experiment_version", &self.experiment_version)
            .field("variant", &self.variant)
            .field("bucket", &self.bucket)
            .field("assignment_rule_version", &self.assignment_rule_version)
            .field(
                "eligibility_policy_version",
                &self.eligibility_policy_version,
            )
            .field("assigned_at", &self.assigned_at)
            .finish()
    }
}

/// Result of an insert that never overwrites a stored version-1 assignment.
///
/// [`Self::ExperimentInactive`] means the version-1 experiment was not Active in
/// the same transactional persist operation. No new row is created and no stored
/// row is returned for delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersistExperimentAssignmentOutcome {
    Inserted(ExperimentAssignment),
    AlreadyPresent(ExperimentAssignment),
    ExperimentInactive,
}

impl PersistExperimentAssignmentOutcome {
    #[must_use]
    pub const fn assignment(&self) -> Option<&ExperimentAssignment> {
        match self {
            Self::Inserted(assignment) | Self::AlreadyPresent(assignment) => Some(assignment),
            Self::ExperimentInactive => None,
        }
    }

    #[must_use]
    pub const fn inserted(&self) -> bool {
        matches!(self, Self::Inserted(_))
    }
}

/// Bounded persistence failures. Adapter or credential details are never exposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ExperimentAssignmentRepositoryError {
    /// Storage was unavailable or the bounded read/write could not be completed.
    #[error("experiment assignment repository unavailable")]
    Unavailable,
    /// Stored values do not reconstruct one valid sticky-assignment row.
    #[error("stored experiment assignment is invalid")]
    CorruptStoredState,
    /// Persistence conflict other than sticky reuse (for example a missing experiment row).
    #[error("experiment assignment persistence conflict")]
    Conflict,
}

/// Sticky assignment persistence owned by `onboarding`.
///
/// Implementations must:
///
/// 1. key rows by `ProductUserId` plus reviewed experiment ID and version `1`;
/// 2. return `Ok(None)` when no version-1 assignment exists;
/// 3. insert at most one row per user/version and never UPDATE a stored row;
/// 4. on unique conflict, return the already-stored assignment unchanged
///    only when the experiment is Active in that same transaction;
/// 5. refuse insert and sticky delivery when the experiment is missing or
///    not Active, returning [`PersistExperimentAssignmentOutcome::ExperimentInactive`];
/// 6. serialize persist with concurrent configuration lifecycle transitions so a
///    stop cannot commit after insert from an observed Active row and before
///    persist commits;
/// 7. never compute SHA-256 buckets or adult-eligibility outcomes; and
/// 8. never join, load, or interpret feature-flag configuration.
#[async_trait]
pub trait ExperimentAssignmentRepository: Send + Sync {
    /// Load the sticky version-1 assignment for one product user, if any.
    async fn load_language_profile_onboarding_assignment(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<Option<ExperimentAssignment>, ExperimentAssignmentRepositoryError>;

    /// Insert a version-1 assignment, reuse the sticky row, or refuse when not Active.
    ///
    /// Implementations MUST observe experiment lifecycle in the same transaction as
    /// insert or reuse, and MUST serialize that transaction with concurrent lifecycle
    /// transitions. A stop or protection transition that commits before this
    /// operation MUST yield [`PersistExperimentAssignmentOutcome::ExperimentInactive`].
    /// A concurrent stop MUST NOT commit after this operation has inserted from an
    /// observed Active configuration and before the persist transaction commits.
    async fn persist_language_profile_onboarding_assignment(
        &self,
        command: PersistExperimentAssignment,
    ) -> Result<PersistExperimentAssignmentOutcome, ExperimentAssignmentRepositoryError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner() -> ProductUserId {
        ProductUserId::from_bytes([0x11; 16])
    }

    fn rule_version() -> AssignmentRuleVersion {
        AssignmentRuleVersion::try_from_stored("layout-v1").expect("reviewed rule version")
    }

    fn eligibility_version() -> EligibilityPolicyVersion {
        EligibilityPolicyVersion::try_from_stored("adult-confirmed-v1")
            .expect("reviewed eligibility version")
    }

    #[test]
    fn variant_accepts_only_guided_and_compact() {
        assert_eq!(
            ExperimentAssignmentVariant::try_from_stored("guided").unwrap(),
            ExperimentAssignmentVariant::Guided
        );
        assert_eq!(
            ExperimentAssignmentVariant::try_from_stored("compact").unwrap(),
            ExperimentAssignmentVariant::Compact
        );
        assert_eq!(
            ExperimentAssignmentVariant::try_from_stored("control"),
            Err(ExperimentAssignmentRepositoryError::CorruptStoredState)
        );
    }

    #[test]
    fn bucket_accepts_inclusive_zero_to_9999() {
        assert_eq!(
            ExperimentAssignmentBucket::try_from_stored(0)
                .unwrap()
                .as_i32(),
            0
        );
        assert_eq!(
            ExperimentAssignmentBucket::try_from_stored(MAXIMUM_ASSIGNMENT_BUCKET)
                .unwrap()
                .as_i32(),
            MAXIMUM_ASSIGNMENT_BUCKET
        );
        assert_eq!(
            ExperimentAssignmentBucket::try_from_stored(-1),
            Err(ExperimentAssignmentRepositoryError::CorruptStoredState)
        );
        assert_eq!(
            ExperimentAssignmentBucket::try_from_stored(10_000),
            Err(ExperimentAssignmentRepositoryError::CorruptStoredState)
        );
    }

    #[test]
    fn eligibility_policy_version_rejects_empty_and_oversized() {
        assert!(EligibilityPolicyVersion::try_from_stored("v1").is_ok());
        assert_eq!(
            EligibilityPolicyVersion::try_from_stored(""),
            Err(ExperimentAssignmentRepositoryError::CorruptStoredState)
        );
        let oversized: String = "é".repeat(MAXIMUM_ELIGIBILITY_POLICY_VERSION_CHARS + 1);
        assert_eq!(
            EligibilityPolicyVersion::try_from_stored(&oversized),
            Err(ExperimentAssignmentRepositoryError::CorruptStoredState)
        );
    }

    #[test]
    fn persist_outcome_exposes_inserted_flag_without_owner_in_debug() {
        let assignment = ExperimentAssignment::new(
            ExperimentAssignmentId::from_bytes([0x22; 16]),
            owner(),
            LanguageProfileOnboardingExperimentId,
            LanguageProfileOnboardingExperimentVersion,
            ExperimentAssignmentVariant::Guided,
            ExperimentAssignmentBucket::try_from_stored(42).unwrap(),
            rule_version(),
            eligibility_version(),
            ServerInstant::from_unix_micros(1),
        );
        let inserted = PersistExperimentAssignmentOutcome::Inserted(assignment.clone());
        let reused = PersistExperimentAssignmentOutcome::AlreadyPresent(assignment);
        let inactive = PersistExperimentAssignmentOutcome::ExperimentInactive;
        assert!(inserted.inserted());
        assert!(!reused.inserted());
        assert!(!inactive.inserted());
        assert_eq!(
            inserted.assignment().expect("inserted").variant,
            ExperimentAssignmentVariant::Guided
        );
        assert!(inactive.assignment().is_none());
        let debug = format!("{inserted:?}");
        assert!(debug.contains("REDACTED"));
        assert!(!debug.to_ascii_lowercase().contains("11111111"));
        assert_eq!(
            LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
            "language-profile-onboarding-layout"
        );
        assert_eq!(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION, 1);
    }
}
