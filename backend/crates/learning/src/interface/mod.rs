//! Inbound adapter boundary for `learning`.
//!
//! Construction and inbound-adapter boundaries. Domain rules remain in `domain`.

pub mod deletion;
pub mod export;

use std::sync::Arc;

use sqlx::PgPool;

use crate::application::outbox::LearningOutbox;
use crate::application::ports::UnitStore;
use crate::infrastructure::outbox_store::PgLearningOutbox;
use crate::infrastructure::unit_store::PgUnitStore;

/// `UnitStore` over the runtime `lewo_learning` pool, for `api_runtime` composition.
#[must_use]
pub fn unit_store(pool: PgPool) -> Arc<dyn UnitStore> {
    Arc::new(PgUnitStore::new(pool))
}

/// `LearningOutbox` over the runtime `lewo_learning` pool, for the delivery worker of
/// `api_runtime` (research R8).
#[must_use]
pub fn learning_outbox(pool: PgPool) -> Arc<dyn LearningOutbox> {
    Arc::new(PgLearningOutbox::new(pool))
}
