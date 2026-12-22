//! Use case `data_sources`: the "About the data" list (data-model.md public
//! interface, FR-020, AC-US6-001).

use async_trait::async_trait;
use shared_kernel::ServerInstant;

use super::ports::store::KnowledgeStoreError;
use super::registry::SourceRegistry;
use crate::domain::provenance::{Licence, SourceId};

/// One source with its active version and the declaration of that version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSummary {
    pub source_id: SourceId,
    pub source_name: String,
    pub active_version_label: String,
    pub activated_at: ServerInstant,
    pub licence: Licence,
    pub licence_url: String,
    pub change_notice: String,
}

/// Read of the active source versions.
#[async_trait]
pub trait ActiveSourceStore: Send + Sync {
    /// Every source with an active version, enabled or not, in any order.
    async fn active_sources(&self) -> Result<Vec<SourceSummary>, KnowledgeStoreError>;

    /// Every loaded frequency source in source id order; its version is the loaded
    /// file and its activation time the import time (feature 020 FR-020).
    async fn frequency_sources(&self) -> Result<Vec<SourceSummary>, KnowledgeStoreError>;
}

/// Enabled sources with their active version, in registry order, then the loaded
/// frequency sources. An enabled source without an active version supplies no data
/// yet, so it is not listed.
pub async fn data_sources(
    store: &dyn ActiveSourceStore,
    registry: &SourceRegistry,
) -> Result<Vec<SourceSummary>, KnowledgeStoreError> {
    let active = store.active_sources().await?;
    let mut sources: Vec<SourceSummary> = registry
        .sources()
        .iter()
        .filter_map(|source| {
            let id = &source.declaration().source_id;
            active.iter().find(|summary| summary.source_id == *id)
        })
        .cloned()
        .collect();
    sources.extend(store.frequency_sources().await?);
    Ok(sources)
}
