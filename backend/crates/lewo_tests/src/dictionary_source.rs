//! Builders of the Wiktionary dictionary source for the test suites (non-production).
//!
//! Suites build the declaration, the source and the lookup runtime only through these
//! functions, so that the declared languages are set in one place: the tags of the
//! embedded language catalogue in the order of its options, as in production.

use api_runtime::composition::knowledge_import::dictionary_languages;
use knowledge::application::ports::SourceDeclaration;
use knowledge::domain::DomainError;
use knowledge::infrastructure::wiktionary_source::{WiktionarySource, wiktionary_declaration};
use knowledge::interface::{KnowledgeLookupRuntime, KnowledgeLookupSetupError};
use sqlx::PgPool;

/// The declaration of the Wiktionary source.
pub fn declaration() -> Result<SourceDeclaration, DomainError> {
    wiktionary_declaration(languages())
}

/// The Wiktionary source over `pool`.
pub fn source(pool: PgPool) -> Result<WiktionarySource, DomainError> {
    WiktionarySource::new(pool, languages())
}

/// The lookup runtime over `pool` with the optional source list `sources`.
pub fn lookup_runtime(
    pool: PgPool,
    sources: Option<&str>,
) -> Result<KnowledgeLookupRuntime, KnowledgeLookupSetupError> {
    KnowledgeLookupRuntime::new(pool, sources, languages())
}

/// The tags of the embedded language catalogue in the order of its options, read by the
/// same function as the production composition. The catalogue is compiled in, so a
/// failure is a broken build of the test suites.
fn languages() -> Vec<String> {
    dictionary_languages().expect("embedded language catalogue")
}
