//! Operator use case `build_queue` (feature 020 FR-011..013, FR-017, FR-018,
//! data-model.md "New tables (6009)", "Retention" and "Locks", research.md R4, R8).
//!
//! One build is one unit of work that holds the advisory lock
//! `knowledge.frequency`, so it never overlaps a frequency import. The active
//! dictionary version is read only after the lock is taken. The build stops
//! when there is no active version or a source is not loaded (FM-009).
//!
//! The queue holds one unit per English search key listed by Wordfreq or as an
//! English headword of the active version; translations never remove a unit
//! (FR-011). Folding and order are the rules of [`crate::domain::frequency`].
//! The build row records the version, both source digests and the rule
//! versions (FR-017). Builds of other versions are deleted, and a previous
//! build of the same version is replaced (FR-018).

use std::collections::BTreeMap;
use std::fmt;
use std::time::{Duration, Instant};

use async_trait::async_trait;

use crate::application::import_frequency::{
    FormFrequencyRow, FrequencySource, FrequencyStoreError,
};
use crate::application::import_snapshot::SnapshotDigest;
use crate::application::wordnet_link::LINK_RULE;
use crate::domain::frequency::{
    Placement, QueueUnit, SenseRole, UnitFacts, build_queue as order_units,
};
use crate::domain::normalization::{LEXEME_NORMALIZATION_RULE, normalize};
use crate::domain::provenance::SourceVersionId;

/// Version of the queue rules: units, folding and order of research R4.
pub const FREQUENCY_QUEUE_RULE: &str = "frequency-queue/1";

/// Units per storage batch.
pub const QUEUE_BATCH_ROWS: usize = 10_000;

/// Language whose rule gives the unit keys.
const ENGLISH: &str = "en";

/// The English dictionary senses of one search key in the active version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Headword {
    /// English search key.
    pub key: String,
    /// Display form of the headword.
    pub display_form: String,
    /// Whether at least one sense is a meaning of its own (no base word).
    pub own_meaning: bool,
    /// Distinct base words, as written, named by inflected senses.
    pub base_forms: Vec<String>,
}

/// The `frequency_builds` row of one build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildRow {
    pub source_version_id: SourceVersionId,
    pub wordfreq_digest: SnapshotDigest,
    pub wordnet_digest: SnapshotDigest,
    pub normalization_rule: &'static str,
    pub queue_rule: &'static str,
    pub link_rule: &'static str,
}

/// One `queue_units` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueUnitRow {
    pub display_form: String,
    pub unit: QueueUnit,
}

/// Opens the unit of work of one queue build.
#[async_trait]
pub trait QueueStore: Send + Sync {
    /// Starts a unit of work that holds the lock `knowledge.frequency`, then
    /// reads the active dictionary version and the stored source digests.
    async fn begin(&self) -> Result<Box<dyn QueueSession>, FrequencyStoreError>;
}

/// Unit of work of one queue build. Dropping it without
/// [`commit`](Self::commit) discards every change.
#[async_trait]
pub trait QueueSession: Send {
    /// Active dictionary version, read under the lock.
    fn active_version(&self) -> Option<SourceVersionId>;

    /// Digest of the stored file of a source, read under the lock.
    fn source_digest(&self, source: FrequencySource) -> Option<SnapshotDigest>;

    /// Every Wordfreq row.
    async fn form_frequencies(&mut self) -> Result<Vec<FormFrequencyRow>, FrequencyStoreError>;

    /// English headwords of a dictionary version, one per search key.
    async fn headwords(
        &mut self,
        version: SourceVersionId,
    ) -> Result<Vec<Headword>, FrequencyStoreError>;

    /// Deletes the builds of other versions and the previous build of this
    /// version, then writes the build row. Returns the builds of other versions
    /// deleted.
    async fn replace_build(&mut self, build: &BuildRow) -> Result<u64, FrequencyStoreError>;

    /// Stores units of the build written by [`replace_build`](Self::replace_build).
    async fn insert_units(
        &mut self,
        version: SourceVersionId,
        rows: &[QueueUnitRow],
    ) -> Result<(), FrequencyStoreError>;

    async fn commit(self: Box<Self>) -> Result<(), FrequencyStoreError>;
}

/// Result of a committed build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueBuild {
    pub source_version_id: SourceVersionId,
    /// Units with a position.
    pub positioned: u64,
    /// Units folded into a lemma.
    pub folded: u64,
    /// Builds of other versions deleted.
    pub builds_deleted: u64,
    pub duration: Duration,
}

/// Why a build failed. Every variant changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueBuildError {
    /// The dictionary has no active version.
    NoActiveVersion,
    /// A frequency source is not loaded (FM-009).
    SourceNotLoaded(FrequencySource),
    Store(FrequencyStoreError),
}

impl fmt::Display for QueueBuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoActiveVersion => write!(f, "no active dictionary version"),
            Self::SourceNotLoaded(source) => write!(f, "source not loaded: {}", source.as_str()),
            Self::Store(FrequencyStoreError::RowRejected) => {
                write!(f, "a queue row violates a table constraint")
            }
            Self::Store(FrequencyStoreError::Unavailable) => write!(f, "database unavailable"),
        }
    }
}

impl std::error::Error for QueueBuildError {}

impl From<FrequencyStoreError> for QueueBuildError {
    fn from(error: FrequencyStoreError) -> Self {
        Self::Store(error)
    }
}

/// Builds the queue of the active dictionary version (FR-011..013, FR-017, FR-018).
pub async fn build_queue(store: &dyn QueueStore) -> Result<QueueBuild, QueueBuildError> {
    let started = Instant::now();
    let mut session = store.begin().await?;
    let version = session
        .active_version()
        .ok_or(QueueBuildError::NoActiveVersion)?;
    let digest = |source| {
        session
            .source_digest(source)
            .ok_or(QueueBuildError::SourceNotLoaded(source))
    };
    let build = BuildRow {
        source_version_id: version,
        wordfreq_digest: digest(FrequencySource::WordfreqEn)?,
        wordnet_digest: digest(FrequencySource::Wordnet3)?,
        normalization_rule: LEXEME_NORMALIZATION_RULE,
        queue_rule: FREQUENCY_QUEUE_RULE,
        link_rule: LINK_RULE,
    };

    let forms = session.form_frequencies().await?;
    let headwords = session.headwords(version).await?;
    let (facts, mut displays) = unit_facts(forms, headwords);
    let units = order_units(&facts);

    let builds_deleted = session.replace_build(&build).await?;
    let mut positioned = 0;
    let mut folded = 0;
    for chunk in units.chunks(QUEUE_BATCH_ROWS) {
        let rows: Vec<QueueUnitRow> = chunk
            .iter()
            .map(|unit| QueueUnitRow {
                display_form: displays
                    .remove(&unit.key)
                    .unwrap_or_else(|| unit.key.clone()),
                unit: unit.clone(),
            })
            .collect();
        session.insert_units(version, &rows).await?;
        for row in &rows {
            match row.unit.placement {
                Placement::Position(_) => positioned += 1,
                Placement::FoldedInto(_) => folded += 1,
            }
        }
    }
    session.commit().await?;
    Ok(QueueBuild {
        source_version_id: version,
        positioned,
        folded,
        builds_deleted,
        duration: started.elapsed(),
    })
}

/// Facts and display forms of every unit, keyed by English search key.
///
/// A Wordfreq key without a headword displays as its key. A base word without a
/// search key cannot be a unit, so its sense counts as a meaning of its own.
fn unit_facts(
    forms: Vec<FormFrequencyRow>,
    headwords: Vec<Headword>,
) -> (BTreeMap<String, UnitFacts>, BTreeMap<String, String>) {
    let mut facts: BTreeMap<String, UnitFacts> = BTreeMap::new();
    let mut displays: BTreeMap<String, String> = BTreeMap::new();
    for form in forms {
        facts.entry(form.lookup_key).or_default().form_zipf = Some(form.zipf);
    }
    for headword in headwords {
        let mut senses = Vec::with_capacity(headword.base_forms.len() + 1);
        if headword.own_meaning {
            senses.push(SenseRole::OwnMeaning);
        }
        for base in &headword.base_forms {
            senses.push(match normalize(ENGLISH, base) {
                Ok(normalized) => SenseRole::InflectionOf(normalized.key().to_owned()),
                Err(_) => SenseRole::OwnMeaning,
            });
        }
        facts.entry(headword.key.clone()).or_default().senses = senses;
        displays.insert(headword.key, headword.display_form);
    }
    (facts, displays)
}

#[cfg(test)]
mod tests {
    use super::{FormFrequencyRow, Headword, SenseRole, unit_facts};
    use crate::domain::frequency::Zipf;

    #[test]
    fn every_wordfreq_key_and_headword_is_a_unit_with_base_keys() {
        let forms = vec![FormFrequencyRow {
            lookup_key: "gonna".to_owned(),
            zipf: Zipf::from_hundredths(400).expect("zipf"),
        }];
        let headwords = vec![Headword {
            key: "runs".to_owned(),
            display_form: "runs".to_owned(),
            own_meaning: false,
            base_forms: vec!["Run".to_owned(), "run".to_owned()],
        }];
        let (facts, displays) = unit_facts(forms, headwords);
        assert_eq!(facts.len(), 2);
        assert!(facts["gonna"].senses.is_empty());
        assert_eq!(
            facts["runs"].senses,
            [
                SenseRole::InflectionOf("run".to_owned()),
                SenseRole::InflectionOf("run".to_owned())
            ]
        );
        assert!(!displays.contains_key("gonna"));
    }
}
