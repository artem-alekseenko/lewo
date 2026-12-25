//! Builders of the Wiktionary dictionary source for the test suites (non-production).
//!
//! Suites build the declaration, the source and the lookup runtime only through these
//! functions, so that the declared languages are set in one place.

use knowledge::application::ports::SourceDeclaration;
use knowledge::domain::DomainError;
use knowledge::infrastructure::wiktionary_source::{WiktionarySource, wiktionary_declaration};
use knowledge::interface::{KnowledgeLookupRuntime, KnowledgeLookupSetupError};
use sqlx::PgPool;

/// The declaration of the Wiktionary source.
pub fn declaration() -> Result<SourceDeclaration, DomainError> {
    wiktionary_declaration()
}

/// The Wiktionary source over `pool`.
pub fn source(pool: PgPool) -> Result<WiktionarySource, DomainError> {
    WiktionarySource::new(pool)
}

/// The lookup runtime over `pool` with the optional source list `sources`.
pub fn lookup_runtime(
    pool: PgPool,
    sources: Option<&str>,
) -> Result<KnowledgeLookupRuntime, KnowledgeLookupSetupError> {
    KnowledgeLookupRuntime::new(pool, sources)
}
