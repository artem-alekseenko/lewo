//! `Lexeme`, `SubjectType` and `LexicalCategory` (data-model.md, DM-005).

use super::DomainError;
use super::language::LanguageTag;
use super::normalization::normalize;

uuid_id!(
    /// Identifier of a [`Lexeme`].
    LexemeId
);

/// Kind of learning subject. `GrammarPattern` is never produced in 018.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SubjectType {
    Word,
    Expression,
    GrammarPattern,
}

impl SubjectType {
    /// Stored value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Word => "word",
            Self::Expression => "expression",
            Self::GrammarPattern => "grammar_pattern",
        }
    }

    /// Parses a stored value.
    pub fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "word" => Ok(Self::Word),
            "expression" => Ok(Self::Expression),
            "grammar_pattern" => Ok(Self::GrammarPattern),
            _ => Err(DomainError::UnknownSubjectType),
        }
    }
}

/// Version of the closed [`LexicalCategory`] list.
pub const LEXICAL_CATEGORY_LIST_VERSION: u32 = 1;

/// Closed, versioned list of lexical categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LexicalCategory {
    Noun,
    Verb,
    Adjective,
    Adverb,
    Pronoun,
    Preposition,
    Conjunction,
    Numeral,
    Interjection,
    Particle,
    Other,
}

impl LexicalCategory {
    /// Every category of list version [`LEXICAL_CATEGORY_LIST_VERSION`].
    pub const ALL: [Self; 11] = [
        Self::Noun,
        Self::Verb,
        Self::Adjective,
        Self::Adverb,
        Self::Pronoun,
        Self::Preposition,
        Self::Conjunction,
        Self::Numeral,
        Self::Interjection,
        Self::Particle,
        Self::Other,
    ];

    /// Stored value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Noun => "noun",
            Self::Verb => "verb",
            Self::Adjective => "adjective",
            Self::Adverb => "adverb",
            Self::Pronoun => "pronoun",
            Self::Preposition => "preposition",
            Self::Conjunction => "conjunction",
            Self::Numeral => "numeral",
            Self::Interjection => "interjection",
            Self::Particle => "particle",
            Self::Other => "other",
        }
    }

    /// Parses a stored value; values off the list are rejected.
    pub fn parse(value: &str) -> Result<Self, DomainError> {
        Self::ALL
            .into_iter()
            .find(|category| category.as_str() == value)
            .ok_or(DomainError::UnknownLexicalCategory)
    }

    /// Maps a source value to the list; unknown values map to [`Self::Other`].
    #[must_use]
    pub fn from_source(value: &str) -> Self {
        Self::parse(value).unwrap_or(Self::Other)
    }
}

/// A written form in one language. Identity is (language, normalized form,
/// subject type, category) under `lexeme-normalization/1` (DM-005).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lexeme {
    id: LexemeId,
    language: LanguageTag,
    normalized_form: String,
    display_form: String,
    subject_type: SubjectType,
    category: Option<LexicalCategory>,
}

impl Lexeme {
    /// Builds a lexeme from `form`, normalized for `language`.
    pub fn new(
        id: LexemeId,
        language: LanguageTag,
        form: &str,
        subject_type: SubjectType,
        category: Option<LexicalCategory>,
    ) -> Result<Self, DomainError> {
        let normalized = normalize(language.as_str(), form)?;
        Ok(Self {
            id,
            language,
            normalized_form: normalized.normalized().to_owned(),
            display_form: normalized.display().to_owned(),
            subject_type,
            category,
        })
    }

    #[must_use]
    pub const fn id(&self) -> LexemeId {
        self.id
    }

    #[must_use]
    pub const fn language(&self) -> &LanguageTag {
        &self.language
    }

    /// Case-folded form used in identity.
    #[must_use]
    pub fn normalized_form(&self) -> &str {
        &self.normalized_form
    }

    /// NFC, trimmed form shown to users.
    #[must_use]
    pub fn display_form(&self) -> &str {
        &self.display_form
    }

    #[must_use]
    pub const fn subject_type(&self) -> SubjectType {
        self.subject_type
    }

    #[must_use]
    pub const fn category(&self) -> Option<LexicalCategory> {
        self.category
    }
}
