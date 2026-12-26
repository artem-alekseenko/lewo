//! Vocabulary route composition (LEWO-018-T036, research R9).
//!
//! Runs only when `LEWO_VOCABULARY_ENABLED` is on. Builds lazy `knowledge` and
//! `learning` pools, the knowledge lookup and selection facades, the learning unit
//! store and a `LanguageSet` reader over the `language_profile` read use cases. Uses
//! module public interfaces only.

use std::collections::{BTreeMap, BTreeSet};
use std::iter;
use std::sync::Arc;

use async_trait::async_trait;
use knowledge::application::retention::RetentionStore;
use knowledge::interface::{
    KnowledgeLookupRuntime, KnowledgeRuntime, retention_store, sense_references,
};
use language_profile::application::{
    LanguageSetId as ProfileLanguageSetId, ReadLanguageProfile, ReadLanguageProfileError,
    ReadLanguageSetVersion,
};
use learning::application::ports::{PortUnavailable, UnitLanguageSetPort};
use learning::domain::learning_unit::{
    LanguageSetId, LanguageSetSnapshot, LanguageSetVersion, LanguageTag,
};
use learning::interface::{learning_outbox, unit_store};
use shared_kernel::ProductUserId;

use crate::composition::knowledge_import::dictionary_languages;
use crate::config::{RuntimeSettings, VocabularyPoolSet};
use crate::http::error_envelope::CorrelationIdProvider;
use crate::http::routes::vocabulary::{
    KnowledgeVocabulary, OwnerLanguageSet, OwnerLanguageSets, SourceAttribution,
    VocabularyRouteState,
};
use crate::observability::ObservabilitySignals;
use crate::workers::outbox_worker::DEFAULT_IDLE_POLL_INTERVAL;
use crate::workers::{LearningOutboxWorker, OutboxWorkerSignals};

/// Wired vocabulary routes plus the pools to close on drain.
#[derive(Clone)]
pub(crate) struct VocabularyComposition {
    pub(crate) routes: VocabularyRouteState,
    pools: VocabularyPoolSet,
}

/// Why the vocabulary composition cannot be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VocabularyCompositionError;

impl VocabularyComposition {
    /// `None` while the flag is off: nothing is built and no route is mounted.
    pub(crate) fn from_settings(
        settings: &RuntimeSettings,
        read_profile: ReadLanguageProfile,
        read_set_version: ReadLanguageSetVersion,
        correlation_ids: Arc<dyn CorrelationIdProvider>,
    ) -> Result<Option<Self>, VocabularyCompositionError> {
        let Some(vocabulary) = settings.vocabulary.as_ref() else {
            return Ok(None);
        };
        let pools = VocabularyPoolSet::from_settings(&settings.database, vocabulary)
            .map_err(|_| VocabularyCompositionError)?;
        let knowledge_pool = pools.knowledge.pool().clone();
        let languages = dictionary_languages().map_err(|_| VocabularyCompositionError)?;
        let lookup = KnowledgeLookupRuntime::new(
            knowledge_pool.clone(),
            vocabulary.knowledge_sources.as_deref(),
            languages,
        )
        .map_err(|_| VocabularyCompositionError)?
        .with_telemetry(Arc::new(ObservabilitySignals::process().clone()));
        let routes = VocabularyRouteState::new(
            Arc::new(ProfileLanguageSets {
                current: read_profile,
                versions: read_set_version,
            }),
            Arc::new(KnowledgeVocabulary {
                lookup,
                runtime: KnowledgeRuntime::new(knowledge_pool),
            }),
            unit_store(pools.learning.pool().clone()),
            source_attributions(),
            correlation_ids,
        );
        Ok(Some(Self { routes, pools }))
    }

    /// Worker that delivers `learning` unit events to the `knowledge` sense references
    /// (research R8). Does not spawn.
    pub(crate) fn learning_outbox_worker(
        &self,
        signals: Arc<dyn OutboxWorkerSignals>,
    ) -> LearningOutboxWorker {
        LearningOutboxWorker::new(
            learning_outbox(self.pools.learning.pool().clone()),
            sense_references(self.pools.knowledge.pool().clone()),
            signals,
            DEFAULT_IDLE_POLL_INTERVAL,
        )
    }

    /// Deletion of expired `knowledge` rows, for the retention worker.
    pub(crate) fn knowledge_retention(&self) -> Arc<dyn RetentionStore> {
        retention_store(self.pools.knowledge.pool().clone())
    }

    pub(crate) async fn close(&self) {
        self.pools.close().await;
    }
}

/// Display fields of the `wiktionary-en-wiktextract` declaration seeded by migration
/// 6001, the only source adapter of feature 018 (ADR 0004).
fn source_attributions() -> BTreeMap<String, SourceAttribution> {
    BTreeMap::from([(
        "wiktionary-en-wiktextract".to_owned(),
        SourceAttribution {
            source_name: "Wiktionary".to_owned(),
            licence_url: "https://creativecommons.org/licenses/by-sa/4.0/".to_owned(),
            change_notice: "Extracted and normalised by LEWO.".to_owned(),
        },
    )])
}

/// `LanguageSet`s (native, learning and target languages) of an owner. A missing
/// profile means onboarding is incomplete.
struct ProfileLanguageSets {
    current: ReadLanguageProfile,
    versions: ReadLanguageSetVersion,
}

fn snapshot<'a>(
    id: ProfileLanguageSetId,
    version: u64,
    tags: impl Iterator<Item = &'a str>,
) -> Result<LanguageSetSnapshot, PortUnavailable> {
    let languages = tags
        .map(LanguageTag::new)
        .collect::<Result<BTreeSet<_>, _>>()
        .map_err(|_| PortUnavailable)?;
    LanguageSetSnapshot::new(
        LanguageSetId::from_bytes(id.as_bytes()),
        LanguageSetVersion::new(version).map_err(|_| PortUnavailable)?,
        languages.into_iter().collect(),
    )
    .map_err(|_| PortUnavailable)
}

#[async_trait]
impl UnitLanguageSetPort for ProfileLanguageSets {
    async fn language_set_version(
        &self,
        owner: ProductUserId,
        id: LanguageSetId,
        version: LanguageSetVersion,
    ) -> Result<Option<LanguageSetSnapshot>, PortUnavailable> {
        let id = ProfileLanguageSetId::from_bytes(*id.as_bytes());
        let set = match self.versions.read(owner, id).await {
            Ok(set) if set.version.get() == version.get() => set,
            Ok(_) | Err(ReadLanguageProfileError::ResourceNotFound) => return Ok(None),
            Err(_) => return Err(PortUnavailable),
        };
        let tags = set.bcp47_tags.iter().map(String::as_str);
        snapshot(set.language_set_id, set.version.get(), tags).map(Some)
    }
}

#[async_trait]
impl OwnerLanguageSets for ProfileLanguageSets {
    async fn current(
        &self,
        owner: ProductUserId,
    ) -> Result<Option<OwnerLanguageSet>, PortUnavailable> {
        let profile = match self.current.read(owner).await {
            Ok(profile) => profile,
            Err(ReadLanguageProfileError::ResourceNotFound) => return Ok(None),
            Err(_) => return Err(PortUnavailable),
        };
        let tags = iter::once(profile.native_language())
            .chain(iter::once(profile.learning_language()))
            .chain(profile.target_languages())
            .map(|option| option.bcp47_tag());
        Ok(Some(OwnerLanguageSet {
            set: snapshot(profile.language_set_id(), profile.version().get(), tags)?,
            native_language: LanguageTag::new(profile.native_language().bcp47_tag())
                .map_err(|_| PortUnavailable)?,
        }))
    }
}
