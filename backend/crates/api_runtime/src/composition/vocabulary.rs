//! Vocabulary route composition (LEWO-018-T036, research R9).
//!
//! Runs only when `LEWO_VOCABULARY_ENABLED` is on. Builds lazy `knowledge` and
//! `learning` pools, the knowledge lookup and selection facades, the learning unit
//! store and a `LanguageSet` reader over the `language_profile` read use case. Uses
//! module public interfaces only.

use std::collections::{BTreeMap, BTreeSet};
use std::iter;
use std::sync::Arc;

use async_trait::async_trait;
use knowledge::interface::{KnowledgeLookupRuntime, KnowledgeRuntime};
use language_profile::application::{
    ReadLanguageProfile, ReadLanguageProfileError, SelectedLanguageOption,
};
use learning::application::ports::PortUnavailable;
use learning::domain::learning_unit::{
    LanguageSetId, LanguageSetSnapshot, LanguageSetVersion, LanguageTag,
};
use learning::interface::unit_store;
use shared_kernel::ProductUserId;

use crate::config::{RuntimeSettings, VocabularyPoolSet};
use crate::http::error_envelope::CorrelationIdProvider;
use crate::http::routes::vocabulary::{
    KnowledgeVocabulary, OwnerLanguageSet, OwnerLanguageSets, SourceAttribution,
    VocabularyRouteState,
};
use crate::observability::ObservabilitySignals;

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
        correlation_ids: Arc<dyn CorrelationIdProvider>,
    ) -> Result<Option<Self>, VocabularyCompositionError> {
        let Some(vocabulary) = settings.vocabulary.as_ref() else {
            return Ok(None);
        };
        let pools = VocabularyPoolSet::from_settings(&settings.database, vocabulary)
            .map_err(|_| VocabularyCompositionError)?;
        let knowledge_pool = pools.knowledge.pool().clone();
        let lookup = KnowledgeLookupRuntime::new(
            knowledge_pool.clone(),
            vocabulary.knowledge_sources.as_deref(),
        )
        .map_err(|_| VocabularyCompositionError)?
        .with_telemetry(Arc::new(ObservabilitySignals::process().clone()));
        let routes = VocabularyRouteState::new(
            Arc::new(ProfileLanguageSets(read_profile)),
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

/// Current `LanguageSet` (native, learning and target languages) of an owner. A
/// missing profile means onboarding is incomplete.
struct ProfileLanguageSets(ReadLanguageProfile);

#[async_trait]
impl OwnerLanguageSets for ProfileLanguageSets {
    async fn current(
        &self,
        owner: ProductUserId,
    ) -> Result<Option<OwnerLanguageSet>, PortUnavailable> {
        let profile = match self.0.read(owner).await {
            Ok(profile) => profile,
            Err(ReadLanguageProfileError::ResourceNotFound) => return Ok(None),
            Err(_) => return Err(PortUnavailable),
        };
        let tag = |option: &SelectedLanguageOption| {
            LanguageTag::new(option.bcp47_tag()).map_err(|_| PortUnavailable)
        };
        let languages = iter::once(profile.native_language())
            .chain(iter::once(profile.learning_language()))
            .chain(profile.target_languages())
            .map(tag)
            .collect::<Result<BTreeSet<_>, _>>()?;
        let set = LanguageSetSnapshot::new(
            LanguageSetId::from_bytes(profile.language_set_id().as_bytes()),
            LanguageSetVersion::new(profile.version().get()).map_err(|_| PortUnavailable)?,
            languages.into_iter().collect(),
        )
        .map_err(|_| PortUnavailable)?;
        Ok(Some(OwnerLanguageSet {
            set,
            native_language: tag(profile.native_language())?,
        }))
    }
}
