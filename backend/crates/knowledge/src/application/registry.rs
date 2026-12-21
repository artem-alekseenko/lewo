//! Source registry configured by `LEWO_KNOWLEDGE_SOURCES` (ADR 0003 section 1, FR-011).
//!
//! The configuration value is a comma-separated, ordered list of source ids. The
//! registry keeps only listed sources, in list order. A source that is not listed is
//! disabled. The runtime reads the variable and passes its value here.

use std::fmt;
use std::sync::Arc;

use super::ports::source::{KnowledgeSource, SourceKind, StoragePermission};
use crate::domain::provenance::SourceId;

/// Name of the configuration variable that lists enabled sources in order.
pub const KNOWLEDGE_SOURCES_ENV: &str = "LEWO_KNOWLEDGE_SOURCES";

/// Source list used when `LEWO_KNOWLEDGE_SOURCES` is not set.
pub const DEFAULT_KNOWLEDGE_SOURCES: &str = "wiktionary-en-wiktextract";

/// Why the registry cannot be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    /// The configured list names no source.
    EmptyList,
    /// A list entry is not a well-formed source id.
    InvalidSourceId(String),
    /// A source id appears twice in the list.
    DuplicateSource(SourceId),
    /// No adapter declares the listed source id.
    UnknownSource(SourceId),
    /// The source is `machine_learned`, which is AI and outside feature 018.
    MachineLearnedSource(SourceId),
    /// The source is `transient`; its results may never enter the knowledge base.
    TransientSource(SourceId),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyList => write!(f, "{KNOWLEDGE_SOURCES_ENV} lists no source"),
            Self::InvalidSourceId(entry) => {
                write!(
                    f,
                    "{KNOWLEDGE_SOURCES_ENV} entry `{entry}` is not a source id"
                )
            }
            Self::DuplicateSource(id) => write!(f, "source `{}` is listed twice", id.as_str()),
            Self::UnknownSource(id) => write!(f, "source `{}` is not available", id.as_str()),
            Self::MachineLearnedSource(id) => {
                write!(f, "source `{}` is machine_learned", id.as_str())
            }
            Self::TransientSource(id) => write!(f, "source `{}` is transient", id.as_str()),
        }
    }
}

impl std::error::Error for RegistryError {}

/// Parses the value of `LEWO_KNOWLEDGE_SOURCES` into an ordered list of source ids.
///
/// An unset value yields [`DEFAULT_KNOWLEDGE_SOURCES`]. Entries are trimmed.
pub fn parse_source_list(value: Option<&str>) -> Result<Vec<SourceId>, RegistryError> {
    let value = value.unwrap_or(DEFAULT_KNOWLEDGE_SOURCES);
    if value.trim().is_empty() {
        return Err(RegistryError::EmptyList);
    }
    let mut ids: Vec<SourceId> = Vec::new();
    for entry in value.split(',').map(str::trim) {
        let id =
            SourceId::parse(entry).map_err(|_| RegistryError::InvalidSourceId(entry.to_owned()))?;
        if ids.contains(&id) {
            return Err(RegistryError::DuplicateSource(id));
        }
        ids.push(id);
    }
    Ok(ids)
}

/// Enabled sources in registry order.
#[derive(Clone)]
pub struct SourceRegistry {
    sources: Vec<Arc<dyn KnowledgeSource>>,
}

impl SourceRegistry {
    /// Builds the registry from the `LEWO_KNOWLEDGE_SOURCES` value and the
    /// available adapters.
    pub fn from_config(
        value: Option<&str>,
        available: &[Arc<dyn KnowledgeSource>],
    ) -> Result<Self, RegistryError> {
        Self::build(&parse_source_list(value)?, available)
    }

    /// Enables the adapters named by `order`, in that order. Refuses unknown,
    /// `machine_learned` and `transient` sources.
    pub fn build(
        order: &[SourceId],
        available: &[Arc<dyn KnowledgeSource>],
    ) -> Result<Self, RegistryError> {
        let mut sources = Vec::with_capacity(order.len());
        for id in order {
            let source = available
                .iter()
                .find(|source| source.declaration().source_id == *id)
                .ok_or_else(|| RegistryError::UnknownSource(id.clone()))?;
            let declaration = source.declaration();
            if declaration.kind == SourceKind::MachineLearned {
                return Err(RegistryError::MachineLearnedSource(id.clone()));
            }
            if declaration.storage_permission == StoragePermission::Transient {
                return Err(RegistryError::TransientSource(id.clone()));
            }
            sources.push(Arc::clone(source));
        }
        Ok(Self { sources })
    }

    /// Enabled sources in registry order.
    #[must_use]
    pub fn sources(&self) -> &[Arc<dyn KnowledgeSource>] {
        &self.sources
    }
}

impl fmt::Debug for SourceRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(
                self.sources
                    .iter()
                    .map(|source| source.declaration().source_id.as_str()),
            )
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use async_trait::async_trait;

    use super::{RegistryError, SourceRegistry, parse_source_list};
    use crate::application::ports::source::{
        KnowledgeSource, PrivacyClass, SourceAnswer, SourceDeclaration, SourceError, SourceKind,
        SourceRequest, StoragePermission,
    };
    use crate::domain::provenance::{Licence, SourceId};

    struct Fake(SourceDeclaration);

    #[async_trait]
    impl KnowledgeSource for Fake {
        fn declaration(&self) -> &SourceDeclaration {
            &self.0
        }

        async fn lookup(&self, _: &SourceRequest) -> Result<SourceAnswer, SourceError> {
            Err(SourceError::Unavailable)
        }
    }

    fn fake(id: &str, kind: SourceKind, storage: StoragePermission) -> Arc<dyn KnowledgeSource> {
        Arc::new(Fake(SourceDeclaration {
            source_id: SourceId::parse(id).expect("source id"),
            declaration_version: 1,
            licence: Licence::parse("CC-BY-SA-4.0").expect("licence"),
            storage_permission: storage,
            kind,
            languages: vec!["en".to_owned()],
            privacy_class: PrivacyClass::Local,
            quota: None,
            attribution_template: "https://example.org/{form}".to_owned(),
        }))
    }

    fn id(value: &str) -> SourceId {
        SourceId::parse(value).expect("source id")
    }

    #[test]
    fn unset_value_yields_default_list() {
        assert_eq!(
            parse_source_list(None),
            Ok(vec![id("wiktionary-en-wiktextract")])
        );
    }

    #[test]
    fn list_keeps_order_and_rejects_bad_entries() {
        assert_eq!(
            parse_source_list(Some(" b , a")),
            Ok(vec![id("b"), id("a")])
        );
        assert_eq!(parse_source_list(Some(" ")), Err(RegistryError::EmptyList));
        assert_eq!(
            parse_source_list(Some("a,,b")),
            Err(RegistryError::InvalidSourceId(String::new()))
        );
        assert_eq!(
            parse_source_list(Some("a,a")),
            Err(RegistryError::DuplicateSource(id("a")))
        );
    }

    #[test]
    fn build_enables_listed_store_dictionaries_in_order() {
        let available = [
            fake("a", SourceKind::Dictionary, StoragePermission::Store),
            fake("b", SourceKind::Dictionary, StoragePermission::Store),
            fake("c", SourceKind::Dictionary, StoragePermission::Store),
        ];
        let registry = SourceRegistry::from_config(Some("c,a"), &available).expect("registry");
        let ids: Vec<&str> = registry
            .sources()
            .iter()
            .map(|source| source.declaration().source_id.as_str())
            .collect();
        assert_eq!(ids, ["c", "a"]);
    }

    #[test]
    fn build_refuses_machine_learned_transient_and_unknown_sources() {
        let available = [
            fake("ml", SourceKind::MachineLearned, StoragePermission::Store),
            fake("tr", SourceKind::Dictionary, StoragePermission::Transient),
        ];
        assert_eq!(
            SourceRegistry::from_config(Some("ml"), &available).map(|_| ()),
            Err(RegistryError::MachineLearnedSource(id("ml")))
        );
        assert_eq!(
            SourceRegistry::from_config(Some("tr"), &available).map(|_| ()),
            Err(RegistryError::TransientSource(id("tr")))
        );
        assert_eq!(
            SourceRegistry::from_config(None, &available).map(|_| ()),
            Err(RegistryError::UnknownSource(id(
                "wiktionary-en-wiktextract"
            )))
        );
    }
}
