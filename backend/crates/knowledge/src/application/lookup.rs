//! Use case `lookup` (ADR 0003 section 3, research R6, FR-002, FR-003, FR-004,
//! FM-008, FM-009, FM-010, FM-013).
//!
//! 1. Normalize the form and read L2 for its lookup key.
//! 2. L2 answers only when L1 shows that every enabled source supporting the typed
//!    language, at its active version, was already asked for this key for every
//!    requested language it supports (feature 021 ADR 0001). Stored meanings alone
//!    do not decide: another form's lookup may have stored them.
//! 3. Otherwise ask each such source, in registry order, for the requested languages
//!    it supports and has no such record for. Each call is under the quota guard
//!    and a [`SOURCE_TIMEOUT`]. A refused, failed or timed-out source is skipped and stores nothing. Every
//!    call or quota skip, and the quota used ratio of a metered source, is reported
//!    to [`LookupTelemetry`].
//! 4. In one transaction holding an advisory lock on the key: drop answers of
//!    sources that L1 now shows as already asked, reread L2, combine under
//!    `knowledge-combining/1`, upsert on natural keys with provenance and write
//!    one L1 record per remaining source. Concurrent lookups of one key therefore
//!    store one result and reuse its identifiers.
//! 5. Reread the committed rows and return them, never raw source answers.
//! 6. When no meaning of the typed form has a translation, repeat the steps for the
//!    base words that a local source names for it (`things` → `thing`). The first one
//!    with a native-language translation is returned joined with the typed form's own
//!    meanings, which leave out its structural notes (feature 028 FR-001, FR-003).
//! 7. When no base word has a native-language translation, repeat the steps for the
//!    full words that a local source names for the typed form (`tarp` → `tarpaulin`,
//!    feature 025 FR-004). The first one whose joined list has one is returned:
//!    the full word's meanings, then the typed form's own meanings without the link
//!    senses (FR-005). A failed or slow read of the links names none (FM-001).
//! 8. When neither gave a native-language translation, step 7 is repeated for the full
//!    words of each base word (`tarps` → `tarp` → `tarpaulin`); the joined list then
//!    holds the base word's own meanings after those of the full word.
//!
//! Steps 6 to 8 stop at the first result with a native-language translation. A result
//! that serves the user better only through other languages does not stop them; the
//! first such result is served when no step finds a native-language translation.
//!
//! The result holds at most [`MAX_MEANINGS`] meanings. Meanings that miss fewer
//! requested languages come first, then those with a native-language translation, then,
//! for an English word with a current frequency build, those in the linked prefix of
//! that word by rank (feature 020 FR-016), then by support count and source order.
//! Within each language the preselected sense is the first by support count, then
//! source order.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use shared_kernel::ServerInstant;

use super::combine::{
    CombinedConcept, CombinedSense, ExistingConcept, KNOWLEDGE_COMBINING_RULE, MatchKey,
    SenseSupport, SourceContribution, SourceSenseRef, combine,
};
use super::form_note::is_structural_note;
use super::join_result::{JoinGroups, join_result};
use super::ports::quota::{QuotaGrant, QuotaGuard};
use super::ports::source::{
    FormLink, FormLinkKind, KnowledgeSource, PrivacyClass, QuotaUnit, SourceAnswer, SourceError,
    SourceRequest,
};
use super::ports::store::{
    KnowledgeStoreError, LexemeRecord, LookupOutcome, LookupRecord, LookupSession, LookupStore,
    SourceQuery, StoredSense,
};
use super::ports::telemetry::{LookupTelemetry, NoLookupTelemetry, SourceCallOutcome};
use super::registry::SourceRegistry;
use crate::domain::concept::ConceptId;
use crate::domain::language::LanguageTag;
use crate::domain::lexeme::{LexicalCategory, SubjectType};
use crate::domain::normalization::{
    LEXEME_NORMALIZATION_RULE, NormalizationError, NormalizedForm, lookup_key, normalize,
};
use crate::domain::provenance::{Licence, ProvenanceEntry, RuleVersion, RuleVersions, SourceId};
use crate::domain::sense::{Gloss, SenseId, SenseStatus};

/// Time a source may take to answer before it is skipped (FM-010).
pub const SOURCE_TIMEOUT: Duration = Duration::from_secs(2);

/// Base words tried for one inflected form.
const MAX_BASE_FORMS: usize = 3;

/// Full words tried for one form (feature 025 FR-004).
const MAX_FULL_WORDS: usize = 3;

/// Attempts to store one answer before the lookup fails.
const STORE_ATTEMPTS: usize = 3;

/// The only language whose words have frequency ranks (feature 020 FR-016).
const ENGLISH: &str = "en";

/// Maximum number of meanings in a result (FR-002).
pub const MAX_MEANINGS: usize = 20;

/// One lookup of a typed form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupRequest {
    /// Language the form was typed in.
    pub language: LanguageTag,
    /// The form as typed; normalized by `lexeme-normalization/1`.
    pub form: String,
    /// Native language of the user; it gives the display cue.
    pub native_language: LanguageTag,
    /// Languages of the set. The typed language is not a translation target.
    pub requested_languages: Vec<LanguageTag>,
}

/// One served sense with its provenance, which carries the attribution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SenseView {
    pub sense_id: SenseId,
    pub language: LanguageTag,
    pub display_form: String,
    pub status: SenseStatus,
    pub provenance: Vec<ProvenanceEntry>,
}

/// Display cue of a meaning (FR-002).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cue {
    /// The preselected native-language translation.
    Native { language: LanguageTag, text: String },
    /// The English gloss, when the native language is the typed language or has
    /// no translation.
    Gloss(Gloss),
}

/// One meaning: a concept reached by the typed form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meaning {
    pub concept_id: ConceptId,
    pub subject_type: SubjectType,
    pub category: Option<LexicalCategory>,
    /// The typed language's sense.
    pub typed: SenseView,
    pub cue: Cue,
    pub gloss_en: Gloss,
    /// Senses per requested language, preferred first.
    pub translations: BTreeMap<LanguageTag, Vec<SenseView>>,
    pub preselected: BTreeMap<LanguageTag, SenseId>,
    pub missing_languages: Vec<LanguageTag>,
    /// Number of independent sources confirming any sense of the concept.
    pub support_count: usize,
}

/// Result of a lookup (contract `LookupResult`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupResult {
    pub outcome: LookupOutcome,
    pub meanings: Vec<Meaning>,
}

/// Why a lookup failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookupError {
    /// The typed form fails `lexeme-normalization/1`.
    InvalidForm(NormalizationError),
    /// The request names no language other than the typed one.
    NoTargetLanguage,
    /// The knowledge store failed (FM-014).
    Store(KnowledgeStoreError),
}

impl From<KnowledgeStoreError> for LookupError {
    fn from(error: KnowledgeStoreError) -> Self {
        Self::Store(error)
    }
}

/// Provenance fields shared by every record one source confirms in this lookup.
struct SourceStamp {
    declaration_version: u32,
    licence: Licence,
    rules: RuleVersions,
}

/// Looks up `request` storage-first (ADR 0003 section 3) without telemetry.
pub async fn lookup<Q: QuotaGuard>(
    store: &dyn LookupStore,
    quota: &Q,
    registry: &SourceRegistry,
    request: &LookupRequest,
) -> Result<LookupResult, LookupError> {
    lookup_observed(store, quota, registry, &NoLookupTelemetry, request).await
}

/// Looks up `request` storage-first and reports source calls to `telemetry`.
pub async fn lookup_observed<Q: QuotaGuard>(
    store: &dyn LookupStore,
    quota: &Q,
    registry: &SourceRegistry,
    telemetry: &dyn LookupTelemetry,
    request: &LookupRequest,
) -> Result<LookupResult, LookupError> {
    let typed = lookup_form(store, quota, registry, telemetry, request).await?;
    let reached = translated(&typed, request);
    if typed.outcome == LookupOutcome::SourceUnavailable || reached == Translated::ForUser {
        return Ok(typed);
    }
    // One read gives the base words and full words of the typed form (028 FR-007).
    let links = form_links(registry, request).await?;
    let own = own_meanings(&typed, &links);
    // The first result that serves the user better without a native-language
    // translation is served only when no later step finds one (feature 025 FR-004).
    let mut better = None;
    let mut bases = Vec::new();
    for base in linked_words(&links, FormLinkKind::Inflection, MAX_BASE_FORMS) {
        let base_request = LookupRequest {
            form: base,
            ..request.clone()
        };
        let result = lookup_form(store, quota, registry, telemetry, &base_request).await?;
        if serves_natively(&result, &base_request, reached, &mut better) {
            let groups = JoinGroups {
                answered: &result,
                led: None,
                earlier: None,
                own: &own,
            };
            return Ok(join_result(request, &groups));
        }
        bases.push((base_request, result));
    }
    // The typed form first, then each base word (feature 025 FR-004).
    let found = through_full_words(
        store,
        quota,
        registry,
        telemetry,
        (request, &typed, &links),
        reached,
        &mut better,
    );
    if let Some(joined) = found.await? {
        return Ok(joined);
    }
    for (base_request, result) in &bases {
        let base_links = form_links(registry, base_request).await?;
        let found = through_full_words(
            store,
            quota,
            registry,
            telemetry,
            (base_request, result, &base_links),
            reached,
            &mut better,
        );
        if let Some(joined) = found.await? {
            return Ok(joined);
        }
    }
    Ok(better.unwrap_or(typed))
}

/// The meanings of `result` that are not structural notes of a form with these
/// `links` (028 FR-002, FR-003).
fn own_meanings(result: &LookupResult, links: &[FormLink]) -> LookupResult {
    LookupResult {
        outcome: result.outcome,
        meanings: result
            .meanings
            .iter()
            .filter(|meaning| {
                !is_structural_note(&meaning.gloss_en, !meaning.translations.is_empty(), links)
            })
            .cloned()
            .collect(),
    }
}

/// The words of `links` of this `kind` in link order without repeats, at most `limit`.
fn linked_words(links: &[FormLink], kind: FormLinkKind, limit: usize) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for link in links.iter().filter(|link| link.kind == kind) {
        if !words.contains(&link.word) {
            words.push(link.word.clone());
        }
    }
    words.truncate(limit);
    words
}

/// Whether `result` has a native-language translation. Otherwise it is kept in
/// `better` when it is the first result that serves the user better than `reached`,
/// the typed form's own result.
fn serves_natively(
    result: &LookupResult,
    request: &LookupRequest,
    reached: Translated,
    better: &mut Option<LookupResult>,
) -> bool {
    let level = translated(result, request);
    if level == Translated::ForUser {
        return true;
    }
    if level > reached && better.is_none() {
        *better = Some(result.clone());
    }
    false
}

/// The first joined list through a full word of `form` with a native-language
/// translation (feature 025 FR-004, FR-005); a joined list that only serves the user
/// better than `reached` goes to `better` as [`serves_natively`] states. `leading`
/// holds `form`, its result and its links: the typed form or one of its base words.
async fn through_full_words<Q: QuotaGuard>(
    store: &dyn LookupStore,
    quota: &Q,
    registry: &SourceRegistry,
    telemetry: &dyn LookupTelemetry,
    leading: (&LookupRequest, &LookupResult, &[FormLink]),
    reached: Translated,
    better: &mut Option<LookupResult>,
) -> Result<Option<LookupResult>, LookupError> {
    let (form, result, links) = leading;
    for full_word in linked_words(links, FormLinkKind::Alternative, MAX_FULL_WORDS) {
        let full_request = LookupRequest {
            form: full_word,
            ..form.clone()
        };
        let found = lookup_form(store, quota, registry, telemetry, &full_request).await?;
        let joined = join(form, found, result, links);
        if serves_natively(&joined, form, reached, better) {
            return Ok(Some(joined));
        }
    }
    Ok(None)
}

/// Links of a form to its base words and full words. Each kind comes from the first
/// local source that names any link of that kind (feature 025 FR-004). A failed or
/// slow source names none (FM-001).
async fn form_links(
    registry: &SourceRegistry,
    request: &LookupRequest,
) -> Result<Vec<FormLink>, LookupError> {
    let language = &request.language;
    let form = normalize(language.as_str(), &request.form).map_err(LookupError::InvalidForm)?;
    let kinds = [FormLinkKind::Inflection, FormLinkKind::Alternative];
    let mut links: Vec<FormLink> = Vec::new();
    for source in registry.sources() {
        if source.declaration().privacy_class != PrivacyClass::Local {
            continue;
        }
        let call = source.form_links(language, form.key());
        let Ok(Ok(named)) = tokio::time::timeout(SOURCE_TIMEOUT, call).await else {
            continue;
        };
        for kind in kinds {
            if !links.iter().any(|link| link.kind == kind) {
                links.extend(named.iter().filter(|link| link.kind == kind).cloned());
            }
        }
        if kinds
            .iter()
            .all(|kind| links.iter().any(|link| link.kind == *kind))
        {
            break;
        }
    }
    Ok(links)
}

/// The full word's meanings, then the typed form's own meanings without its senses
/// that link to a full word and without concepts already listed (feature 025
/// FR-005). At most [`MAX_MEANINGS`]: the last meanings of the full word are left out
/// first, but one stays. The outcome is computed from the joined list.
fn join(
    request: &LookupRequest,
    full: LookupResult,
    typed: &LookupResult,
    links: &[FormLink],
) -> LookupResult {
    let own: Vec<&Meaning> = typed
        .meanings
        .iter()
        .filter(|meaning| {
            !links.iter().any(|link| {
                link.kind == FormLinkKind::Alternative && link.gloss == meaning.gloss_en
            })
        })
        .filter(|meaning| {
            !full
                .meanings
                .iter()
                .any(|other| other.concept_id == meaning.concept_id)
        })
        .collect();
    let mut meanings = full.meanings;
    meanings.truncate(MAX_MEANINGS.saturating_sub(own.len()).max(1));
    meanings.extend(own.into_iter().cloned());
    meanings.truncate(MAX_MEANINGS);
    let failed = full.outcome == LookupOutcome::SourceUnavailable
        || typed.outcome == LookupOutcome::SourceUnavailable;
    LookupResult {
        outcome: outcome(&meanings, &targets(request), failed),
        meanings,
    }
}

/// How well the translations of a result serve the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Translated {
    No,
    /// Only into languages other than the native one.
    Partly,
    /// Into the native language, or into any language when the form is native.
    ForUser,
}

fn translated(result: &LookupResult, request: &LookupRequest) -> Translated {
    let native = &request.native_language;
    let has = |wanted: &dyn Fn(&Meaning) -> bool| result.meanings.iter().any(wanted);
    if !has(&|meaning| !meaning.translations.is_empty()) {
        Translated::No
    } else if *native == request.language || has(&|m| m.translations.contains_key(native)) {
        Translated::ForUser
    } else {
        Translated::Partly
    }
}

/// Steps 1 to 5 of the module description for one form.
async fn lookup_form<Q: QuotaGuard>(
    store: &dyn LookupStore,
    quota: &Q,
    registry: &SourceRegistry,
    telemetry: &dyn LookupTelemetry,
    request: &LookupRequest,
) -> Result<LookupResult, LookupError> {
    let language = &request.language;
    let form = normalize(language.as_str(), &request.form).map_err(LookupError::InvalidForm)?;
    let targets = targets(request);
    if targets.is_empty() {
        return Err(LookupError::NoTargetLanguage);
    }
    let rank = |id: &SourceId| {
        registry
            .sources()
            .iter()
            .position(|source| source.declaration().source_id == *id)
            .unwrap_or(usize::MAX)
    };

    let stored = store.read(language, &form).await?;
    let ranks = meaning_ranks(store, request, &form, &stored).await?;
    let unrecorded = unasked(store, registry, language, &form, &targets).await?;
    let missing: Vec<LanguageTag> = targets
        .iter()
        .filter(|target| {
            unrecorded
                .iter()
                .any(|query| query.languages.contains(target))
        })
        .cloned()
        .collect();
    if missing.is_empty() {
        return Ok(finish(
            request, &form, &targets, &stored, &ranks, &rank, false,
        ));
    }

    let question = SourceQuestion {
        language,
        form: &form,
        targets: &targets,
        missing: &missing,
        per_source: Some(&unrecorded),
    };
    let pass = ask_sources(store, quota, registry, telemetry, &question).await?;
    let (stored, ranks) = if pass.answered {
        let stored = store.read(language, &form).await?;
        let ranks = meaning_ranks(store, request, &form, &stored).await?;
        (stored, ranks)
    } else {
        (stored, ranks)
    };
    Ok(finish(
        request,
        &form,
        &targets,
        &stored,
        &ranks,
        &rank,
        pass.failed,
    ))
}

/// For each enabled source that supports `language`, the `targets` it supports
/// and has no L1 record for at its active version for this key, in `targets`
/// order (feature 021 ADR 0001). Sources without such a target are left out.
/// Stored meanings do not count: a lookup of another form may have stored them
/// without asking for this key.
async fn unasked(
    store: &dyn LookupStore,
    registry: &SourceRegistry,
    language: &LanguageTag,
    form: &NormalizedForm,
    targets: &[LanguageTag],
) -> Result<Vec<SourceQuery>, LookupError> {
    let mut unrecorded = Vec::new();
    for source in registry.sources() {
        let declaration = source.declaration();
        let supports = |tag: &LanguageTag| declaration.languages.iter().any(|l| l == tag.as_str());
        if !supports(language) {
            continue;
        }
        let mut languages = Vec::new();
        for target in targets.iter().filter(|target| supports(target)) {
            let query = SourceQuery {
                source_id: declaration.source_id.clone(),
                languages: vec![target.clone()],
            };
            let answered = store
                .answered_sources(language, form.key(), &[query])
                .await?;
            if answered.is_empty() {
                languages.push(target.clone());
            }
        }
        if !languages.is_empty() {
            unrecorded.push(SourceQuery {
                source_id: declaration.source_id.clone(),
                languages,
            });
        }
    }
    Ok(unrecorded)
}

/// Prefix ranks of the meanings of an English word whose `meaning_ranks` row
/// belongs to that word (feature 020 FR-016). The form is the typed word or the
/// base word being looked up. Other languages are never ranked.
async fn meaning_ranks(
    store: &dyn LookupStore,
    request: &LookupRequest,
    form: &NormalizedForm,
    stored: &[StoredSense],
) -> Result<BTreeMap<ConceptId, u32>, LookupError> {
    if request.language.as_str() != ENGLISH {
        return Ok(BTreeMap::new());
    }
    Ok(store.meaning_ranks(form.key(), stored).await?)
}

/// What the sources are asked about one form.
pub(super) struct SourceQuestion<'a> {
    pub(super) language: &'a LanguageTag,
    pub(super) form: &'a NormalizedForm,
    /// Languages whose stored senses take part in combining, with `language`.
    pub(super) targets: &'a [LanguageTag],
    /// The `targets` that the sources are asked for: those without an L1 record of
    /// a source for a lookup, those the concept has no sense in for `fill_missing`.
    pub(super) missing: &'a [LanguageTag],
    /// For a lookup, the languages each source is asked for: those it supports and
    /// has no L1 record for (feature 021 ADR 0001). A source not listed is not
    /// asked. `None` asks each source for the `missing` languages it supports.
    pub(super) per_source: Option<&'a [SourceQuery]>,
}

/// What one run of [`ask_sources`] did.
pub(super) struct SourcePass {
    /// A source answered now, or L1 shows that it had already answered. A concurrent
    /// lookup may have stored that answer after the caller's read, so the caller
    /// rereads the knowledge base.
    pub(super) answered: bool,
    /// A needed source gave no answer (FM-008, FM-010).
    pub(super) failed: bool,
}

/// Steps 3 and 4 of the module description: asks the registry sources for the
/// missing languages and stores the combined answers with provenance and L1 records.
/// When a source version is replaced after its answer, nothing is stored and the
/// sources are asked again at their new versions (FM-012). A deadlock with another
/// lookup also stores nothing and is repeated.
pub(super) async fn ask_sources<Q: QuotaGuard>(
    store: &dyn LookupStore,
    quota: &Q,
    registry: &SourceRegistry,
    telemetry: &dyn LookupTelemetry,
    question: &SourceQuestion<'_>,
) -> Result<SourcePass, KnowledgeStoreError> {
    for _ in 1..STORE_ATTEMPTS {
        match ask_sources_once(store, quota, registry, telemetry, question).await {
            Err(KnowledgeStoreError::SourceVersionReplaced | KnowledgeStoreError::Deadlock) => {}
            pass => return pass,
        }
    }
    ask_sources_once(store, quota, registry, telemetry, question).await
}

async fn ask_sources_once<Q: QuotaGuard>(
    store: &dyn LookupStore,
    quota: &Q,
    registry: &SourceRegistry,
    telemetry: &dyn LookupTelemetry,
    question: &SourceQuestion<'_>,
) -> Result<SourcePass, KnowledgeStoreError> {
    let &SourceQuestion {
        language,
        form,
        targets,
        missing,
        per_source,
    } = question;
    // Each source is asked only for the missing languages it supports and, for a
    // lookup, has no L1 record for. A source whose active-version L1 records
    // already cover them has no more data, so the knowledge base answers when this
    // holds for every such source.
    let mut plan: Vec<(&dyn KnowledgeSource, SourceQuery)> = Vec::new();
    for source in registry.sources() {
        let declaration = source.declaration();
        let supports = |tag: &LanguageTag| declaration.languages.iter().any(|l| l == tag.as_str());
        let asked: Vec<LanguageTag> = match per_source {
            Some(queries) => queries
                .iter()
                .find(|query| query.source_id == declaration.source_id)
                .map(|query| query.languages.clone())
                .unwrap_or_default(),
            None => missing.iter().filter(|t| supports(t)).cloned().collect(),
        };
        if supports(language) && !asked.is_empty() {
            let query = SourceQuery {
                source_id: declaration.source_id.clone(),
                languages: asked,
            };
            plan.push((source.as_ref(), query));
        }
    }
    let queries: Vec<SourceQuery> = plan.iter().map(|(_, query)| query.clone()).collect();
    let answered = store
        .answered_sources(language, form.key(), &queries)
        .await?;

    let mut contributions = Vec::new();
    let mut records: Vec<(SourceId, LookupRecord)> = Vec::new();
    let mut stamps: HashMap<SourceId, SourceStamp> = HashMap::new();
    let mut failed = false;
    for (
        source,
        SourceQuery {
            source_id,
            languages: asked,
        },
    ) in plan
    {
        if answered.contains(&source_id) {
            continue;
        }
        let declaration = source.declaration();
        let Ok(mapping) = RuleVersion::parse(source.mapping_rule()) else {
            continue;
        };
        let source_request = SourceRequest {
            language: language.clone(),
            lookup_key: form.key().to_owned(),
            target_languages: asked.clone(),
        };
        let answer = match guarded_call(quota, telemetry, source, &source_request).await {
            Ok(Some(answer)) => answer,
            Ok(None) => continue,
            Err(()) => {
                failed = true;
                continue;
            }
        };
        records.push((
            source_id.clone(),
            LookupRecord {
                source_version_id: answer.source_version_id,
                language: language.clone(),
                lookup_key: form.key().to_owned(),
                outcome: source_outcome(&answer, &asked),
                requested_languages: asked,
            },
        ));
        stamps.insert(
            source_id.clone(),
            SourceStamp {
                declaration_version: declaration.declaration_version,
                licence: declaration.licence.clone(),
                rules: RuleVersions {
                    normalization: rule(LEXEME_NORMALIZATION_RULE),
                    mapping,
                    combining: rule(KNOWLEDGE_COMBINING_RULE),
                },
            },
        );
        contributions.push(SourceContribution { source_id, answer });
    }
    if contributions.is_empty() {
        return Ok(SourcePass {
            answered: !answered.is_empty(),
            failed,
        });
    }

    let mut session = store.begin(language, form.key()).await?;
    // A concurrent lookup of this key may have stored the same source answers
    // while this one waited for the lock. Those answers are dropped, so the key
    // keeps one stored result; answers for languages still uncovered are kept.
    let queries: Vec<SourceQuery> = records
        .iter()
        .map(|(source_id, record)| SourceQuery {
            source_id: source_id.clone(),
            languages: record.requested_languages.clone(),
        })
        .collect();
    let done = session
        .answered_sources(language, form.key(), &queries)
        .await?;
    records.retain(|(source_id, _)| !done.contains(source_id));
    contributions.retain(|contribution| !done.contains(&contribution.source_id));
    // The session is consumed on every branch, so the lock and its connection are
    // released before the caller's reread takes another connection.
    if contributions.is_empty() {
        session.rollback().await?;
    } else {
        let fresh = session.read(language, form).await?;
        let known: Vec<LanguageTag> = std::iter::once(language.clone())
            .chain(targets.iter().cloned())
            .collect();
        let combined = combine(
            language,
            missing,
            &existing_concepts(&fresh, &known),
            &contributions,
        );
        let now = session.now();
        store_concepts(session.as_mut(), &combined.concepts, &fresh, &stamps, now).await?;
        for (_, record) in &records {
            session.record_lookup(record).await?;
        }
        session.commit().await?;
    }
    Ok(SourcePass {
        answered: true,
        failed,
    })
}

/// Calls one source under the quota guard and the timeout. `Ok(None)` is a call
/// the quota did not cover; `Err` is a failed, exhausted or timed-out source.
/// The outcome, and the used ratio of a metered source, go to `telemetry`.
async fn guarded_call<Q: QuotaGuard>(
    quota: &Q,
    telemetry: &dyn LookupTelemetry,
    source: &dyn KnowledgeSource,
    request: &SourceRequest,
) -> Result<Option<SourceAnswer>, ()> {
    let declaration = source.declaration();
    let cost = match declaration.quota.as_ref().map(|policy| policy.unit) {
        Some(QuotaUnit::Characters) => request.lookup_key.chars().count() as u64,
        _ => 1,
    };
    let reservation = match quota.reserve(declaration, cost).await {
        Ok(QuotaGrant::Reserved(reservation)) => Some(reservation),
        Ok(QuotaGrant::Unmetered) => None,
        Ok(QuotaGrant::Refused) | Err(_) => {
            telemetry.source_call(&declaration.source_id, SourceCallOutcome::SkippedByQuota);
            report_used_ratio(quota, telemetry, source).await;
            return Ok(None);
        }
    };
    let result = tokio::time::timeout(SOURCE_TIMEOUT, source.lookup(request)).await;
    if let Some(reservation) = reservation {
        // A ledger failure here cannot undo the sent call; the answer stays usable.
        let _settled = match result {
            Ok(Err(SourceError::QuotaExceeded)) => quota.mark_exhausted(reservation).await,
            _ => quota.settle(reservation).await,
        };
        report_used_ratio(quota, telemetry, source).await;
    }
    let outcome = match &result {
        Ok(Ok(_)) => SourceCallOutcome::Answered,
        Ok(Err(SourceError::Unavailable)) => SourceCallOutcome::Unavailable,
        Ok(Err(SourceError::NoActiveVersion)) => SourceCallOutcome::NoActiveVersion,
        Ok(Err(SourceError::QuotaExceeded)) => SourceCallOutcome::QuotaExceeded,
        Err(_) => SourceCallOutcome::TimedOut,
    };
    telemetry.source_call(&declaration.source_id, outcome);
    match result {
        Ok(Ok(answer)) => Ok(Some(answer)),
        Ok(Err(_)) | Err(_) => Err(()),
    }
}

/// Reports the used ratio of a metered source; a ledger failure reports nothing.
async fn report_used_ratio<Q: QuotaGuard>(
    quota: &Q,
    telemetry: &dyn LookupTelemetry,
    source: &dyn KnowledgeSource,
) {
    let declaration = source.declaration();
    let Some(policy) = declaration.quota.as_ref() else {
        return;
    };
    if let Ok(Some(ratio)) = quota.used_ratio(declaration).await {
        telemetry.quota_used_ratio(&declaration.source_id, ratio, policy.period);
    }
}

/// L1 outcome of one source answer for the languages it was asked for.
fn source_outcome(answer: &SourceAnswer, asked: &[LanguageTag]) -> LookupOutcome {
    if answer.senses.is_empty() {
        return LookupOutcome::NotFound;
    }
    let covered = asked.iter().all(|target| {
        answer
            .senses
            .iter()
            .any(|sense| sense.translations.iter().any(|t| t.language == *target))
    });
    if covered {
        LookupOutcome::Found
    } else {
        LookupOutcome::Partial
    }
}

fn rule(value: &'static str) -> RuleVersion {
    RuleVersion::parse(value).unwrap_or_else(|_| unreachable!("rule constants are well formed"))
}

/// Stored concepts as seen by the combining rule. Only senses in `known`
/// languages take part; the earliest stored sense is the pivot.
fn existing_concepts(fresh: &[StoredSense], known: &[LanguageTag]) -> Vec<ExistingConcept> {
    let mut concepts: Vec<ExistingConcept> = Vec::new();
    let mut senses: Vec<&StoredSense> = fresh.iter().collect();
    senses.sort_by_key(|sense| sense.sense_id);
    for sense in senses {
        let Some(language) = known.iter().find(|tag| tag.as_str() == sense.language) else {
            continue;
        };
        let Ok(key) = MatchKey::new(language.clone(), &sense.normalized_form) else {
            continue;
        };
        if let Some(concept) = concepts.iter_mut().find(|c| c.id == sense.concept_id) {
            if !concept.forms.contains(&key) {
                concept.forms.push(key);
            }
            continue;
        }
        concepts.push(ExistingConcept {
            id: sense.concept_id,
            category: sense.category.unwrap_or(LexicalCategory::Other),
            pivot: key.clone(),
            source_senses: vec![SourceSenseRef {
                source_id: sense.concept_source_id.clone(),
                source_sense_key: sense.concept_key.clone(),
            }],
            forms: vec![key],
        });
    }
    concepts
}

/// Upserts the combined concepts, their lexemes and senses with provenance.
///
/// Lookups of different forms share concepts and lexemes, and each upsert locks its
/// row until the commit. Every lookup therefore writes all concepts, then all lexemes
/// in key order, then all senses, so two lookups do not wait for each other.
async fn store_concepts(
    session: &mut dyn LookupSession,
    concepts: &[CombinedConcept],
    fresh: &[StoredSense],
    stamps: &HashMap<SourceId, SourceStamp>,
    now: ServerInstant,
) -> Result<(), KnowledgeStoreError> {
    // Only the provenance of a sense names a derivation (feature 020 FR-008); a
    // concept or lexeme entry is written with none.
    let provenance = |support: &[SenseSupport], of_sense: bool| -> Vec<ProvenanceEntry> {
        support
            .iter()
            .filter_map(|support| {
                let stamp = stamps.get(&support.source_id)?;
                Some(ProvenanceEntry {
                    source_id: support.source_id.clone(),
                    declaration_version: stamp.declaration_version,
                    source_version_id: support.source_version_id,
                    licence: stamp.licence.clone(),
                    attribution_url: support.attribution_url.clone(),
                    retrieved_at: now,
                    rule_versions: stamp.rules.clone(),
                    derivation: support.derivation.clone().filter(|_| of_sense),
                })
            })
            .collect()
    };

    let mut stored = Vec::with_capacity(concepts.len());
    for concept in concepts {
        let Some((source, key)) = natural_key(concept, fresh) else {
            continue;
        };
        let mut support: Vec<SenseSupport> = Vec::new();
        for entry in concept.senses.iter().flat_map(|sense| &sense.support) {
            if !support.iter().any(|s| s.source_id == entry.source_id) {
                support.push(entry.clone());
            }
        }
        let id = session
            .upsert_concept(&source, &key, &provenance(&support, false))
            .await?;
        stored.push((id, concept));
    }

    let mut lexemes = BTreeMap::new();
    for sense in stored.iter().flat_map(|(_, concept)| &concept.senses) {
        let (kept, _) = lexemes.entry(lexeme_key(sense)).or_insert((sense, None));
        // The dictionary lists `DOG` before `dog`; the ordinary word is displayed.
        if has_uppercase(&kept.display_form) && !has_uppercase(&sense.display_form) {
            *kept = sense;
        }
    }
    for (sense, id) in lexemes.values_mut() {
        let entries = provenance(&sense.support, false);
        if entries.is_empty() {
            continue;
        }
        let lexeme = LexemeRecord {
            language: &sense.language,
            normalized_form: &sense.normalized_form,
            display_form: &sense.display_form,
            subject_type: subject_type(&sense.normalized_form),
            category: Some(sense.category),
        };
        *id = Some(session.upsert_lexeme(lexeme, &entries).await?);
    }

    for (concept_id, concept) in stored {
        for sense in &concept.senses {
            let entries = provenance(&sense.support, true);
            let lexeme = lexemes.get(&lexeme_key(sense)).and_then(|(_, id)| *id);
            if let (Some(lexeme_id), false) = (lexeme, entries.is_empty()) {
                session
                    .upsert_sense(lexeme_id, concept_id, &concept.gloss, &entries)
                    .await?;
            }
        }
    }
    Ok(())
}

/// Source and key that identify the concept: the stored ones, else those of its first
/// source sense.
fn natural_key(concept: &CombinedConcept, fresh: &[StoredSense]) -> Option<(SourceId, String)> {
    match concept.existing_id {
        Some(id) => fresh
            .iter()
            .find(|sense| sense.concept_id == id)
            .map(|sense| (sense.concept_source_id.clone(), sense.concept_key.clone())),
        None => concept
            .source_senses
            .first()
            .map(|sense| (sense.source_id.clone(), sense.source_sense_key.clone())),
    }
}

fn has_uppercase(form: &str) -> bool {
    form.chars().any(char::is_uppercase)
}

/// Identity of the lexeme of a sense; the subject type follows from the form.
fn lexeme_key(sense: &CombinedSense) -> (&str, &str, &str) {
    (
        sense.language.as_str(),
        &sense.normalized_form,
        sense.category.as_str(),
    )
}

/// A form with whitespace is an expression; any other form is a word.
fn subject_type(normalized_form: &str) -> SubjectType {
    if normalized_form.chars().any(char::is_whitespace) {
        SubjectType::Expression
    } else {
        SubjectType::Word
    }
}

/// Builds the result from stored rows; `failed` marks a source that was needed
/// but gave no answer (FM-008, FM-010). A result that covers every requested
/// language is `found`; otherwise a failed source makes it `source_unavailable`,
/// because the missing data may exist there.
fn finish(
    request: &LookupRequest,
    form: &NormalizedForm,
    targets: &[LanguageTag],
    stored: &[StoredSense],
    ranks: &BTreeMap<ConceptId, u32>,
    rank: &dyn Fn(&SourceId) -> usize,
    failed: bool,
) -> LookupResult {
    let meanings = assemble(request, form, targets, stored, ranks, rank);
    LookupResult {
        outcome: outcome(&meanings, targets, failed),
        meanings,
    }
}

/// Requested languages other than the typed one, in request order without repeats.
pub(super) fn targets(request: &LookupRequest) -> Vec<LanguageTag> {
    let mut targets: Vec<LanguageTag> = Vec::new();
    for target in &request.requested_languages {
        if *target != request.language && !targets.contains(target) {
            targets.push(target.clone());
        }
    }
    targets
}

/// Outcome of `meanings`; `failed` marks a source that was needed but gave no answer.
pub(super) fn outcome(
    meanings: &[Meaning],
    targets: &[LanguageTag],
    failed: bool,
) -> LookupOutcome {
    if !meanings.is_empty() && uncovered(meanings, targets).is_empty() {
        LookupOutcome::Found
    } else if failed {
        LookupOutcome::SourceUnavailable
    } else if meanings.is_empty() {
        LookupOutcome::NotFound
    } else {
        LookupOutcome::Partial
    }
}

/// Requested languages that no meaning has a sense in.
fn uncovered(meanings: &[Meaning], targets: &[LanguageTag]) -> Vec<LanguageTag> {
    targets
        .iter()
        .filter(|target| {
            !meanings
                .iter()
                .any(|meaning| meaning.translations.contains_key(*target))
        })
        .cloned()
        .collect()
}

/// Sort key: higher support first, then earlier source, then older identifier.
fn preference(provenance: &[ProvenanceEntry], rank: &dyn Fn(&SourceId) -> usize) -> (usize, usize) {
    let first = provenance
        .iter()
        .map(|entry| rank(&entry.source_id))
        .min()
        .unwrap_or(usize::MAX);
    (usize::MAX - provenance.len(), first)
}

/// Meanings of the served concepts that the typed form reaches. `ranks` holds
/// the prefix ranks of the shown English word (feature 020 FR-016).
fn assemble(
    request: &LookupRequest,
    form: &NormalizedForm,
    targets: &[LanguageTag],
    stored: &[StoredSense],
    ranks: &BTreeMap<ConceptId, u32>,
    rank: &dyn Fn(&SourceId) -> usize,
) -> Vec<Meaning> {
    let typed_language = &request.language;
    let mut by_concept: BTreeMap<ConceptId, Vec<(LanguageTag, &StoredSense)>> = BTreeMap::new();
    for sense in stored {
        if sense.status != SenseStatus::Candidate {
            continue;
        }
        let language = std::iter::once(typed_language)
            .chain(targets)
            .find(|tag| tag.as_str() == sense.language);
        if let Some(language) = language {
            by_concept
                .entry(sense.concept_id)
                .or_default()
                .push((language.clone(), sense));
        }
    }
    let view = |language: &LanguageTag, sense: &StoredSense| SenseView {
        sense_id: sense.sense_id,
        language: language.clone(),
        display_form: sense.display_form.clone(),
        status: sense.status,
        provenance: sense.provenance.clone(),
    };

    let mut ranked = Vec::new();
    for (concept_id, mut senses) in by_concept {
        senses.sort_by_key(|(_, sense)| (preference(&sense.provenance, rank), sense.sense_id));
        let typed = senses.iter().find(|(language, sense)| {
            language == typed_language
                && lookup_key(language.as_str(), &sense.normalized_form)
                    .is_ok_and(|key| key == form.key())
        });
        let Some((_, typed)) = typed else {
            continue;
        };
        let mut translations: BTreeMap<LanguageTag, Vec<SenseView>> = BTreeMap::new();
        for (language, sense) in &senses {
            if language != typed_language {
                translations
                    .entry(language.clone())
                    .or_default()
                    .push(view(language, sense));
            }
        }
        let preselected = translations
            .iter()
            .filter_map(|(language, views)| Some((language.clone(), views.first()?.sense_id)))
            .collect();
        let cue = translations
            .get(&request.native_language)
            .and_then(|views| views.first())
            .map_or_else(
                || Cue::Gloss(typed.gloss.clone()),
                |native| Cue::Native {
                    language: native.language.clone(),
                    text: native.display_form.clone(),
                },
            );
        let mut sources: Vec<&SourceId> = senses
            .iter()
            .flat_map(|(_, sense)| sense.provenance.iter().map(|entry| &entry.source_id))
            .collect();
        sources.sort_unstable();
        sources.dedup();
        let source_rank = sources
            .iter()
            .map(|id| rank(id))
            .min()
            .unwrap_or(usize::MAX);
        let meaning = Meaning {
            concept_id,
            subject_type: typed.subject_type,
            category: typed.category,
            typed: view(typed_language, typed),
            cue,
            gloss_en: typed.gloss.clone(),
            missing_languages: targets
                .iter()
                .filter(|target| !translations.contains_key(*target))
                .cloned()
                .collect(),
            translations,
            preselected,
            support_count: sources.len(),
        };
        let prefix_rank = ranks.get(&concept_id).copied();
        let order = (
            meaning.missing_languages.len(),
            !meaning.translations.contains_key(&request.native_language),
            (prefix_rank.is_none(), prefix_rank),
            usize::MAX - meaning.support_count,
            source_rank,
        );
        ranked.push((order, meaning));
    }
    ranked.sort_by_key(|(key, meaning)| (*key, meaning.concept_id));
    ranked
        .into_iter()
        .take(MAX_MEANINGS)
        .map(|(_, meaning)| meaning)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use shared_kernel::ServerInstant;

    use super::{
        Cue, LookupRequest, LookupResult, MAX_MEANINGS, assemble, finish, join, lookup,
        lookup_observed,
    };
    use crate::application::ports::quota::{QuotaGrant, QuotaGuard, QuotaGuardError};
    use crate::application::ports::source::{
        FormLink, FormLinkKind, KnowledgeSource, PrivacyClass, QuotaMargin, QuotaPeriod,
        QuotaPolicy, QuotaScope, QuotaUnit, SourceAnswer, SourceDeclaration, SourceError,
        SourceKind, SourceRequest, StoragePermission,
    };
    use crate::application::ports::store::{
        KnowledgeStoreError, LexemeRecord, LookupOutcome, LookupRecord, LookupSession, LookupStore,
        SourceQuery, StoredSense,
    };
    use crate::application::ports::telemetry::{LookupTelemetry, SourceCallOutcome};
    use crate::application::registry::SourceRegistry;
    use crate::domain::concept::ConceptId;
    use crate::domain::language::{LanguageCatalogue, LanguageTag};
    use crate::domain::lexeme::{LexemeId, LexicalCategory, SubjectType};
    use crate::domain::normalization::{NormalizedForm, normalize};
    use crate::domain::provenance::{
        AttributionUrl, Licence, ProvenanceEntry, RuleVersion, RuleVersions, SourceId,
        SourceVersionId,
    };
    use crate::domain::sense::{Gloss, SenseId, SenseStatus};

    struct All;

    impl LanguageCatalogue for All {
        fn contains(&self, _: &str) -> bool {
            true
        }
    }

    fn lang(tag: &str) -> LanguageTag {
        LanguageTag::parse(tag, &All).expect("tag")
    }

    fn entry(source: &str) -> ProvenanceEntry {
        let rule = |value: &str| RuleVersion::parse(value).expect("rule");
        ProvenanceEntry {
            source_id: SourceId::parse(source).expect("source"),
            declaration_version: 1,
            source_version_id: SourceVersionId::from_bytes([1; 16]),
            licence: Licence::parse("CC-BY-SA-4.0").expect("licence"),
            attribution_url: AttributionUrl::parse("https://example.org/x").expect("url"),
            retrieved_at: ServerInstant::from_unix_micros(0),
            rule_versions: RuleVersions {
                normalization: rule("n/1"),
                mapping: rule("m/1"),
                combining: rule("c/1"),
            },
            derivation: None,
        }
    }

    fn sense(id: u8, concept: u8, language: &str, form: &str, sources: &[&str]) -> StoredSense {
        StoredSense {
            sense_id: SenseId::from_bytes([id; 16]),
            concept_id: ConceptId::from_bytes([concept; 16]),
            lexeme_id: LexemeId::from_bytes([id; 16]),
            gloss: Gloss::parse(&format!("gloss {concept}")).expect("gloss"),
            status: SenseStatus::Candidate,
            concept_source_id: SourceId::parse("a").expect("source"),
            concept_key: format!("k{concept}"),
            language: language.to_owned(),
            normalized_form: form.to_owned(),
            display_form: form.to_owned(),
            subject_type: SubjectType::Word,
            category: Some(LexicalCategory::Noun),
            provenance: sources.iter().map(|source| entry(source)).collect(),
        }
    }

    fn request(native: &str) -> LookupRequest {
        LookupRequest {
            language: lang("en"),
            form: "Dog".to_owned(),
            native_language: lang(native),
            requested_languages: vec![lang("ru"), lang("en"), lang("fr")],
        }
    }

    fn rank(id: &SourceId) -> usize {
        usize::from(id.as_str() != "a")
    }

    #[test]
    fn orders_meanings_and_preselects_by_support_then_source() {
        let stored = [
            sense(1, 1, "en", "dog", &["b"]),
            sense(2, 1, "ru", "пёс", &["b"]),
            sense(3, 2, "en", "dog", &["a", "b"]),
            sense(4, 2, "ru", "пёс", &["b"]),
            sense(5, 2, "ru", "собака", &["a", "b"]),
            sense(6, 2, "fr", "chien", &["a"]),
            sense(7, 3, "en", "hound", &["a"]),
        ];
        let targets = [lang("ru"), lang("fr")];
        let form = normalize("en", "Dog").expect("form");
        let result = finish(
            &request("ru"),
            &form,
            &targets,
            &stored,
            &BTreeMap::new(),
            &rank,
            false,
        );
        assert_eq!(result.outcome, LookupOutcome::Found);
        let concepts: Vec<ConceptId> = result.meanings.iter().map(|m| m.concept_id).collect();
        assert_eq!(
            concepts,
            [
                ConceptId::from_bytes([2; 16]),
                ConceptId::from_bytes([1; 16])
            ]
        );
        let first = &result.meanings[0];
        assert_eq!(first.support_count, 2);
        assert_eq!(
            first.preselected.get(&lang("ru")),
            Some(&SenseId::from_bytes([5; 16]))
        );
        assert_eq!(
            first.cue,
            Cue::Native {
                language: lang("ru"),
                text: "собака".to_owned()
            }
        );
        assert_eq!(result.meanings[1].missing_languages, [lang("fr")]);
    }

    /// Feature 020 FR-016: ranked meanings come first in rank order among equally
    /// complete ones, and a rank never lifts a meaning over a more complete one.
    #[test]
    fn prefix_ranks_order_equally_complete_meanings_only() {
        let complete = |id: u8| {
            [
                sense(id * 10, id, "en", "dog", &["a"]),
                sense(id * 10 + 1, id, "ru", "пёс", &["a"]),
                sense(id * 10 + 2, id, "fr", "chien", &["a"]),
            ]
        };
        let mut stored: Vec<StoredSense> = (1..=4).flat_map(complete).collect();
        stored.extend([
            sense(50, 5, "en", "dog", &["a"]),
            sense(51, 5, "ru", "пёс", &["a"]),
        ]);
        let ranks = BTreeMap::from([
            (ConceptId::from_bytes([3; 16]), 1),
            (ConceptId::from_bytes([2; 16]), 2),
            (ConceptId::from_bytes([5; 16]), 3),
        ]);
        let form = normalize("en", "dog").expect("form");
        let targets = [lang("ru"), lang("fr")];
        let order = |ranks: &BTreeMap<ConceptId, u32>| -> Vec<ConceptId> {
            assemble(&request("ru"), &form, &targets, &stored, ranks, &rank)
                .iter()
                .map(|meaning| meaning.concept_id)
                .collect()
        };
        let ids = |ids: [u8; 5]| ids.map(|id| ConceptId::from_bytes([id; 16])).to_vec();
        assert_eq!(order(&BTreeMap::new()), ids([1, 2, 3, 4, 5]));
        assert_eq!(order(&ranks), ids([3, 2, 1, 4, 5]));
    }

    #[test]
    fn translated_meanings_come_before_the_cut_to_the_limit() {
        // 25 older meanings without a translation, then three translated ones.
        let mut stored: Vec<StoredSense> = (1..=25)
            .map(|id| sense(id, id, "en", "dog", &["a", "b"]))
            .collect();
        stored.extend([
            sense(30, 30, "en", "dog", &["a"]),
            sense(31, 30, "fr", "chien", &["a"]),
            sense(32, 31, "en", "dog", &["a"]),
            sense(33, 31, "ru", "пёс", &["a"]),
            sense(34, 32, "en", "dog", &["a"]),
            sense(35, 32, "ru", "собака", &["a"]),
            sense(36, 32, "fr", "chien", &["a"]),
        ]);
        let form = normalize("en", "dog").expect("form");
        let targets = [lang("ru"), lang("fr")];
        let meanings = assemble(
            &request("ru"),
            &form,
            &targets,
            &stored,
            &BTreeMap::new(),
            &rank,
        );
        assert_eq!(meanings.len(), MAX_MEANINGS);
        let first: Vec<ConceptId> = meanings[..4].iter().map(|m| m.concept_id).collect();
        assert_eq!(
            first,
            [32, 31, 30, 1].map(|id| ConceptId::from_bytes([id; 16]))
        );
    }

    #[test]
    fn native_typed_language_gives_gloss_cue_and_withdrawn_is_not_served() {
        let mut withdrawn = sense(2, 1, "ru", "собака", &["a"]);
        withdrawn.status = SenseStatus::Withdrawn;
        let stored = [sense(1, 1, "en", "dog", &["a"]), withdrawn];
        let targets = [lang("ru"), lang("fr")];
        let form = normalize("en", "dog").expect("form");
        let result = finish(
            &request("en"),
            &form,
            &targets,
            &stored,
            &BTreeMap::new(),
            &rank,
            false,
        );
        assert_eq!(result.outcome, LookupOutcome::Partial);
        let meaning = &result.meanings[0];
        assert_eq!(meaning.cue, Cue::Gloss(meaning.gloss_en.clone()));
        assert!(meaning.translations.is_empty());
        assert_eq!(meaning.missing_languages, targets);
    }

    #[test]
    fn caps_meanings_and_reports_not_found_and_unavailable() {
        let stored: Vec<StoredSense> = (1..=25)
            .map(|id| sense(id, id, "en", "dog", &["a"]))
            .collect();
        let targets = [lang("ru")];
        let form = normalize("en", "dog").expect("form");
        assert_eq!(
            assemble(
                &request("ru"),
                &form,
                &targets,
                &stored,
                &BTreeMap::new(),
                &rank
            )
            .len(),
            MAX_MEANINGS
        );
        let empty = finish(
            &request("ru"),
            &form,
            &targets,
            &[],
            &BTreeMap::new(),
            &rank,
            false,
        );
        assert_eq!(empty.outcome, LookupOutcome::NotFound);
        let failed = finish(
            &request("ru"),
            &form,
            &targets,
            &[],
            &BTreeMap::new(),
            &rank,
            true,
        );
        assert_eq!(failed.outcome, LookupOutcome::SourceUnavailable);
    }

    /// Feature 025 FR-005: full-word meanings come first and lose their last meanings
    /// to the limit, but one stays; the form's link senses are left out; the outcome
    /// is computed from the joined list.
    #[test]
    fn join_puts_full_word_first_drops_links_and_caps_the_list() {
        let result = |form: &str, first: u8, last: u8, ru: bool| -> LookupResult {
            let mut stored: Vec<StoredSense> = (first..=last)
                .map(|c| sense(c, c, "en", form, &["a"]))
                .collect();
            if ru {
                stored.extend((first..=last).map(|c| sense(c + 100, c, "ru", "брезент", &["a"])));
            }
            let form = normalize("en", form).expect("form");
            let targets = [lang("ru")];
            finish(
                &request("ru"),
                &form,
                &targets,
                &stored,
                &BTreeMap::new(),
                &rank,
                false,
            )
        };
        let link = |concept: u8| FormLink {
            kind: FormLinkKind::Alternative,
            word: "tarpaulin".to_owned(),
            gloss: Gloss::parse(&format!("gloss {concept}")).expect("gloss"),
        };
        let forms = |joined: &LookupResult| -> Vec<String> {
            joined
                .meanings
                .iter()
                .map(|m| m.typed.display_form.clone())
                .collect()
        };

        let joined = join(
            &request("ru"),
            result("tarpaulin", 1, 25, true),
            &result("tarp", 201, 202, false),
            &[link(201)],
        );
        let mut expected = vec!["tarpaulin".to_owned(); MAX_MEANINGS - 1];
        expected.push("tarp".to_owned());
        assert_eq!(forms(&joined), expected);
        assert_eq!(
            joined.meanings[MAX_MEANINGS - 1].gloss_en.as_str(),
            "gloss 202"
        );
        // ru is covered, fr of the request is not.
        assert_eq!(joined.outcome, LookupOutcome::Partial);

        let joined = join(
            &request("ru"),
            result("tarpaulin", 1, 3, true),
            &result("tarp", 201, 225, false),
            &[],
        );
        assert_eq!(joined.meanings.len(), MAX_MEANINGS);
        assert_eq!(forms(&joined)[..2], ["tarpaulin", "tarp"]);
    }

    /// Store fake: L1 coverage before and under the lock, committed L1 records.
    #[derive(Default)]
    struct FakeStore {
        answered_before: Vec<SourceId>,
        /// Single-language L1 records before the lock, by source.
        recorded_before: Vec<(SourceId, LanguageTag)>,
        answered_under_lock: Vec<SourceId>,
        queries: Mutex<Vec<SourceQuery>>,
        written: Arc<Mutex<Vec<LookupRecord>>>,
        /// A session is open and not yet committed or rolled back.
        held: Arc<AtomicBool>,
        /// A store read ran while a session was still held.
        read_while_held: AtomicBool,
        /// The next L1 record names a version that was just replaced.
        replaced: Arc<AtomicBool>,
    }

    fn covered(answered: &[SourceId], queries: &[SourceQuery]) -> Vec<SourceId> {
        queries
            .iter()
            .filter(|query| answered.contains(&query.source_id))
            .map(|query| query.source_id.clone())
            .collect()
    }

    #[async_trait]
    impl LookupStore for FakeStore {
        async fn read(
            &self,
            _: &LanguageTag,
            _: &NormalizedForm,
        ) -> Result<Vec<StoredSense>, KnowledgeStoreError> {
            if self.held.load(Ordering::SeqCst) {
                self.read_while_held.store(true, Ordering::SeqCst);
            }
            Ok(Vec::new())
        }

        async fn answered_sources(
            &self,
            _: &LanguageTag,
            _: &str,
            queries: &[SourceQuery],
        ) -> Result<Vec<SourceId>, KnowledgeStoreError> {
            self.queries
                .lock()
                .expect("lock")
                .extend_from_slice(queries);
            let mut answered = covered(&self.answered_before, queries);
            for query in queries {
                let recorded = |tag: &LanguageTag| {
                    self.recorded_before
                        .iter()
                        .any(|(id, language)| *id == query.source_id && language == tag)
                };
                if !answered.contains(&query.source_id) && query.languages.iter().all(recorded) {
                    answered.push(query.source_id.clone());
                }
            }
            Ok(answered)
        }

        async fn begin(
            &self,
            _: &LanguageTag,
            _: &str,
        ) -> Result<Box<dyn LookupSession>, KnowledgeStoreError> {
            self.held.store(true, Ordering::SeqCst);
            Ok(Box::new(FakeSession {
                answered: self.answered_under_lock.clone(),
                pending: Vec::new(),
                written: Arc::clone(&self.written),
                held: Arc::clone(&self.held),
                replaced: Arc::clone(&self.replaced),
            }))
        }
    }

    struct FakeSession {
        answered: Vec<SourceId>,
        pending: Vec<LookupRecord>,
        written: Arc<Mutex<Vec<LookupRecord>>>,
        held: Arc<AtomicBool>,
        replaced: Arc<AtomicBool>,
    }

    #[async_trait]
    impl LookupSession for FakeSession {
        fn now(&self) -> ServerInstant {
            ServerInstant::from_unix_micros(0)
        }

        async fn read(
            &mut self,
            _: &LanguageTag,
            _: &NormalizedForm,
        ) -> Result<Vec<StoredSense>, KnowledgeStoreError> {
            Ok(Vec::new())
        }

        async fn answered_sources(
            &mut self,
            _: &LanguageTag,
            _: &str,
            queries: &[SourceQuery],
        ) -> Result<Vec<SourceId>, KnowledgeStoreError> {
            Ok(covered(&self.answered, queries))
        }

        async fn upsert_concept(
            &mut self,
            _: &SourceId,
            _: &str,
            _: &[ProvenanceEntry],
        ) -> Result<ConceptId, KnowledgeStoreError> {
            Err(KnowledgeStoreError::Unavailable)
        }

        async fn upsert_lexeme(
            &mut self,
            _: LexemeRecord<'_>,
            _: &[ProvenanceEntry],
        ) -> Result<LexemeId, KnowledgeStoreError> {
            Err(KnowledgeStoreError::Unavailable)
        }

        async fn upsert_sense(
            &mut self,
            _: LexemeId,
            _: ConceptId,
            _: &Gloss,
            _: &[ProvenanceEntry],
        ) -> Result<SenseId, KnowledgeStoreError> {
            Err(KnowledgeStoreError::Unavailable)
        }

        async fn record_lookup(
            &mut self,
            record: &LookupRecord,
        ) -> Result<(), KnowledgeStoreError> {
            if self.replaced.swap(false, Ordering::SeqCst) {
                return Err(KnowledgeStoreError::SourceVersionReplaced);
            }
            self.pending.push(record.clone());
            Ok(())
        }

        async fn commit(self: Box<Self>) -> Result<(), KnowledgeStoreError> {
            self.written.lock().expect("lock").extend(self.pending);
            self.held.store(false, Ordering::SeqCst);
            Ok(())
        }

        async fn rollback(self: Box<Self>) -> Result<(), KnowledgeStoreError> {
            self.held.store(false, Ordering::SeqCst);
            Ok(())
        }
    }

    struct Unmetered;

    #[async_trait]
    impl QuotaGuard for Unmetered {
        type Reservation = ();

        async fn reserve(
            &self,
            _: &SourceDeclaration,
            _: u64,
        ) -> Result<QuotaGrant<()>, QuotaGuardError> {
            Ok(QuotaGrant::Unmetered)
        }

        async fn settle(&self, (): ()) -> Result<(), QuotaGuardError> {
            Ok(())
        }

        async fn mark_exhausted(&self, (): ()) -> Result<(), QuotaGuardError> {
            Ok(())
        }
    }

    /// Source fake that answers with no senses, or fails.
    struct FakeSource {
        declaration: SourceDeclaration,
        fails: bool,
        asked: Mutex<Vec<Vec<LanguageTag>>>,
    }

    #[async_trait]
    impl KnowledgeSource for FakeSource {
        fn declaration(&self) -> &SourceDeclaration {
            &self.declaration
        }

        async fn lookup(&self, request: &SourceRequest) -> Result<SourceAnswer, SourceError> {
            self.asked
                .lock()
                .expect("lock")
                .push(request.target_languages.clone());
            if self.fails {
                return Err(SourceError::Unavailable);
            }
            Ok(SourceAnswer {
                source_version_id: SourceVersionId::from_bytes([7; 16]),
                senses: Vec::new(),
            })
        }
    }

    fn source(id: &str, languages: &[&str], fails: bool) -> Arc<FakeSource> {
        Arc::new(FakeSource {
            declaration: SourceDeclaration {
                source_id: SourceId::parse(id).expect("source"),
                declaration_version: 1,
                licence: Licence::parse("CC-BY-SA-4.0").expect("licence"),
                storage_permission: StoragePermission::Store,
                kind: SourceKind::Dictionary,
                languages: languages.iter().map(|tag| (*tag).to_owned()).collect(),
                privacy_class: PrivacyClass::Local,
                quota: None,
                attribution_template: "https://example.org/{key}".to_owned(),
            },
            fails,
            asked: Mutex::new(Vec::new()),
        })
    }

    /// Source `a` knows French, source `b` knows Russian; the lookup wants both.
    fn registry(a: &Arc<FakeSource>, b: &Arc<FakeSource>) -> SourceRegistry {
        let available: [Arc<dyn KnowledgeSource>; 2] = [a.clone(), b.clone()];
        let order = [
            SourceId::parse("a").expect("a"),
            SourceId::parse("b").expect("b"),
        ];
        SourceRegistry::build(&order, &available).expect("registry")
    }

    fn asked(source: &FakeSource) -> Vec<Vec<LanguageTag>> {
        source.asked.lock().expect("lock").clone()
    }

    #[tokio::test]
    async fn sources_with_different_languages_count_as_asked_per_supported_subset() {
        let (a, b) = (
            source("a", &["en", "fr"], false),
            source("b", &["en", "ru"], false),
        );
        let ids = [
            SourceId::parse("a").expect("a"),
            SourceId::parse("b").expect("b"),
        ];
        let store = FakeStore {
            answered_before: ids.to_vec(),
            ..FakeStore::default()
        };
        let result = lookup(&store, &Unmetered, &registry(&a, &b), &request("ru"))
            .await
            .expect("lookup");
        assert_eq!(result.outcome, LookupOutcome::NotFound);
        assert!(asked(&a).is_empty() && asked(&b).is_empty());
        let queries: Vec<(SourceId, Vec<LanguageTag>)> = store
            .queries
            .lock()
            .expect("lock")
            .iter()
            .map(|query| (query.source_id.clone(), query.languages.clone()))
            .collect();
        assert_eq!(
            queries,
            [
                (ids[0].clone(), vec![lang("fr")]),
                (ids[1].clone(), vec![lang("ru")])
            ]
        );

        // Only `a` answered before: only `b` is asked, for Russian only.
        let store = FakeStore {
            answered_before: vec![ids[0].clone()],
            ..FakeStore::default()
        };
        lookup(&store, &Unmetered, &registry(&a, &b), &request("ru"))
            .await
            .expect("lookup");
        assert!(asked(&a).is_empty());
        assert_eq!(asked(&b), [vec![lang("ru")]]);
    }

    /// Feature 021 ADR 0001: each source is asked only for its own unrecorded
    /// languages, even when another source lacks a record for a language it has.
    #[tokio::test]
    async fn each_source_is_asked_only_for_languages_it_has_no_record_for() {
        let (a, b) = (
            source("a", &["en", "fr", "ru"], false),
            source("b", &["en", "fr", "ru"], false),
        );
        let store = FakeStore {
            recorded_before: vec![(SourceId::parse("a").expect("a"), lang("ru"))],
            ..FakeStore::default()
        };
        lookup(&store, &Unmetered, &registry(&a, &b), &request("ru"))
            .await
            .expect("lookup");
        assert_eq!(asked(&a), [vec![lang("fr")]]);
        assert_eq!(asked(&b), [vec![lang("ru"), lang("fr")]]);
        let written: Vec<Vec<LanguageTag>> = store
            .written
            .lock()
            .expect("lock")
            .iter()
            .map(|record| record.requested_languages.clone())
            .collect();
        assert_eq!(written, [vec![lang("fr")], vec![lang("ru"), lang("fr")]]);
    }

    #[tokio::test]
    async fn answers_stored_by_a_concurrent_lookup_are_not_written_again() {
        let (a, b) = (
            source("a", &["en", "fr"], false),
            source("b", &["en", "ru"], false),
        );
        let store = FakeStore {
            answered_under_lock: vec![SourceId::parse("a").expect("a")],
            ..FakeStore::default()
        };
        lookup(&store, &Unmetered, &registry(&a, &b), &request("ru"))
            .await
            .expect("lookup");
        let written = store.written.lock().expect("lock").clone();
        assert_eq!(written.len(), 1);
        assert_eq!(written[0].requested_languages, [lang("ru")]);
        assert!(!store.read_while_held.load(Ordering::SeqCst));

        // Every answer already stored under the lock: nothing is written, and the
        // session is released before the final reread.
        let store = FakeStore {
            answered_under_lock: vec![
                SourceId::parse("a").expect("a"),
                SourceId::parse("b").expect("b"),
            ],
            ..FakeStore::default()
        };
        lookup(&store, &Unmetered, &registry(&a, &b), &request("ru"))
            .await
            .expect("lookup");
        assert!(store.written.lock().expect("lock").is_empty());
        assert!(!store.held.load(Ordering::SeqCst));
        assert!(!store.read_while_held.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn answers_of_a_replaced_version_are_dropped_and_asked_again() {
        let (a, b) = (
            source("a", &["en", "fr"], false),
            source("b", &["en", "ru"], false),
        );
        let store = FakeStore::default();
        store.replaced.store(true, Ordering::SeqCst);
        lookup(&store, &Unmetered, &registry(&a, &b), &request("ru"))
            .await
            .expect("lookup");
        assert_eq!((asked(&a).len(), asked(&b).len()), (2, 2));
        assert_eq!(store.written.lock().expect("lock").len(), 2);
    }

    #[tokio::test]
    async fn failed_source_beside_an_empty_answer_is_source_unavailable() {
        let (a, b) = (
            source("a", &["en", "fr"], false),
            source("b", &["en", "ru"], true),
        );
        let store = FakeStore::default();
        let result = lookup(&store, &Unmetered, &registry(&a, &b), &request("ru"))
            .await
            .expect("lookup");
        assert_eq!(result.outcome, LookupOutcome::SourceUnavailable);
        let written = store.written.lock().expect("lock").clone();
        assert_eq!(written.len(), 1);
        assert_eq!(written[0].outcome, LookupOutcome::NotFound);
        assert_eq!(written[0].requested_languages, [lang("fr")]);
    }

    /// Quota guard that refuses every metered call at a used ratio of 0.95.
    struct Exhausted;

    #[async_trait]
    impl QuotaGuard for Exhausted {
        type Reservation = ();

        async fn reserve(
            &self,
            declaration: &SourceDeclaration,
            _: u64,
        ) -> Result<QuotaGrant<()>, QuotaGuardError> {
            Ok(if declaration.quota.is_some() {
                QuotaGrant::Refused
            } else {
                QuotaGrant::Unmetered
            })
        }

        async fn settle(&self, (): ()) -> Result<(), QuotaGuardError> {
            Ok(())
        }

        async fn mark_exhausted(&self, (): ()) -> Result<(), QuotaGuardError> {
            Ok(())
        }

        async fn used_ratio(
            &self,
            declaration: &SourceDeclaration,
        ) -> Result<Option<f64>, QuotaGuardError> {
            Ok(declaration.quota.as_ref().map(|_| 0.95))
        }
    }

    type Ratio = (String, f64, QuotaPeriod);

    #[derive(Default)]
    struct Recorder {
        calls: Mutex<Vec<(String, SourceCallOutcome)>>,
        ratios: Mutex<Vec<Ratio>>,
    }

    impl LookupTelemetry for Recorder {
        fn source_call(&self, source_id: &SourceId, outcome: SourceCallOutcome) {
            self.calls
                .lock()
                .expect("lock")
                .push((source_id.as_str().to_owned(), outcome));
        }

        fn quota_used_ratio(&self, source_id: &SourceId, ratio: f64, period: QuotaPeriod) {
            self.ratios
                .lock()
                .expect("lock")
                .push((source_id.as_str().to_owned(), ratio, period));
        }
    }

    #[tokio::test]
    async fn source_calls_and_quota_skips_reach_telemetry() {
        let (a, b) = (
            source("a", &["en", "fr"], false),
            source("b", &["en", "ru"], true),
        );
        let telemetry = Recorder::default();
        lookup_observed(
            &FakeStore::default(),
            &Unmetered,
            &registry(&a, &b),
            &telemetry,
            &request("ru"),
        )
        .await
        .expect("lookup");
        assert_eq!(
            *telemetry.calls.lock().expect("lock"),
            [
                ("a".to_owned(), SourceCallOutcome::Answered),
                ("b".to_owned(), SourceCallOutcome::Unavailable)
            ]
        );
        assert!(telemetry.ratios.lock().expect("lock").is_empty());

        let mut metered = source("b", &["en", "ru"], false);
        Arc::get_mut(&mut metered)
            .expect("unique")
            .declaration
            .quota = Some(QuotaPolicy {
            unit: QuotaUnit::Requests,
            limit: 10,
            period: QuotaPeriod::DailyUtc,
            scope: QuotaScope::PerKey,
            margin: QuotaMargin::default(),
        });
        let telemetry = Recorder::default();
        lookup_observed(
            &FakeStore::default(),
            &Exhausted,
            &registry(&a, &metered),
            &telemetry,
            &request("ru"),
        )
        .await
        .expect("lookup");
        assert!(asked(&metered).is_empty());
        assert_eq!(
            telemetry.calls.lock().expect("lock")[1],
            ("b".to_owned(), SourceCallOutcome::SkippedByQuota)
        );
        assert_eq!(
            *telemetry.ratios.lock().expect("lock"),
            [("b".to_owned(), 0.95, QuotaPeriod::DailyUtc)]
        );
    }
}
