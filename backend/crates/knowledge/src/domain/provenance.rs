//! Provenance entries (data-model.md, FR-013, ADR 0003 section 6).

use shared_kernel::ServerInstant;

use super::DomainError;

const MAX_SOURCE_ID_CHARS: usize = 64;
const MAX_LICENCE_CHARS: usize = 64;
const MAX_ATTRIBUTION_URL_CHARS: usize = 2048;
const MAX_RULE_VERSION_CHARS: usize = 64;

uuid_id!(
    /// Identifier of one imported or fetched version of a source.
    SourceVersionId
);

/// Source id: lowercase ASCII letters and digits in `-`-separated groups, at most
/// 64 characters, for example `wiktionary-en-wiktextract`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceId(String);

impl SourceId {
    pub fn parse(value: &str) -> Result<Self, DomainError> {
        let well_formed = value.len() <= MAX_SOURCE_ID_CHARS
            && value.split('-').all(|group| {
                !group.is_empty()
                    && group
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            });
        if !well_formed {
            return Err(DomainError::InvalidSourceId);
        }
        Ok(Self(value.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// SPDX licence identifier or expression of 1 to 64 printable ASCII characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Licence(String);

impl Licence {
    pub fn parse(value: &str) -> Result<Self, DomainError> {
        let well_formed = (1..=MAX_LICENCE_CHARS).contains(&value.len())
            && value.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
            && value.trim() == value;
        if !well_formed {
            return Err(DomainError::InvalidLicence);
        }
        Ok(Self(value.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// `https://` URL of the source entry, at most 2,048 characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AttributionUrl(String);

impl AttributionUrl {
    pub fn parse(value: &str) -> Result<Self, DomainError> {
        let well_formed = value.len() > "https://".len()
            && value.starts_with("https://")
            && value.chars().count() <= MAX_ATTRIBUTION_URL_CHARS
            && !value.chars().any(|c| c.is_whitespace() || c.is_control());
        if !well_formed {
            return Err(DomainError::InvalidAttributionUrl);
        }
        Ok(Self(value.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Version of a rule, for example `lexeme-normalization/1`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RuleVersion(String);

impl RuleVersion {
    pub fn parse(value: &str) -> Result<Self, DomainError> {
        let well_formed = (1..=MAX_RULE_VERSION_CHARS).contains(&value.chars().count())
            && !value.chars().any(|c| c.is_whitespace() || c.is_control());
        if !well_formed {
            return Err(DomainError::InvalidRuleVersion);
        }
        Ok(Self(value.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Rule versions that produced a record (data-model.md rule versions).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RuleVersions {
    pub normalization: RuleVersion,
    pub mapping: RuleVersion,
    pub combining: RuleVersion,
}

/// How a form that the source does not list was derived from one it lists, for
/// example `sr-cyrl-latn/1` from a Serbian Cyrillic display form (020 FR-008).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Derivation {
    /// Rule that derived the form.
    pub rule: RuleVersion,
    /// Display form the derived form comes from.
    pub derived_from: String,
}

/// One confirming source of a knowledge record. Each field is validated by its type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProvenanceEntry {
    pub source_id: SourceId,
    pub declaration_version: u32,
    pub source_version_id: SourceVersionId,
    pub licence: Licence,
    pub attribution_url: AttributionUrl,
    pub retrieved_at: ServerInstant,
    pub rule_versions: RuleVersions,
    /// Set on the provenance of a sense whose form this source derived (020
    /// FR-008). It never adds support (DM-003).
    pub derivation: Option<Derivation>,
}
