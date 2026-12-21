//! `LanguageTag` (data-model.md, FR-001).
//!
//! A `LanguageTag` is a catalogue BCP 47 tag. It can only be constructed
//! through a [`LanguageCatalogue`], which the application layer backs with the
//! `language_profile` catalogue interface. The domain does not depend on that
//! module; it only states the membership question.

use super::DomainError;

const MIN_TAG_CHARS: usize = 2;
const MAX_TAG_CHARS: usize = 35;
const MAX_SUBTAG_CHARS: usize = 8;

/// The catalogue of supported languages, as seen by the knowledge domain.
pub trait LanguageCatalogue {
    /// Whether `tag` is a language option of the catalogue, compared exactly.
    fn contains(&self, tag: &str) -> bool;
}

/// A well-formed BCP 47 language tag that is a catalogue option, kept exactly
/// as given.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LanguageTag(String);

impl LanguageTag {
    /// Validates `value` against BCP 47 syntax (2 to 35 characters, a 2- or
    /// 3-letter primary language subtag, then subtags of 1 to 8 ASCII letters
    /// or digits separated by `-`) and then requires catalogue membership.
    pub fn parse(value: &str, catalogue: &dyn LanguageCatalogue) -> Result<Self, DomainError> {
        if !is_well_formed(value) {
            return Err(DomainError::InvalidLanguageTag);
        }
        if !catalogue.contains(value) {
            return Err(DomainError::LanguageNotInCatalogue);
        }
        Ok(Self(value.to_owned()))
    }

    /// The tag as given.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_well_formed(value: &str) -> bool {
    if !(MIN_TAG_CHARS..=MAX_TAG_CHARS).contains(&value.len()) {
        return false;
    }
    let mut subtags = value.split('-');
    let primary = subtags.next().unwrap_or_default();
    if !(2..=3).contains(&primary.len()) || !primary.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    subtags.all(|subtag| {
        (1..=MAX_SUBTAG_CHARS).contains(&subtag.len())
            && subtag.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

#[cfg(test)]
mod tests {
    use super::{DomainError, LanguageCatalogue, LanguageTag};

    struct Fixed(&'static [&'static str]);

    impl LanguageCatalogue for Fixed {
        fn contains(&self, tag: &str) -> bool {
            self.0.contains(&tag)
        }
    }

    const CATALOGUE: Fixed = Fixed(&["en", "sr-Latn"]);

    #[test]
    fn accepts_catalogue_tags() {
        assert_eq!(
            LanguageTag::parse("sr-Latn", &CATALOGUE).map(|t| t.0),
            Ok("sr-Latn".to_owned())
        );
    }

    #[test]
    fn rejects_well_formed_tag_outside_catalogue() {
        assert_eq!(
            LanguageTag::parse("en-1", &CATALOGUE),
            Err(DomainError::LanguageNotInCatalogue)
        );
        assert_eq!(
            LanguageTag::parse("de", &CATALOGUE),
            Err(DomainError::LanguageNotInCatalogue)
        );
    }

    #[test]
    fn rejects_malformed_tag() {
        assert_eq!(
            LanguageTag::parse("e", &CATALOGUE),
            Err(DomainError::InvalidLanguageTag)
        );
        assert_eq!(
            LanguageTag::parse("en--x", &CATALOGUE),
            Err(DomainError::InvalidLanguageTag)
        );
    }
}
