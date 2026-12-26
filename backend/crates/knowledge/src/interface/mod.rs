//! Inbound adapter boundary for `knowledge`.
//!
//! Construction and inbound-adapter boundaries. Domain rules remain in `domain`.
//!
//! [`KnowledgeRuntime`] is the public interface that `api_runtime` and `learning`
//! composition use to check and read senses of a concept (data-model.md public
//! interface, FR-004, FR-019).

pub mod frequency_import;
pub mod snapshot_import;

use std::sync::Arc;

use sqlx::PgPool;

pub use crate::application::data_sources::SourceSummary;
pub use crate::application::lookup::SenseView;
use crate::application::lookup::{self, LookupError, LookupRequest, LookupResult};
use crate::application::ports::source::KnowledgeSource;
pub use crate::application::ports::source::QuotaPeriod;
pub use crate::application::ports::store::KnowledgeStoreError;
pub use crate::application::ports::telemetry::{
    LookupTelemetry, NoLookupTelemetry, SourceCallOutcome,
};
use crate::application::references::SenseReferenceStore;
use crate::application::registry::{RegistryError, SourceRegistry};
use crate::application::retention::RetentionStore;
use crate::application::selection;
pub use crate::application::selection::{SelectedSense, SelectionCheck, SenseDetails};
use crate::application::{data_sources, fill_missing};
use crate::domain::concept::ConceptId;
use crate::domain::language::LanguageTag;
use crate::domain::sense::SenseId;
use crate::infrastructure::lookup_store::PgLookupStore;
use crate::infrastructure::quota_ledger::PgQuotaLedger;
use crate::infrastructure::reference_store::PgSenseReferenceStore;
use crate::infrastructure::retention_store::PgRetentionStore;
use crate::infrastructure::wiktionary_source::WiktionarySource;

/// `SenseReferenceStore` over the runtime `lewo_knowledge` pool, for the delivery of
/// `learning` unit events (research R8).
#[must_use]
pub fn sense_references(pool: PgPool) -> Arc<dyn SenseReferenceStore> {
    Arc::new(PgSenseReferenceStore::new(pool))
}

/// `RetentionStore` over the runtime `lewo_knowledge` pool, for the retention worker
/// (FR-014, FR-016).
#[must_use]
pub fn retention_store(pool: PgPool) -> Arc<dyn RetentionStore> {
    Arc::new(PgRetentionStore::new(pool))
}

/// Knowledge facade over the runtime `lewo_knowledge` pool with private adapter
/// construction.
#[derive(Debug, Clone)]
pub struct KnowledgeRuntime {
    store: PgLookupStore,
}

impl KnowledgeRuntime {
    /// Construct the facade from a prepared `lewo_knowledge` pool.
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self {
            store: PgLookupStore::new(pool),
        }
    }

    /// Confirms that every sense of `sense_ids` is a served sense of `concept_id`.
    /// A sense of another concept, a withdrawn or an unknown sense gives
    /// [`SelectionCheck::KnowledgeChanged`] (FR-004, FM-003).
    pub async fn resolve_selection(
        &self,
        concept_id: ConceptId,
        sense_ids: &[SenseId],
    ) -> Result<SelectionCheck, KnowledgeStoreError> {
        selection::resolve_selection(&self.store, concept_id, sense_ids).await
    }

    /// Senses of `concept_id` in `languages` with their status and provenance
    /// (entry detail and FR-019).
    pub async fn senses_for_concept(
        &self,
        concept_id: ConceptId,
        languages: &[LanguageTag],
    ) -> Result<Vec<SenseView>, KnowledgeStoreError> {
        selection::senses_for_concept(&self.store, concept_id, languages).await
    }

    /// Gloss, subject type and category of a stored sense of `concept_id`
    /// (entry detail).
    pub async fn sense_details(
        &self,
        concept_id: ConceptId,
        sense_id: SenseId,
    ) -> Result<Option<SenseDetails>, KnowledgeStoreError> {
        selection::sense_details(&self.store, concept_id, sense_id).await
    }
}

/// Storage-first lookup (T030) over the runtime `lewo_knowledge` pool, its free-quota
/// ledger and the sources enabled by `LEWO_KNOWLEDGE_SOURCES`.
#[derive(Clone)]
pub struct KnowledgeLookupRuntime {
    store: PgLookupStore,
    quota: PgQuotaLedger,
    registry: SourceRegistry,
    telemetry: Arc<dyn LookupTelemetry>,
}

/// Why [`KnowledgeLookupRuntime`] cannot be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KnowledgeLookupSetupError {
    /// A source adapter declaration is invalid.
    Source,
    /// The `LEWO_KNOWLEDGE_SOURCES` value is refused.
    Registry(RegistryError),
}

impl KnowledgeLookupRuntime {
    /// `sources` is the raw `LEWO_KNOWLEDGE_SOURCES` value (unset selects the default).
    /// `languages` are the tags of the language catalogue in catalogue order, which the
    /// dictionary source declares (030 data-model.md, Declared languages).
    pub fn new(
        pool: PgPool,
        sources: Option<&str>,
        languages: Vec<String>,
    ) -> Result<Self, KnowledgeLookupSetupError> {
        let wiktionary: Arc<dyn KnowledgeSource> = Arc::new(
            WiktionarySource::new(pool.clone(), languages)
                .map_err(|_| KnowledgeLookupSetupError::Source)?,
        );
        let registry = SourceRegistry::from_config(sources, &[wiktionary])
            .map_err(KnowledgeLookupSetupError::Registry)?;
        Ok(Self {
            store: PgLookupStore::new(pool.clone()),
            quota: PgQuotaLedger::new(pool),
            registry,
            telemetry: Arc::new(NoLookupTelemetry),
        })
    }

    /// Reports source calls, quota skips and quota used ratios to `telemetry`.
    #[must_use]
    pub fn with_telemetry(mut self, telemetry: Arc<dyn LookupTelemetry>) -> Self {
        self.telemetry = telemetry;
        self
    }

    /// Looks up a typed form for the requested languages (FR-002, FR-003).
    pub async fn lookup(&self, request: &LookupRequest) -> Result<LookupResult, LookupError> {
        lookup::lookup_observed(
            &self.store,
            &self.quota,
            &self.registry,
            self.telemetry.as_ref(),
            request,
        )
        .await
    }

    /// Enabled sources with their active version, licence and change notice, in
    /// registry order (FR-020).
    pub async fn data_sources(&self) -> Result<Vec<SourceSummary>, KnowledgeStoreError> {
        data_sources::data_sources(&self.store, &self.registry).await
    }

    /// Asks the sources for the `languages` in which `concept_id` has no served
    /// sense, stores what they supply with provenance and returns the served senses
    /// of the concept in `languages` (FR-019).
    pub async fn fill_missing(
        &self,
        concept_id: ConceptId,
        languages: &[LanguageTag],
    ) -> Result<Vec<SenseView>, KnowledgeStoreError> {
        fill_missing::fill_missing(
            &self.store,
            &self.quota,
            &self.registry,
            self.telemetry.as_ref(),
            concept_id,
            languages,
        )
        .await
    }
}
