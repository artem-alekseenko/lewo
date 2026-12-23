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
//!
//! Meaning ranks (FR-014, FR-015, DM-006): for each English search key, its
//! WordNet senses are linked to its own dictionary meanings by `wordnet-link/1`.
//! One row is stored per linked, counted sense, keyed by the meaning's
//! `concept_key`; the linked prefix over all parts of speech of the word gives
//! `prefix_rank`. Senses and meanings of different words are never compared.
//!
//! Memory (023 FR-002): units are written before meanings are read, and meaning
//! ranks are computed and stored one page of whole English keys at a time.
//! English headwords are read one page of whole keys at a time and folded into
//! the unit facts; a display form is kept only when it differs from its key
//! (024 FR-002).

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use async_trait::async_trait;

use crate::application::import_frequency::{
    FormFrequencyRow, FrequencySource, FrequencyStoreError, SenseCountRow,
};
use crate::application::import_snapshot::SnapshotDigest;
use crate::application::wordnet_link::{
    DictionaryMeaning, LINK_RULE, WordnetSense, link_senses, linked_prefix,
};
use crate::domain::frequency::{
    Placement, QueueUnit, SenseRole, UnitFacts, Zipf, build_queue as order_units,
};
use crate::domain::lexeme::LexicalCategory;
use crate::domain::normalization::{LEXEME_NORMALIZATION_RULE, normalize};
use crate::domain::provenance::SourceVersionId;

/// Version of the queue rules: units, folding and order of research R4.
pub const FREQUENCY_QUEUE_RULE: &str = "frequency-queue/1";

/// Units per storage batch.
pub const QUEUE_BATCH_ROWS: usize = 10_000;

/// English search keys per page of meanings (023 FR-001).
pub const MEANING_PAGE_KEYS: NonZeroU32 = NonZeroU32::new(1_000).unwrap();

/// English search keys per page of headwords (024 FR-002).
pub const HEADWORD_PAGE_KEYS: NonZeroU32 = NonZeroU32::new(50_000).unwrap();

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

/// One English dictionary meaning of the active version, translated or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnglishMeaning {
    /// English search key of its headword.
    pub key: String,
    /// `concept_key` of the meaning; `None` for rows without one, which are
    /// compared but never ranked.
    pub concept_key: Option<String>,
    pub category: LexicalCategory,
    pub gloss: String,
}

/// One `meaning_ranks` row: a dictionary meaning linked to a counted WordNet
/// sense of the same English word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeaningRankRow {
    pub concept_key: String,
    pub english_key: String,
    pub wordnet_sense_key: String,
    pub tag_count: u32,
    /// Place in the linked prefix of the word; `None` outside it.
    pub prefix_rank: Option<u32>,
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

    /// One page of English headwords of a dictionary version (024 FR-002): one
    /// per search key, of whole keys in byte order after `after` (from the first
    /// key when `None`), of at most `keys` keys, ordered by key in byte order.
    /// An empty page means no key is left.
    async fn headwords_page(
        &mut self,
        version: SourceVersionId,
        after: Option<&str>,
        keys: u32,
    ) -> Result<Vec<Headword>, FrequencyStoreError>;

    /// Every WordNet sense, ordered by search key and sense key.
    async fn sense_counts(&mut self) -> Result<Vec<SenseCountRow>, FrequencyStoreError>;

    /// One page of English dictionary meanings of a dictionary version (023
    /// FR-001): meanings only of search keys with WordNet senses, of whole keys
    /// in byte order after `after` (from the first key when `None`), of at most
    /// `keys` keys, ordered by search key and sense key. An empty page means no
    /// key is left.
    async fn english_meanings_page(
        &mut self,
        version: SourceVersionId,
        after: Option<&str>,
        keys: u32,
    ) -> Result<Vec<EnglishMeaning>, FrequencyStoreError>;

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

    /// Stores meaning ranks of the build written by
    /// [`replace_build`](Self::replace_build).
    async fn insert_meaning_ranks(
        &mut self,
        version: SourceVersionId,
        rows: &[MeaningRankRow],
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

/// Why no current build exists (FR-017, data-model.md "Currency").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaleBuild {
    /// No build is stored.
    NoBuild,
    /// The build belongs to a version that is not the active one.
    VersionChanged,
    /// A source digest of the build differs from the stored file, or the
    /// source is not loaded.
    SourceChanged,
    /// A rule version of the build differs from the running code.
    RuleChanged,
}

impl fmt::Display for StaleBuild {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoBuild => "no build",
            Self::VersionChanged => "dictionary version changed",
            Self::SourceChanged => "source changed",
            Self::RuleChanged => "rule changed",
        })
    }
}

/// One positioned unit of the current build, in queue order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueEntry {
    pub position: u32,
    pub key: String,
    pub display_form: String,
    pub lemma_zipf: Option<Zipf>,
    pub form_zipf: Option<Zipf>,
}

/// Why a queue read returned no units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueReadError {
    /// No current build exists.
    Stale(StaleBuild),
    Store(FrequencyStoreError),
}

impl fmt::Display for QueueReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stale(reason) => reason.fmt(f),
            Self::Store(error) => QueueBuildError::Store(*error).fmt(f),
        }
    }
}

impl std::error::Error for QueueReadError {}

impl From<FrequencyStoreError> for QueueReadError {
    fn from(error: FrequencyStoreError) -> Self {
        Self::Store(error)
    }
}

/// Builds the queue of the active dictionary version (FR-011..013, FR-017, FR-018)
/// with pages of [`MEANING_PAGE_KEYS`] keys of meanings and
/// [`HEADWORD_PAGE_KEYS`] keys of headwords.
pub async fn build_queue(store: &dyn QueueStore) -> Result<QueueBuild, QueueBuildError> {
    build_queue_paged(store, MEANING_PAGE_KEYS, HEADWORD_PAGE_KEYS).await
}

/// Builds the queue with pages of at most `page_keys` English keys of meanings
/// (023 FR-002) and `headword_page_keys` English keys of headwords (024
/// FR-002): the build row and the units are written first, and Wordfreq rows
/// and headwords are released before meaning ranks are computed and stored
/// page by page. The stored rows do not depend on either page size (024
/// FR-004).
pub async fn build_queue_paged(
    store: &dyn QueueStore,
    page_keys: NonZeroU32,
    headword_page_keys: NonZeroU32,
) -> Result<QueueBuild, QueueBuildError> {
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
    let builds_deleted = session.replace_build(&build).await?;
    // Wordfreq rows, headwords and units are dropped on return.
    let (positioned, folded) =
        write_units(session.as_mut(), version, forms, headword_page_keys).await?;
    write_meaning_ranks(session.as_mut(), version, page_keys).await?;
    session.commit().await?;
    Ok(QueueBuild {
        source_version_id: version,
        positioned,
        folded,
        builds_deleted,
        duration: started.elapsed(),
    })
}

/// Folds the headwords into the unit facts one page of at most
/// `headword_page_keys` whole keys at a time (024 FR-002), then orders and
/// stores the units of the build; returns the positioned and the folded unit
/// counts.
async fn write_units(
    session: &mut dyn QueueSession,
    version: SourceVersionId,
    forms: Vec<FormFrequencyRow>,
    headword_page_keys: NonZeroU32,
) -> Result<(u64, u64), QueueBuildError> {
    let mut facts = form_facts(forms);
    let mut displays: BTreeMap<String, String> = BTreeMap::new();
    let mut after: Option<String> = None;
    loop {
        let page = session
            .headwords_page(version, after.as_deref(), headword_page_keys.get())
            .await?;
        let Some(last) = page.last() else {
            break;
        };
        after = Some(last.key.clone());
        fold_headwords(&mut facts, &mut displays, page);
    }
    let units = order_units(&facts);
    drop(facts);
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
    Ok((positioned, folded))
}

/// Computes and stores meaning ranks one page of whole English keys at a time
/// (023 FR-002). Each page gets the WordNet senses of its own keys only, so the
/// rows of every key equal those of [`meaning_ranks`] over all meanings.
async fn write_meaning_ranks(
    session: &mut dyn QueueSession,
    version: SourceVersionId,
    page_keys: NonZeroU32,
) -> Result<(), QueueBuildError> {
    let mut senses_by_key: BTreeMap<String, Vec<SenseCountRow>> = BTreeMap::new();
    for sense in session.sense_counts().await? {
        senses_by_key
            .entry(sense.lookup_key.clone())
            .or_default()
            .push(sense);
    }
    let mut after: Option<String> = None;
    loop {
        let page = session
            .english_meanings_page(version, after.as_deref(), page_keys.get())
            .await?;
        let Some(last) = page.last() else {
            return Ok(());
        };
        after = Some(last.key.clone());
        let mut keys: Vec<&str> = page.iter().map(|meaning| meaning.key.as_str()).collect();
        keys.dedup();
        let senses: Vec<SenseCountRow> = keys
            .into_iter()
            .flat_map(|key| senses_by_key.remove(key).unwrap_or_default())
            .collect();
        let ranks = meaning_ranks(&senses, &page);
        for chunk in ranks.chunks(QUEUE_BATCH_ROWS) {
            session.insert_meaning_ranks(version, chunk).await?;
        }
    }
}

/// Meaning ranks of every English word (FR-014, FR-015, DM-006).
///
/// The senses of one search key are linked by `wordnet-link/1` to the meanings
/// of the same key only. A link to a meaning without a `concept_key` cannot be
/// stored and counts as unresolved, so it also ends the prefix. A linked sense
/// without a count has no row: its count is unknown.
#[must_use]
pub fn meaning_ranks(senses: &[SenseCountRow], meanings: &[EnglishMeaning]) -> Vec<MeaningRankRow> {
    let mut meanings_by_key: BTreeMap<&str, Vec<&EnglishMeaning>> = BTreeMap::new();
    for meaning in meanings {
        meanings_by_key
            .entry(&meaning.key)
            .or_default()
            .push(meaning);
    }
    let mut senses_by_key: BTreeMap<&str, Vec<&SenseCountRow>> = BTreeMap::new();
    for sense in senses {
        senses_by_key
            .entry(&sense.lookup_key)
            .or_default()
            .push(sense);
    }

    let mut rows = Vec::new();
    for (key, word_senses) in senses_by_key {
        let Some(word_meanings) = meanings_by_key.get(key) else {
            continue;
        };
        let wordnet: Vec<WordnetSense<'_>> = word_senses
            .iter()
            .map(|sense| WordnetSense {
                pos: &sense.pos,
                gloss: &sense.gloss,
                tag_count: sense.tag_count,
            })
            .collect();
        let dictionary: Vec<DictionaryMeaning<'_>> = word_meanings
            .iter()
            .map(|meaning| DictionaryMeaning {
                category: meaning.category,
                gloss: &meaning.gloss,
            })
            .collect();
        let links: Vec<Option<usize>> = link_senses(&wordnet, &dictionary)
            .into_iter()
            .map(|link| link.filter(|&index| word_meanings[index].concept_key.is_some()))
            .collect();
        let mut prefix_ranks: BTreeMap<usize, u32> = BTreeMap::new();
        for (rank, index) in (1..).zip(linked_prefix(&wordnet, &links)) {
            prefix_ranks.insert(index, rank);
        }
        for (index, (sense, link)) in word_senses.iter().zip(&links).enumerate() {
            let Some(tag_count) = sense.tag_count else {
                continue;
            };
            let Some(concept_key) = link.and_then(|m| word_meanings[m].concept_key.as_ref()) else {
                continue;
            };
            rows.push(MeaningRankRow {
                concept_key: concept_key.clone(),
                english_key: key.to_owned(),
                wordnet_sense_key: sense.sense_key.clone(),
                tag_count,
                prefix_rank: prefix_ranks.get(&index).copied(),
            });
        }
    }
    rows
}

/// Facts of every Wordfreq key, keyed by English search key.
fn form_facts(forms: Vec<FormFrequencyRow>) -> BTreeMap<String, UnitFacts> {
    let mut facts: BTreeMap<String, UnitFacts> = BTreeMap::new();
    for form in forms {
        facts.entry(form.lookup_key).or_default().form_zipf = Some(form.zipf);
    }
    facts
}

/// Folds one page of headwords into the unit facts and display forms, keyed by
/// English search key.
///
/// A display form is kept only when it differs from its key; a unit without one
/// displays as its key. A base word without a search key cannot be a unit, so
/// its sense counts as a meaning of its own.
fn fold_headwords(
    facts: &mut BTreeMap<String, UnitFacts>,
    displays: &mut BTreeMap<String, String>,
    headwords: Vec<Headword>,
) {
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
        if headword.display_form != headword.key {
            displays.insert(headword.key.clone(), headword.display_form);
        }
        facts.entry(headword.key).or_default().senses = senses;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        EnglishMeaning, FormFrequencyRow, Headword, MeaningRankRow, SenseCountRow, SenseRole,
        fold_headwords, form_facts, meaning_ranks,
    };
    use crate::domain::frequency::Zipf;
    use crate::domain::lexeme::LexicalCategory;
    use std::collections::BTreeMap;

    fn sense(key: &str, word: &str, pos: &str, gloss: &str, count: Option<u32>) -> SenseCountRow {
        SenseCountRow {
            sense_key: key.to_owned(),
            lookup_key: word.to_owned(),
            pos: pos.to_owned(),
            gloss: gloss.to_owned(),
            tag_count: count,
        }
    }

    fn meaning(
        word: &str,
        concept: Option<&str>,
        category: LexicalCategory,
        gloss: &str,
    ) -> EnglishMeaning {
        EnglishMeaning {
            key: word.to_owned(),
            concept_key: concept.map(str::to_owned),
            category,
            gloss: gloss.to_owned(),
        }
    }

    #[test]
    fn ranks_follow_the_linked_prefix_of_each_word() {
        use LexicalCategory::{Noun, Verb};
        let senses = [
            sense(
                "auto%1",
                "auto",
                "n",
                "a motor vehicle with four wheels; usually propelled by an engine",
                Some(8),
            ),
            sense(
                "bank%1",
                "bank",
                "n",
                "sloping land beside a body of water; \"they pulled the canoe up\"",
                Some(25),
            ),
            sense(
                "bank%2",
                "bank",
                "n",
                "a financial institution that accepts deposits",
                Some(20),
            ),
            sense(
                "bank%3",
                "bank",
                "v",
                "do business with a bank or keep an account at a bank",
                Some(22),
            ),
            sense(
                "bass%1",
                "bass",
                "n",
                "the lowest part of the musical range",
                Some(5),
            ),
            sense(
                "bass%2",
                "bass",
                "n",
                "the lean flesh of a saltwater fish of the family Serranidae",
                Some(5),
            ),
            sense(
                "bat%1",
                "bat",
                "n",
                "nocturnal mouselike mammal with forelimbs modified to form wings",
                Some(10),
            ),
            sense(
                "bat%2",
                "bat",
                "n",
                "a club used for hitting a ball in various games",
                Some(4),
            ),
            sense(
                "car%1",
                "car",
                "n",
                "a motor vehicle with four wheels; usually propelled by an engine",
                Some(70),
            ),
            sense(
                "cow%1",
                "cow",
                "n",
                "mature female of mammals of which the male is called bull",
                Some(9),
            ),
        ];
        let meanings = [
            meaning(
                "auto",
                Some("c-auto"),
                Noun,
                "a motor vehicle with four wheels and an engine",
            ),
            meaning(
                "bank",
                Some("c-shore"),
                Noun,
                "the sloping land beside a river or other body of water",
            ),
            meaning(
                "bank",
                Some("c-money"),
                Noun,
                "a financial institution that accepts deposits and lends money",
            ),
            meaning(
                "bank",
                Some("c-account"),
                Verb,
                "to keep an account at a bank",
            ),
            meaning(
                "bass",
                Some("c-low"),
                Noun,
                "the lowest part in musical harmony",
            ),
            meaning(
                "bass",
                Some("c-fish"),
                Noun,
                "an edible saltwater fish of the family Serranidae",
            ),
            meaning(
                "bat",
                Some("c-club"),
                Noun,
                "a club used for hitting the ball in cricket or baseball",
            ),
            meaning(
                "car",
                Some("c-car"),
                Noun,
                "a motor vehicle with four wheels and an engine",
            ),
            meaning(
                "cow",
                None,
                Noun,
                "a mature female of mammals of which the male is a bull",
            ),
        ];
        let row = |concept: &str, word: &str, key: &str, count, rank| MeaningRankRow {
            concept_key: concept.to_owned(),
            english_key: word.to_owned(),
            wordnet_sense_key: key.to_owned(),
            tag_count: count,
            prefix_rank: rank,
        };
        assert_eq!(
            meaning_ranks(&senses, &meanings),
            [
                row("c-auto", "auto", "auto%1", 8, Some(1)),
                row("c-shore", "bank", "bank%1", 25, Some(1)),
                row("c-money", "bank", "bank%2", 20, Some(3)),
                row("c-account", "bank", "bank%3", 22, Some(2)),
                row("c-low", "bass", "bass%1", 5, None),
                row("c-fish", "bass", "bass%2", 5, None),
                row("c-club", "bat", "bat%2", 4, None),
                row("c-car", "car", "car%1", 70, Some(1)),
            ]
        );
    }

    #[test]
    fn every_wordfreq_key_and_headword_is_a_unit_with_base_keys() {
        let forms = vec![FormFrequencyRow {
            lookup_key: "gonna".to_owned(),
            zipf: Zipf::from_hundredths(400).expect("zipf"),
        }];
        let headwords = [
            Headword {
                key: "ok".to_owned(),
                display_form: "OK".to_owned(),
                own_meaning: true,
                base_forms: Vec::new(),
            },
            Headword {
                key: "runs".to_owned(),
                display_form: "runs".to_owned(),
                own_meaning: false,
                base_forms: vec!["Run".to_owned(), "run".to_owned()],
            },
        ];
        let mut facts = form_facts(forms);
        let mut displays = BTreeMap::new();
        for page in headwords.chunks(1) {
            fold_headwords(&mut facts, &mut displays, page.to_vec());
        }
        assert_eq!(facts.len(), 3);
        assert_eq!(facts["ok"].senses, [SenseRole::OwnMeaning]);
        assert!(facts["gonna"].senses.is_empty());
        assert_eq!(
            facts["runs"].senses,
            [
                SenseRole::InflectionOf("run".to_owned()),
                SenseRole::InflectionOf("run".to_owned())
            ]
        );
        assert!(!displays.contains_key("gonna"));
        // A display form equal to its key is not kept.
        assert_eq!(
            displays,
            BTreeMap::from([("ok".to_owned(), "OK".to_owned())])
        );
    }
}
