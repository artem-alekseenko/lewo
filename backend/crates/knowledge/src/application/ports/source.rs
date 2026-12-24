//! `KnowledgeSource` port, `SourceDeclaration` and `QuotaPolicy`
//! (ADR 0003 sections 1 and 2, data-model.md, FR-011).

use std::fmt;

use async_trait::async_trait;

use crate::domain::language::LanguageTag;
use crate::domain::lexeme::LexicalCategory;
use crate::domain::provenance::{AttributionUrl, Derivation, Licence, SourceId, SourceVersionId};
use crate::domain::sense::Gloss;

/// Whether results of a source may enter the knowledge base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StoragePermission {
    Store,
    Transient,
}

/// What produces the answers of a source. `MachineLearned` is AI (Principle VII).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    Dictionary,
    MachineLearned,
}

/// Whether user-typed text leaves LEWO when the source is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PrivacyClass {
    Local,
    ThirdParty,
}

/// Unit in which a free quota is counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QuotaUnit {
    Requests,
    Characters,
}

/// Quota period and its reset rule. Periods reset at UTC boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QuotaPeriod {
    HourlyUtc,
    DailyUtc,
    CalendarMonthUtc,
}

/// What a free quota is counted against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QuotaScope {
    PerKey,
    PerOutgoingIp,
}

/// Share of the free quota LEWO may use, in whole percent from 1 to 100.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QuotaMargin(u8);

impl QuotaMargin {
    /// The default safety margin of 90% (ADR 0003 section 2).
    pub const DEFAULT: Self = Self(90);

    /// Accepts 1 to 100 percent.
    #[must_use]
    pub const fn from_percent(percent: u8) -> Option<Self> {
        if matches!(percent, 1..=100) {
            Some(Self(percent))
        } else {
            None
        }
    }

    #[must_use]
    pub const fn percent(self) -> u8 {
        self.0
    }
}

impl Default for QuotaMargin {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Declared free quota of a source (ADR 0003 section 2).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct QuotaPolicy {
    pub unit: QuotaUnit,
    pub limit: u64,
    pub period: QuotaPeriod,
    pub scope: QuotaScope,
    pub margin: QuotaMargin,
}

/// Versioned declaration of one source (ADR 0003 section 1).
///
/// A local snapshot declares no quota (`quota: None`) and skips the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceDeclaration {
    pub source_id: SourceId,
    pub declaration_version: u32,
    pub licence: Licence,
    pub storage_permission: StoragePermission,
    pub kind: SourceKind,
    /// Supported BCP 47 language tags.
    pub languages: Vec<String>,
    pub privacy_class: PrivacyClass,
    pub quota: Option<QuotaPolicy>,
    /// Template of the attribution URL of one source entry.
    pub attribution_template: String,
}

/// One question to a source: a lookup key and the languages to translate into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRequest {
    pub language: LanguageTag,
    /// Lookup key produced by `lexeme-normalization/1`.
    pub lookup_key: String,
    pub target_languages: Vec<LanguageTag>,
}

/// One translation of a source sense.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceTranslation {
    pub language: LanguageTag,
    pub display_form: String,
    /// Set when the source derived this form instead of listing it.
    pub derivation: Option<Derivation>,
}

/// One sense as a source returned it, before combining (ADR 0003 section 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSense {
    /// Identifier of the sense inside the source.
    pub source_sense_key: String,
    pub display_form: String,
    /// Set when the source derived `display_form` instead of listing it.
    pub derivation: Option<Derivation>,
    pub lexical_category: LexicalCategory,
    pub gloss: Gloss,
    pub attribution_url: AttributionUrl,
    pub translations: Vec<SourceTranslation>,
}

/// Answer of a source for one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceAnswer {
    pub source_version_id: SourceVersionId,
    pub senses: Vec<SourceSense>,
}

/// One sense of a form that names its full word, such as a clipping or an
/// alternative spelling (025 FR-004).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlternativeForm {
    /// The full word named by the sense.
    pub full_word: String,
    /// English gloss of the sense that names the full word.
    pub gloss: Gloss,
}

/// What a form link says the other word is (028 data-model.md, Form link).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FormLinkKind {
    /// The sense names the base word of an inflected form.
    Inflection,
    /// The sense names the full word of a clipping or an alternative spelling.
    Alternative,
}

/// One link of a sense of a form to another word, with the gloss of that sense.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormLink {
    pub kind: FormLinkKind,
    /// The base word or full word named by the sense.
    pub word: String,
    /// English gloss of the linking sense.
    pub gloss: Gloss,
}

/// Why a source gave no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceError {
    /// The source has no usable version or cannot be reached.
    Unavailable,
    /// The source has no active version (FM-008).
    NoActiveVersion,
    /// The provider reported its quota as exceeded.
    QuotaExceeded,
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("knowledge source is unavailable"),
            Self::NoActiveVersion => f.write_str("knowledge source has no active version"),
            Self::QuotaExceeded => f.write_str("knowledge source quota is exceeded"),
        }
    }
}

impl std::error::Error for SourceError {}

/// Provider-neutral port to one external knowledge source (ADR 0003 section 1).
#[async_trait]
pub trait KnowledgeSource: Send + Sync {
    /// The declaration of this source.
    fn declaration(&self) -> &SourceDeclaration;

    /// Version of the rule that maps source data to senses, recorded in every
    /// provenance entry from this source (FR-013).
    fn mapping_rule(&self) -> &str {
        "source-native/1"
    }

    /// Returns the senses of the requested key with translations into the
    /// requested languages only.
    async fn lookup(&self, request: &SourceRequest) -> Result<SourceAnswer, SourceError>;

    /// Base words of an inflected form, most frequent first. Only a local source may
    /// implement this, because the call is not under the quota guard.
    async fn base_forms(
        &self,
        _language: &LanguageTag,
        _lookup_key: &str,
    ) -> Result<Vec<String>, SourceError> {
        Ok(Vec::new())
    }

    /// Links of a form to its full words, one per linking sense. The word that most
    /// senses name comes first, then the one named earliest in the file. Only a local
    /// source may implement this, because the call is not under the quota guard.
    async fn alternative_forms(
        &self,
        _language: &LanguageTag,
        _lookup_key: &str,
    ) -> Result<Vec<AlternativeForm>, SourceError> {
        Ok(Vec::new())
    }

    /// Links of the senses of a form to base words and full words, one per linking
    /// sense and kind: inflections first, then alternatives. Inside each kind the word
    /// that most senses name comes first, then the one named earliest in the file,
    /// then source order. Only a local source may implement this, because the call is
    /// not under the quota guard.
    async fn form_links(
        &self,
        _language: &LanguageTag,
        _lookup_key: &str,
    ) -> Result<Vec<FormLink>, SourceError> {
        Ok(Vec::new())
    }
}
