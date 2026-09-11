//! Module-owned issued-document timing lookup for event ingestion (ADR-0007).

use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::ProductUserId;
use sqlx::PgPool;
use thiserror::Error;

use crate::application::IssuedDocumentTimingContext;
use crate::domain::screen_document::ScreenDocumentId;
use crate::infrastructure::repositories::issued_document_timing_adapter::SqlxIssuedDocumentTimingLookup;

/// Fail-closed lookup of server-issued document bindings. Binding values are never logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum IssuedDocumentTimingLookupError {
    #[error("issued document timing lookup is unavailable")]
    Unavailable,
}

/// Fail-closed lookup of server-issued document timing bindings.
#[async_trait]
pub trait IssuedDocumentTimingLookup: Send + Sync {
    async fn lookup(
        &self,
        owner: ProductUserId,
        document_id: ScreenDocumentId,
    ) -> Result<Option<IssuedDocumentTimingContext>, IssuedDocumentTimingLookupError>;
}

/// Construct the production issued-document timing lookup from an onboarding pool.
#[must_use]
pub fn issued_document_timing_lookup(pool: PgPool) -> Arc<dyn IssuedDocumentTimingLookup> {
    Arc::new(SqlxIssuedDocumentTimingLookup::new(pool))
}
