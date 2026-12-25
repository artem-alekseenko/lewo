//! Domain layer for `knowledge`.
//!
//! Framework-independent product rules and value types.
//! May depend on `std` and approved `shared_kernel` abstractions only.
//!
//! Must not import Axum, SQLx, Serde wire-model derives, Firebase, OpenTelemetry,
//! HTTP, database, runtime configuration, or other modules' infrastructure/interface.

use std::fmt;

use normalization::NormalizationError;

/// Declares an opaque UUID identifier issued by the repository (UUIDv7).
macro_rules! uuid_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name([u8; 16]);

        impl $name {
            /// Constructs from raw UUID bytes.
            #[must_use]
            pub const fn from_bytes(bytes: [u8; 16]) -> Self {
                Self(bytes)
            }

            /// Borrows the underlying UUID bytes.
            #[must_use]
            pub const fn as_bytes(&self) -> &[u8; 16] {
                &self.0
            }
        }
    };
}

pub mod concept;
pub mod frequency;
pub mod language;
pub mod lexeme;
pub mod normalization;
pub mod provenance;
pub mod sense;
pub mod serbian;
pub mod spelling_template;

/// Why a knowledge domain value cannot be constructed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DomainError {
    /// The language tag is not a well-formed BCP 47 tag.
    InvalidLanguageTag,
    /// The language tag is well formed but not a language catalogue option.
    LanguageNotInCatalogue,
    /// The form fails `lexeme-normalization/1`.
    Form(NormalizationError),
    /// The value is not a known subject type.
    UnknownSubjectType,
    /// The value is not on the lexical category list.
    UnknownLexicalCategory,
    /// The gloss is empty or longer than 1,000 characters.
    InvalidGloss,
    /// The source id is not lowercase kebab-case of at most 64 characters.
    InvalidSourceId,
    /// The licence is not a 1 to 64 character SPDX identifier.
    InvalidLicence,
    /// The attribution URL is not an `https://` URL of at most 2,048 characters.
    InvalidAttributionUrl,
    /// The rule version is empty or longer than 64 characters.
    InvalidRuleVersion,
    /// Two provenance entries of one record come from the same source.
    DuplicateProvenanceSource,
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLanguageTag => f.write_str("language tag is not well formed"),
            Self::LanguageNotInCatalogue => f.write_str("language is not in the catalogue"),
            Self::Form(error) => write!(f, "form is invalid: {error}"),
            Self::UnknownSubjectType => f.write_str("subject type is unknown"),
            Self::UnknownLexicalCategory => f.write_str("lexical category is unknown"),
            Self::InvalidGloss => f.write_str("gloss must have 1 to 1,000 characters"),
            Self::InvalidSourceId => f.write_str("source id is not well formed"),
            Self::InvalidLicence => f.write_str("licence is not an SPDX identifier"),
            Self::InvalidAttributionUrl => f.write_str("attribution URL is not well formed"),
            Self::InvalidRuleVersion => f.write_str("rule version is not well formed"),
            Self::DuplicateProvenanceSource => {
                f.write_str("record has two provenance entries from one source")
            }
        }
    }
}

impl std::error::Error for DomainError {}

impl From<NormalizationError> for DomainError {
    fn from(error: NormalizationError) -> Self {
        Self::Form(error)
    }
}
