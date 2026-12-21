//! Owner-scoped `learning` export contribution (FR-022).
//!
//! The contribution holds every unit of one owner with its selections. Knowledge
//! records are named only by opaque identifiers (ADR 0002). An owner without units,
//! known or not, gets an empty contribution.

use std::sync::Arc;

use shared_kernel::ProductUserId;

use super::ports::{EntryRecord, PortUnavailable, UnitStore};

/// Personal data of exactly one owner held by `learning`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearningExportContribution {
    pub product_user_id: ProductUserId,
    /// Every unit with its selections, newest first.
    pub units: Vec<EntryRecord>,
}

/// Reads the module-owned export contribution.
#[derive(Clone)]
pub struct ExportContribution {
    store: Arc<dyn UnitStore>,
}

impl ExportContribution {
    #[must_use]
    pub fn new(store: Arc<dyn UnitStore>) -> Self {
        Self { store }
    }

    /// Loads all units of `owner` in one session, so the result is one consistent state.
    pub async fn contribute(
        &self,
        owner: ProductUserId,
    ) -> Result<LearningExportContribution, PortUnavailable> {
        let mut session = self.store.begin(owner).await?;
        // No page limit: an owner has at most 10,000 units (FR-010).
        let units = session.units_after(None, u32::MAX).await?;
        Ok(LearningExportContribution {
            product_user_id: owner,
            units,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use shared_kernel::ServerInstant;

    use super::*;
    use crate::application::save_entry::tests::{FakeStore, tag, version};
    use crate::domain::learning_unit::{ConceptId, LanguageSetId, LearningUnitId, SenseId};

    #[tokio::test]
    async fn export_holds_every_unit_with_its_selections() {
        let owner = ProductUserId::from_bytes([7; 16]);
        let units: Vec<EntryRecord> = (0..120)
            .rev()
            .map(|id| EntryRecord {
                unit_id: LearningUnitId::from_bytes([id; 16]),
                concept_id: ConceptId::from_bytes([id; 16]),
                language_set_id: LanguageSetId::from_bytes([9; 16]),
                language_set_version: version(1),
                typed_language: tag("en"),
                selections: BTreeMap::from([(tag("en"), SenseId::from_bytes([id; 16]))]),
                created_at: ServerInstant::from_unix_micros(i64::from(id)),
            })
            .collect();
        let store = FakeStore::default();
        store.0.lock().expect("lock").units.clone_from(&units);
        let export = ExportContribution::new(Arc::new(store));
        assert_eq!(
            export.contribute(owner).await,
            Ok(LearningExportContribution {
                product_user_id: owner,
                units,
            })
        );
    }
}
