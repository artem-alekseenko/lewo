//! SQLx adapter for immutable experiment analysis snapshots (data-model, DM-012).
//!
//! Inserts `onboarding.experiment_analysis_snapshots` rows unique on
//! `(experiment_id, experiment_version, analysis_cutoff)`. The first snapshot at a
//! server cutoff is immutable: retries return that row and never UPDATE. Derived
//! Newcombe–Wilson decisions remain T175; this adapter persists reviewed inputs and
//! the resulting decision only. Production module registration remains T172.

#![allow(
    dead_code,
    reason = "T172 composition and T175 decision engine consume persist/load; lewo_tests path-includes this module"
)]

use std::fmt;

use serde_json::{Map, Value};
use shared_kernel::ServerInstant;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgPool, Row};
use thiserror::Error;

use crate::application::ports::{
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
    LanguageProfileOnboardingExperimentId, LanguageProfileOnboardingExperimentVersion,
};

const MAXIMUM_VERSION_CHARS: usize = 128;
const MAXIMUM_DECISION_REASON_CHARS: usize = 64;
const MAXIMUM_ENCODED_JSON_BYTES: usize = 8_000;
const ANALYTICS_RETENTION_DAYS: i32 = 90;
const EFFECT_MAX_INTEGER_DIGITS: usize = 4;
const EFFECT_MAX_FRACTION_DIGITS: usize = 8;

const GUARDRAIL_SYNC: &str = "sync";
const GUARDRAIL_FALLBACK: &str = "fallback";
const GUARDRAIL_VALIDATION: &str = "validation";
const GUARDRAIL_ABANDONMENT: &str = "abandonment";
const GUARDRAIL_DIAGNOSTIC: &str = "diagnostic";
const GUARDRAIL_UNASSOCIATED: &str = "unassociated";
const GUARDRAIL_PROTECTION: &str = "protection";

/// Bounded repository failures. Variants never carry owner, digest, or payload bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(crate) enum AnalysisSnapshotRepositoryError {
    #[error("onboarding analysis-snapshot repository unavailable")]
    Unavailable,
    #[error("stored analysis snapshot is invalid")]
    CorruptStoredState,
    #[error("onboarding analysis-snapshot persistence conflict")]
    Conflict,
    #[error("onboarding analysis-snapshot input is invalid")]
    InvalidInput,
}

/// Closed analysis decision persisted with an immutable snapshot (CL-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnalysisDecision {
    CompactWinner,
    Inconclusive,
    SafetyStopped,
}

impl AnalysisDecision {
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::CompactWinner => "compact_winner",
            Self::Inconclusive => "inconclusive",
            Self::SafetyStopped => "safety_stopped",
        }
    }

    fn parse(value: &str) -> Result<Self, AnalysisSnapshotRepositoryError> {
        match value {
            "compact_winner" => Ok(Self::CompactWinner),
            "inconclusive" => Ok(Self::Inconclusive),
            "safety_stopped" => Ok(Self::SafetyStopped),
            _ => Err(AnalysisSnapshotRepositoryError::CorruptStoredState),
        }
    }
}

/// Allowlisted guardrail counts stored as bounded jsonb.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GuardrailCounts {
    sync: i64,
    fallback: i64,
    validation: i64,
    abandonment: i64,
    diagnostic: i64,
    unassociated: i64,
    protection: i64,
}

impl GuardrailCounts {
    #[allow(
        clippy::too_many_arguments,
        reason = "fixed data-model allowlist of guardrail count fields"
    )]
    pub(crate) fn new(
        sync: i64,
        fallback: i64,
        validation: i64,
        abandonment: i64,
        diagnostic: i64,
        unassociated: i64,
        protection: i64,
    ) -> Result<Self, AnalysisSnapshotRepositoryError> {
        let counts = Self {
            sync,
            fallback,
            validation,
            abandonment,
            diagnostic,
            unassociated,
            protection,
        };
        if counts.iter_values().any(|value| *value < 0) {
            return Err(AnalysisSnapshotRepositoryError::InvalidInput);
        }
        Ok(counts)
    }

    fn parse_json(value: &Value) -> Result<Self, AnalysisSnapshotRepositoryError> {
        let object = value
            .as_object()
            .ok_or(AnalysisSnapshotRepositoryError::CorruptStoredState)?;
        if object.len() != 7 {
            return Err(AnalysisSnapshotRepositoryError::CorruptStoredState);
        }
        Ok(Self {
            sync: required_count(object, GUARDRAIL_SYNC)?,
            fallback: required_count(object, GUARDRAIL_FALLBACK)?,
            validation: required_count(object, GUARDRAIL_VALIDATION)?,
            abandonment: required_count(object, GUARDRAIL_ABANDONMENT)?,
            diagnostic: required_count(object, GUARDRAIL_DIAGNOSTIC)?,
            unassociated: required_count(object, GUARDRAIL_UNASSOCIATED)?,
            protection: required_count(object, GUARDRAIL_PROTECTION)?,
        })
    }

    fn to_json_string(self) -> Result<String, AnalysisSnapshotRepositoryError> {
        encode_json_object(&[
            (GUARDRAIL_ABANDONMENT, Value::from(self.abandonment)),
            (GUARDRAIL_DIAGNOSTIC, Value::from(self.diagnostic)),
            (GUARDRAIL_FALLBACK, Value::from(self.fallback)),
            (GUARDRAIL_PROTECTION, Value::from(self.protection)),
            (GUARDRAIL_SYNC, Value::from(self.sync)),
            (GUARDRAIL_UNASSOCIATED, Value::from(self.unassociated)),
            (GUARDRAIL_VALIDATION, Value::from(self.validation)),
        ])
    }

    #[must_use]
    pub(crate) const fn sync(self) -> i64 {
        self.sync
    }

    #[must_use]
    pub(crate) const fn fallback(self) -> i64 {
        self.fallback
    }

    #[must_use]
    pub(crate) const fn validation(self) -> i64 {
        self.validation
    }

    #[must_use]
    pub(crate) const fn abandonment(self) -> i64 {
        self.abandonment
    }

    #[must_use]
    pub(crate) const fn diagnostic(self) -> i64 {
        self.diagnostic
    }

    #[must_use]
    pub(crate) const fn unassociated(self) -> i64 {
        self.unassociated
    }

    #[must_use]
    pub(crate) const fn protection(self) -> i64 {
        self.protection
    }

    fn iter_values(&self) -> impl Iterator<Item = &i64> {
        [
            &self.sync,
            &self.fallback,
            &self.validation,
            &self.abandonment,
            &self.diagnostic,
            &self.unassociated,
            &self.protection,
        ]
        .into_iter()
    }
}

/// Outbox-backlog watermark persisted as complete-consumer evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InputWatermark {
    eligible_count: i64,
    delayed_count: i64,
    exhausted_count: i64,
    oldest_eligible_occurred_at: Option<ServerInstant>,
}

impl InputWatermark {
    pub(crate) fn new(
        eligible_count: i64,
        delayed_count: i64,
        exhausted_count: i64,
        oldest_eligible_occurred_at: Option<ServerInstant>,
    ) -> Result<Self, AnalysisSnapshotRepositoryError> {
        if eligible_count < 0 || delayed_count < 0 || exhausted_count < 0 {
            return Err(AnalysisSnapshotRepositoryError::InvalidInput);
        }
        Ok(Self {
            eligible_count,
            delayed_count,
            exhausted_count,
            oldest_eligible_occurred_at,
        })
    }

    fn parse_json(value: &Value) -> Result<Self, AnalysisSnapshotRepositoryError> {
        let object = value
            .as_object()
            .ok_or(AnalysisSnapshotRepositoryError::CorruptStoredState)?;
        if object.len() != 4 {
            return Err(AnalysisSnapshotRepositoryError::CorruptStoredState);
        }
        let oldest = match object.get("oldest_eligible_occurred_at_micros") {
            Some(Value::Null) => None,
            Some(Value::Number(number)) => {
                let micros = number
                    .as_i64()
                    .ok_or(AnalysisSnapshotRepositoryError::CorruptStoredState)?;
                Some(ServerInstant::from_unix_micros(micros))
            }
            _ => return Err(AnalysisSnapshotRepositoryError::CorruptStoredState),
        };
        Ok(Self {
            eligible_count: required_count(object, "eligible_count")?,
            delayed_count: required_count(object, "delayed_count")?,
            exhausted_count: required_count(object, "exhausted_count")?,
            oldest_eligible_occurred_at: oldest,
        })
    }

    fn to_json_string(self) -> Result<String, AnalysisSnapshotRepositoryError> {
        let oldest = match self.oldest_eligible_occurred_at {
            Some(instant) => Value::from(instant.as_unix_micros()),
            None => Value::Null,
        };
        encode_json_object(&[
            ("delayed_count", Value::from(self.delayed_count)),
            ("eligible_count", Value::from(self.eligible_count)),
            ("exhausted_count", Value::from(self.exhausted_count)),
            ("oldest_eligible_occurred_at_micros", oldest),
        ])
    }

    #[must_use]
    pub(crate) const fn eligible_count(self) -> i64 {
        self.eligible_count
    }

    #[must_use]
    pub(crate) const fn delayed_count(self) -> i64 {
        self.delayed_count
    }

    #[must_use]
    pub(crate) const fn exhausted_count(self) -> i64 {
        self.exhausted_count
    }

    #[must_use]
    pub(crate) const fn oldest_eligible_occurred_at(self) -> Option<ServerInstant> {
        self.oldest_eligible_occurred_at
    }
}

/// Bounded outcome-rule or interval-algorithm version.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct AnalysisRuleVersion(Box<str>);

impl AnalysisRuleVersion {
    pub(crate) fn try_from_input(value: &str) -> Result<Self, AnalysisSnapshotRepositoryError> {
        let chars = value.chars().count();
        if chars == 0 || chars > MAXIMUM_VERSION_CHARS || value.chars().any(char::is_control) {
            return Err(AnalysisSnapshotRepositoryError::InvalidInput);
        }
        Ok(Self(value.into()))
    }

    fn try_from_stored(value: &str) -> Result<Self, AnalysisSnapshotRepositoryError> {
        let chars = value.chars().count();
        if chars == 0 || chars > MAXIMUM_VERSION_CHARS || value.chars().any(char::is_control) {
            return Err(AnalysisSnapshotRepositoryError::CorruptStoredState);
        }
        Ok(Self(value.into()))
    }

    #[must_use]
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AnalysisRuleVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("AnalysisRuleVersion").field(&self.0).finish()
    }
}

/// Bounded decision reason stored with the snapshot.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct AnalysisDecisionReason(Box<str>);

impl AnalysisDecisionReason {
    pub(crate) fn try_from_input(value: &str) -> Result<Self, AnalysisSnapshotRepositoryError> {
        let chars = value.chars().count();
        if chars == 0
            || chars > MAXIMUM_DECISION_REASON_CHARS
            || value.chars().any(char::is_control)
        {
            return Err(AnalysisSnapshotRepositoryError::InvalidInput);
        }
        Ok(Self(value.into()))
    }

    fn try_from_stored(value: &str) -> Result<Self, AnalysisSnapshotRepositoryError> {
        let chars = value.chars().count();
        if chars == 0
            || chars > MAXIMUM_DECISION_REASON_CHARS
            || value.chars().any(char::is_control)
        {
            return Err(AnalysisSnapshotRepositoryError::CorruptStoredState);
        }
        Ok(Self(value.into()))
    }

    #[must_use]
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AnalysisDecisionReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("AnalysisDecisionReason")
            .field(&self.0)
            .finish()
    }
}

/// Exact `numeric(12, 8)` completion-rate difference stored as canonical text.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct EffectDecimal(Box<str>);

impl EffectDecimal {
    pub(crate) fn try_from_input(value: &str) -> Result<Self, AnalysisSnapshotRepositoryError> {
        validate_effect_decimal(value)
            .map_err(|_| AnalysisSnapshotRepositoryError::InvalidInput)?;
        Ok(Self(value.into()))
    }

    fn try_from_stored(value: &str) -> Result<Self, AnalysisSnapshotRepositoryError> {
        validate_effect_decimal(value)
            .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
        Ok(Self(value.into()))
    }

    #[must_use]
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for EffectDecimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("EffectDecimal").field(&self.0).finish()
    }
}

/// First insert versus unique cutoff retry (immutable snapshot).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PersistAnalysisSnapshotOutcome {
    Inserted(ExperimentAnalysisSnapshot),
    AlreadyPresent(ExperimentAnalysisSnapshot),
}

impl PersistAnalysisSnapshotOutcome {
    #[must_use]
    pub(crate) fn stored_snapshot(&self) -> &ExperimentAnalysisSnapshot {
        match self {
            Self::Inserted(snapshot) | Self::AlreadyPresent(snapshot) => snapshot,
        }
    }
}

/// Immutable analysis snapshot restored for replay.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ExperimentAnalysisSnapshot {
    analysis_snapshot_id: [u8; 16],
    experiment_id: LanguageProfileOnboardingExperimentId,
    experiment_version: LanguageProfileOnboardingExperimentVersion,
    analysis_cutoff: ServerInstant,
    configuration_digest: [u8; 32],
    input_watermark: InputWatermark,
    outcome_rule_version: AnalysisRuleVersion,
    interval_algorithm_version: AnalysisRuleVersion,
    guided_exposures: i64,
    guided_completions: i64,
    compact_exposures: i64,
    compact_completions: i64,
    guardrail_counts: GuardrailCounts,
    effect_point: EffectDecimal,
    effect_lower: EffectDecimal,
    effect_upper: EffectDecimal,
    decision: AnalysisDecision,
    decision_reason: AnalysisDecisionReason,
    created_at: ServerInstant,
    expires_at: ServerInstant,
}

impl ExperimentAnalysisSnapshot {
    #[must_use]
    pub(crate) const fn analysis_snapshot_id(&self) -> [u8; 16] {
        self.analysis_snapshot_id
    }

    #[must_use]
    pub(crate) const fn experiment_id(&self) -> LanguageProfileOnboardingExperimentId {
        self.experiment_id
    }

    #[must_use]
    pub(crate) const fn experiment_version(&self) -> LanguageProfileOnboardingExperimentVersion {
        self.experiment_version
    }

    #[must_use]
    pub(crate) const fn analysis_cutoff(&self) -> ServerInstant {
        self.analysis_cutoff
    }

    #[must_use]
    pub(crate) const fn configuration_digest(&self) -> [u8; 32] {
        self.configuration_digest
    }

    #[must_use]
    pub(crate) const fn input_watermark(&self) -> InputWatermark {
        self.input_watermark
    }

    #[must_use]
    pub(crate) fn outcome_rule_version(&self) -> &AnalysisRuleVersion {
        &self.outcome_rule_version
    }

    #[must_use]
    pub(crate) fn interval_algorithm_version(&self) -> &AnalysisRuleVersion {
        &self.interval_algorithm_version
    }

    #[must_use]
    pub(crate) const fn guided_exposures(&self) -> i64 {
        self.guided_exposures
    }

    #[must_use]
    pub(crate) const fn guided_completions(&self) -> i64 {
        self.guided_completions
    }

    #[must_use]
    pub(crate) const fn compact_exposures(&self) -> i64 {
        self.compact_exposures
    }

    #[must_use]
    pub(crate) const fn compact_completions(&self) -> i64 {
        self.compact_completions
    }

    #[must_use]
    pub(crate) const fn guardrail_counts(&self) -> GuardrailCounts {
        self.guardrail_counts
    }

    #[must_use]
    pub(crate) fn effect_point(&self) -> &EffectDecimal {
        &self.effect_point
    }

    #[must_use]
    pub(crate) fn effect_lower(&self) -> &EffectDecimal {
        &self.effect_lower
    }

    #[must_use]
    pub(crate) fn effect_upper(&self) -> &EffectDecimal {
        &self.effect_upper
    }

    #[must_use]
    pub(crate) const fn decision(&self) -> AnalysisDecision {
        self.decision
    }

    #[must_use]
    pub(crate) fn decision_reason(&self) -> &AnalysisDecisionReason {
        &self.decision_reason
    }

    #[must_use]
    pub(crate) const fn created_at(&self) -> ServerInstant {
        self.created_at
    }

    #[must_use]
    pub(crate) const fn expires_at(&self) -> ServerInstant {
        self.expires_at
    }
}

impl fmt::Debug for ExperimentAnalysisSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExperimentAnalysisSnapshot")
            .field("analysis_snapshot_id", &"REDACTED")
            .field("experiment_id", &self.experiment_id)
            .field("experiment_version", &self.experiment_version)
            .field("analysis_cutoff", &self.analysis_cutoff)
            .field("configuration_digest", &"REDACTED")
            .field("input_watermark", &self.input_watermark)
            .field("outcome_rule_version", &self.outcome_rule_version)
            .field(
                "interval_algorithm_version",
                &self.interval_algorithm_version,
            )
            .field("guided_exposures", &self.guided_exposures)
            .field("guided_completions", &self.guided_completions)
            .field("compact_exposures", &self.compact_exposures)
            .field("compact_completions", &self.compact_completions)
            .field("guardrail_counts", &self.guardrail_counts)
            .field("effect_point", &self.effect_point)
            .field("effect_lower", &self.effect_lower)
            .field("effect_upper", &self.effect_upper)
            .field("decision", &self.decision)
            .field("decision_reason", &self.decision_reason)
            .field("created_at", &self.created_at)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// First-use analysis-snapshot command. Identity, created_at, and retention are
/// assigned by PostgreSQL.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PersistAnalysisSnapshot {
    analysis_cutoff: ServerInstant,
    configuration_digest: [u8; 32],
    input_watermark: InputWatermark,
    outcome_rule_version: AnalysisRuleVersion,
    interval_algorithm_version: AnalysisRuleVersion,
    guided_exposures: i64,
    guided_completions: i64,
    compact_exposures: i64,
    compact_completions: i64,
    guardrail_counts: GuardrailCounts,
    effect_point: EffectDecimal,
    effect_lower: EffectDecimal,
    effect_upper: EffectDecimal,
    decision: AnalysisDecision,
    decision_reason: AnalysisDecisionReason,
}

impl PersistAnalysisSnapshot {
    #[allow(
        clippy::too_many_arguments,
        reason = "command carries the closed immutable snapshot input set"
    )]
    pub(crate) fn new(
        analysis_cutoff: ServerInstant,
        configuration_digest: [u8; 32],
        input_watermark: InputWatermark,
        outcome_rule_version: &str,
        interval_algorithm_version: &str,
        guided_exposures: i64,
        guided_completions: i64,
        compact_exposures: i64,
        compact_completions: i64,
        guardrail_counts: GuardrailCounts,
        effect_point: &str,
        effect_lower: &str,
        effect_upper: &str,
        decision: AnalysisDecision,
        decision_reason: &str,
    ) -> Result<Self, AnalysisSnapshotRepositoryError> {
        if guided_exposures < 0
            || guided_completions < 0
            || compact_exposures < 0
            || compact_completions < 0
            || guided_completions > guided_exposures
            || compact_completions > compact_exposures
        {
            return Err(AnalysisSnapshotRepositoryError::InvalidInput);
        }
        Ok(Self {
            analysis_cutoff,
            configuration_digest,
            input_watermark,
            outcome_rule_version: AnalysisRuleVersion::try_from_input(outcome_rule_version)?,
            interval_algorithm_version: AnalysisRuleVersion::try_from_input(
                interval_algorithm_version,
            )?,
            guided_exposures,
            guided_completions,
            compact_exposures,
            compact_completions,
            guardrail_counts,
            effect_point: EffectDecimal::try_from_input(effect_point)?,
            effect_lower: EffectDecimal::try_from_input(effect_lower)?,
            effect_upper: EffectDecimal::try_from_input(effect_upper)?,
            decision,
            decision_reason: AnalysisDecisionReason::try_from_input(decision_reason)?,
        })
    }
}

impl fmt::Debug for PersistAnalysisSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PersistAnalysisSnapshot")
            .field("analysis_cutoff", &self.analysis_cutoff)
            .field("configuration_digest", &"REDACTED")
            .field("input_watermark", &self.input_watermark)
            .field("outcome_rule_version", &self.outcome_rule_version)
            .field(
                "interval_algorithm_version",
                &self.interval_algorithm_version,
            )
            .field("guided_exposures", &self.guided_exposures)
            .field("guided_completions", &self.guided_completions)
            .field("compact_exposures", &self.compact_exposures)
            .field("compact_completions", &self.compact_completions)
            .field("guardrail_counts", &self.guardrail_counts)
            .field("effect_point", &self.effect_point)
            .field("effect_lower", &self.effect_lower)
            .field("effect_upper", &self.effect_upper)
            .field("decision", &self.decision)
            .field("decision_reason", &self.decision_reason)
            .finish()
    }
}

/// PostgreSQL implementation of immutable analysis-snapshot persist and cutoff replay.
#[derive(Clone)]
pub(crate) struct SqlxAnalysisSnapshotRepository {
    pool: PgPool,
}

impl SqlxAnalysisSnapshotRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Persist or replay inside a caller-owned connection/transaction.
    pub(crate) async fn persist_on(
        &self,
        connection: &mut PgConnection,
        command: PersistAnalysisSnapshot,
    ) -> Result<PersistAnalysisSnapshotOutcome, AnalysisSnapshotRepositoryError> {
        match insert_analysis_snapshot(connection, &command).await {
            Ok(Some(stored)) => Ok(PersistAnalysisSnapshotOutcome::Inserted(stored)),
            Ok(None) => {
                let existing = load_by_cutoff(connection, command.analysis_cutoff)
                    .await?
                    .ok_or(AnalysisSnapshotRepositoryError::CorruptStoredState)?;
                Ok(PersistAnalysisSnapshotOutcome::AlreadyPresent(existing))
            }
            // Unique/check/FK failures abort the current PostgreSQL transaction.
            Err(error) => Err(error),
        }
    }

    /// Persist or replay in a repository-owned transaction.
    pub(crate) async fn persist(
        &self,
        command: PersistAnalysisSnapshot,
    ) -> Result<PersistAnalysisSnapshotOutcome, AnalysisSnapshotRepositoryError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| AnalysisSnapshotRepositoryError::Unavailable)?;
        let outcome = self.persist_on(&mut transaction, command).await?;
        transaction
            .commit()
            .await
            .map_err(|_| AnalysisSnapshotRepositoryError::Unavailable)?;
        Ok(outcome)
    }

    /// Load the immutable snapshot for the reviewed layout experiment at `cutoff`.
    pub(crate) async fn load_language_profile_onboarding_snapshot(
        &self,
        analysis_cutoff: ServerInstant,
    ) -> Result<Option<ExperimentAnalysisSnapshot>, AnalysisSnapshotRepositoryError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| AnalysisSnapshotRepositoryError::Unavailable)?;
        load_by_cutoff(connection.as_mut(), analysis_cutoff).await
    }

    /// Distinct inherent entry for the T176 read adapter (avoids colliding with the
    /// application-port trait method of the same name).
    pub(crate) async fn load_persisted_snapshot(
        &self,
        analysis_cutoff: ServerInstant,
    ) -> Result<Option<ExperimentAnalysisSnapshot>, AnalysisSnapshotRepositoryError> {
        self.load_language_profile_onboarding_snapshot(analysis_cutoff)
            .await
    }
}

async fn insert_analysis_snapshot(
    connection: &mut PgConnection,
    command: &PersistAnalysisSnapshot,
) -> Result<Option<ExperimentAnalysisSnapshot>, AnalysisSnapshotRepositoryError> {
    let watermark = command.input_watermark.to_json_string()?;
    let guardrails = command.guardrail_counts.to_json_string()?;
    let result = sqlx::query(
        "INSERT INTO onboarding.experiment_analysis_snapshots(
                analysis_snapshot_id, experiment_id, experiment_version, analysis_cutoff,
                configuration_digest, input_watermark, outcome_rule_version,
                interval_algorithm_version, guided_exposures, guided_completions,
                compact_exposures, compact_completions, guardrail_counts,
                effect_point, effect_lower, effect_upper, decision, decision_reason,
                created_at, expires_at)
             SELECT pg_catalog.gen_random_uuid(), $1, $2,
                    TIMESTAMPTZ 'epoch' + $3 * INTERVAL '1 microsecond',
                    $4, $5::jsonb, $6, $7, $8, $9, $10, $11, $12::jsonb,
                    $13::numeric, $14::numeric, $15::numeric, $16, $17,
                    clock.created_at,
                    clock.created_at + ($18 * INTERVAL '1 day')
               FROM (SELECT pg_catalog.clock_timestamp() AS created_at) AS clock
             ON CONFLICT (experiment_id, experiment_version, analysis_cutoff) DO NOTHING
             RETURNING analysis_snapshot_id::pg_catalog.text AS analysis_snapshot_id,
                       experiment_id,
                       experiment_version,
                       (EXTRACT(EPOCH FROM analysis_cutoff) * 1000000)::bigint
                           AS analysis_cutoff_micros,
                       configuration_digest,
                       input_watermark::pg_catalog.text AS input_watermark,
                       outcome_rule_version,
                       interval_algorithm_version,
                       guided_exposures,
                       guided_completions,
                       compact_exposures,
                       compact_completions,
                       guardrail_counts::pg_catalog.text AS guardrail_counts,
                       effect_point::pg_catalog.text AS effect_point,
                       effect_lower::pg_catalog.text AS effect_lower,
                       effect_upper::pg_catalog.text AS effect_upper,
                       decision,
                       decision_reason,
                       (EXTRACT(EPOCH FROM created_at) * 1000000)::bigint AS created_at_micros,
                       (EXTRACT(EPOCH FROM expires_at) * 1000000)::bigint AS expires_at_micros",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .bind(command.analysis_cutoff.as_unix_micros())
    .bind(command.configuration_digest.as_slice())
    .bind(watermark)
    .bind(command.outcome_rule_version.as_str())
    .bind(command.interval_algorithm_version.as_str())
    .bind(command.guided_exposures)
    .bind(command.guided_completions)
    .bind(command.compact_exposures)
    .bind(command.compact_completions)
    .bind(guardrails)
    .bind(command.effect_point.as_str())
    .bind(command.effect_lower.as_str())
    .bind(command.effect_upper.as_str())
    .bind(command.decision.as_str())
    .bind(command.decision_reason.as_str())
    .bind(ANALYTICS_RETENTION_DAYS)
    .fetch_optional(&mut *connection)
    .await;

    match result {
        Ok(Some(row)) => Ok(Some(parse_analysis_snapshot(&row)?)),
        Ok(None) => Ok(None),
        Err(error) => Err(classify_write(error)),
    }
}

async fn load_by_cutoff(
    connection: &mut PgConnection,
    analysis_cutoff: ServerInstant,
) -> Result<Option<ExperimentAnalysisSnapshot>, AnalysisSnapshotRepositoryError> {
    let rows = sqlx::query(
        "SELECT analysis_snapshot_id::pg_catalog.text AS analysis_snapshot_id,
                experiment_id,
                experiment_version,
                (EXTRACT(EPOCH FROM analysis_cutoff) * 1000000)::bigint
                    AS analysis_cutoff_micros,
                configuration_digest,
                input_watermark::pg_catalog.text AS input_watermark,
                outcome_rule_version,
                interval_algorithm_version,
                guided_exposures,
                guided_completions,
                compact_exposures,
                compact_completions,
                guardrail_counts::pg_catalog.text AS guardrail_counts,
                effect_point::pg_catalog.text AS effect_point,
                effect_lower::pg_catalog.text AS effect_lower,
                effect_upper::pg_catalog.text AS effect_upper,
                decision,
                decision_reason,
                (EXTRACT(EPOCH FROM created_at) * 1000000)::bigint AS created_at_micros,
                (EXTRACT(EPOCH FROM expires_at) * 1000000)::bigint AS expires_at_micros
           FROM onboarding.experiment_analysis_snapshots
          WHERE experiment_id = $1
            AND experiment_version = $2
            AND analysis_cutoff = TIMESTAMPTZ 'epoch' + $3 * INTERVAL '1 microsecond'
          LIMIT 2",
    )
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID)
    .bind(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION)
    .bind(analysis_cutoff.as_unix_micros())
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| AnalysisSnapshotRepositoryError::Unavailable)?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => Ok(Some(parse_analysis_snapshot(row)?)),
        _ => Err(AnalysisSnapshotRepositoryError::CorruptStoredState),
    }
}

fn parse_analysis_snapshot(
    row: &PgRow,
) -> Result<ExperimentAnalysisSnapshot, AnalysisSnapshotRepositoryError> {
    let snapshot_id_text: String = row
        .try_get("analysis_snapshot_id")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let analysis_snapshot_id = parse_uuid_text(&snapshot_id_text)
        .ok_or(AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let experiment_id_text: String = row
        .try_get("experiment_id")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let experiment_id = LanguageProfileOnboardingExperimentId::try_from_stored(&experiment_id_text)
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let experiment_version_value: i32 = row
        .try_get("experiment_version")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let experiment_version =
        LanguageProfileOnboardingExperimentVersion::try_from_stored(experiment_version_value)
            .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let analysis_cutoff_micros: i64 = row
        .try_get("analysis_cutoff_micros")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let digest_bytes: Vec<u8> = row
        .try_get("configuration_digest")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let configuration_digest: [u8; 32] = digest_bytes
        .try_into()
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let watermark_text: String = row
        .try_get("input_watermark")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let watermark_json: Value = serde_json::from_str(&watermark_text)
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let input_watermark = InputWatermark::parse_json(&watermark_json)?;
    let outcome_rule_version_text: String = row
        .try_get("outcome_rule_version")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let outcome_rule_version = AnalysisRuleVersion::try_from_stored(&outcome_rule_version_text)?;
    let interval_algorithm_version_text: String = row
        .try_get("interval_algorithm_version")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let interval_algorithm_version =
        AnalysisRuleVersion::try_from_stored(&interval_algorithm_version_text)?;
    let guided_exposures: i64 = row
        .try_get("guided_exposures")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let guided_completions: i64 = row
        .try_get("guided_completions")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let compact_exposures: i64 = row
        .try_get("compact_exposures")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let compact_completions: i64 = row
        .try_get("compact_completions")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    if guided_exposures < 0
        || guided_completions < 0
        || compact_exposures < 0
        || compact_completions < 0
        || guided_completions > guided_exposures
        || compact_completions > compact_exposures
    {
        return Err(AnalysisSnapshotRepositoryError::CorruptStoredState);
    }
    let guardrail_text: String = row
        .try_get("guardrail_counts")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let guardrail_json: Value = serde_json::from_str(&guardrail_text)
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let guardrail_counts = GuardrailCounts::parse_json(&guardrail_json)?;
    let effect_point_text: String = row
        .try_get("effect_point")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let effect_lower_text: String = row
        .try_get("effect_lower")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let effect_upper_text: String = row
        .try_get("effect_upper")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let decision_text: String = row
        .try_get("decision")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let decision = AnalysisDecision::parse(&decision_text)?;
    let decision_reason_text: String = row
        .try_get("decision_reason")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let decision_reason = AnalysisDecisionReason::try_from_stored(&decision_reason_text)?;
    let created_at_micros: i64 = row
        .try_get("created_at_micros")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    let expires_at_micros: i64 = row
        .try_get("expires_at_micros")
        .map_err(|_| AnalysisSnapshotRepositoryError::CorruptStoredState)?;
    if expires_at_micros <= created_at_micros {
        return Err(AnalysisSnapshotRepositoryError::CorruptStoredState);
    }
    Ok(ExperimentAnalysisSnapshot {
        analysis_snapshot_id,
        experiment_id,
        experiment_version,
        analysis_cutoff: ServerInstant::from_unix_micros(analysis_cutoff_micros),
        configuration_digest,
        input_watermark,
        outcome_rule_version,
        interval_algorithm_version,
        guided_exposures,
        guided_completions,
        compact_exposures,
        compact_completions,
        guardrail_counts,
        effect_point: EffectDecimal::try_from_stored(&effect_point_text)?,
        effect_lower: EffectDecimal::try_from_stored(&effect_lower_text)?,
        effect_upper: EffectDecimal::try_from_stored(&effect_upper_text)?,
        decision,
        decision_reason,
        created_at: ServerInstant::from_unix_micros(created_at_micros),
        expires_at: ServerInstant::from_unix_micros(expires_at_micros),
    })
}

fn required_count(
    object: &Map<String, Value>,
    key: &str,
) -> Result<i64, AnalysisSnapshotRepositoryError> {
    object
        .get(key)
        .and_then(Value::as_i64)
        .filter(|value| *value >= 0)
        .ok_or(AnalysisSnapshotRepositoryError::CorruptStoredState)
}

fn encode_json_object(fields: &[(&str, Value)]) -> Result<String, AnalysisSnapshotRepositoryError> {
    let mut object = Map::new();
    for (key, value) in fields {
        object.insert((*key).to_owned(), value.clone());
    }
    let encoded = serde_json::to_string(&Value::Object(object))
        .map_err(|_| AnalysisSnapshotRepositoryError::InvalidInput)?;
    if encoded.len() > MAXIMUM_ENCODED_JSON_BYTES {
        return Err(AnalysisSnapshotRepositoryError::InvalidInput);
    }
    Ok(encoded)
}

fn validate_effect_decimal(value: &str) -> Result<(), ()> {
    if value.is_empty() || !value.is_ascii() {
        return Err(());
    }
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    let (integer, fraction) = match unsigned.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (unsigned, None),
    };
    if integer.is_empty()
        || !integer.bytes().all(|byte| byte.is_ascii_digit())
        || integer.len() > EFFECT_MAX_INTEGER_DIGITS
    {
        return Err(());
    }
    if integer.len() > 1 && integer.starts_with('0') {
        return Err(());
    }
    if let Some(fraction) = fraction
        && (fraction.is_empty()
            || fraction.len() > EFFECT_MAX_FRACTION_DIGITS
            || !fraction.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return Err(());
    }
    Ok(())
}

fn classify_write(error: sqlx::Error) -> AnalysisSnapshotRepositoryError {
    match &error {
        sqlx::Error::Database(database)
            if matches!(
                database.code().as_deref(),
                Some("23503" | "23505" | "23514")
            ) =>
        {
            AnalysisSnapshotRepositoryError::Conflict
        }
        _ => AnalysisSnapshotRepositoryError::Unavailable,
    }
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
    if compact.len() != 32 {
        return None;
    }
    let mut bytes = [0_u8; 16];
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
