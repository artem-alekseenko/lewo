//! `wiktionary-en-wiktextract` adapter of the `KnowledgeSource` port
//! (ADR 0004, research R2, FR-017, FR-018, FM-008).
//!
//! The source answers from the active L0 version only. It reads PostgreSQL over the
//! runtime pool and makes no outgoing network call. A key is matched through the
//! English entry senses and through the reverse translation index (language, lookup
//! key) → `Concept` key. Glosses always come from the English sense. The source sense
//! key is the `wiktextract-mapping/1` `Concept` key, so a form in any language reaches
//! the same source sense. Translations are returned for the requested languages only.
//! A derived row (020 FR-008) answers with its rule and the form it comes from; other
//! rows answer with none. Without an active version the source is unavailable.

use std::collections::HashMap;
use std::fmt::Write as _;

use async_trait::async_trait;
use sqlx::PgPool;

use super::wiktextract::mapping::WIKTEXTRACT_MAPPING_RULE;
use crate::application::ports::source::{
    AlternativeForm, FormLink, FormLinkKind, KnowledgeSource, PrivacyClass, SourceAnswer,
    SourceDeclaration, SourceError, SourceKind, SourceRequest, SourceSense, SourceTranslation,
    StoragePermission,
};
use crate::domain::language::LanguageTag;
use crate::domain::lexeme::LexicalCategory;
use crate::domain::provenance::{
    AttributionUrl, Derivation, Licence, RuleVersion, SourceId, SourceVersionId,
};
use crate::domain::sense::Gloss;

/// Source id of the seeded declaration (migration 6001).
pub const WIKTIONARY_SOURCE_ID: &str = "wiktionary-en-wiktextract";

/// Declaration version seeded by migration 6001.
const DECLARATION_VERSION: u32 = 1;
const LICENCE: &str = "CC-BY-SA-4.0";
const ATTRIBUTION_TEMPLATE: &str = "https://en.wiktionary.org/wiki/{title}";
const TITLE_PLACEHOLDER: &str = "{title}";
/// Catalogue options mapped by `wiktextract-mapping/1` (research R3).
const LANGUAGES: [&str; 14] = [
    "en", "fr", "it", "pt-BR", "pt-PT", "ru", "ar", "he", "sr", "sr-Cyrl", "sr-Latn", "zh",
    "zh-Hans", "zh-Hant",
];
/// Language of the entry senses that carry glosses and page titles (research R2).
const ENTRY_LANGUAGE: &str = "en";

const ACTIVE_VERSION_SQL: &str = "\
SELECT pg_catalog.uuid_send(source_version_id)
FROM knowledge.source_versions
WHERE source_id = $1 AND status = 'active'";

/// One row per `Concept` key reached by the lookup key, either directly through an
/// English entry sense or through the reverse translation index. The English sense
/// gives the category, the gloss and the page title. Rows keep the source order: line
/// number, then index in the line. Stored identifiers follow it, and so does the
/// order of equally ranked meanings. A translation is reached by its match key or by
/// its search key; rows without a search key are reached by the match key alone, as
/// before (020 FR-004). A derived translation brings its rule and Cyrillic form
/// (020 FR-008); entry senses have none.
const SENSES_SQL: &str = "\
WITH hits AS (
    SELECT concept_key, display_form, NULL::text AS derivation, NULL::text AS derived_from
    FROM knowledge.l0_entry_senses
    WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
      AND lang = $2 AND lookup_key = $3 AND concept_key IS NOT NULL
    UNION ALL
    SELECT concept_key, display_form, derivation, derived_from
    FROM knowledge.l0_translations
    WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
      AND lang = $2 AND (lookup_key = $3 OR search_key = $3)
)
SELECT concept_key, form, title, pos, gloss, derivation, derived_from
FROM (
SELECT DISTINCT ON (h.concept_key)
       h.concept_key, h.display_form AS form, s.display_form AS title, s.pos, s.gloss,
       h.derivation, h.derived_from,
       pg_catalog.split_part(s.sense_key, ':', 1)::bigint AS line,
       pg_catalog.substr(pg_catalog.split_part(s.sense_key, ':', 2), 2)::bigint AS idx
FROM hits AS h
JOIN knowledge.l0_entry_senses AS s
  ON s.source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
 AND s.concept_key = h.concept_key
 AND s.lang = 'en'
ORDER BY h.concept_key, h.display_form, s.sense_key
) AS found
ORDER BY line, idx, concept_key";

const TRANSLATIONS_SQL: &str = "\
SELECT concept_key, lang, display_form, derivation, derived_from
FROM knowledge.l0_translations
WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND concept_key = ANY($2::text[])
  AND lang = ANY($3::text[])
ORDER BY concept_key, lang, position, lookup_key";

/// Base words named by the inflected senses of an English form. The word that most
/// senses name comes first, then the one named earliest in the file.
const BASE_FORMS_SQL: &str = "\
SELECT base_form
FROM knowledge.l0_entry_senses
WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
  AND lang = $2 AND lookup_key = $3 AND base_form IS NOT NULL
GROUP BY base_form
ORDER BY count(*) DESC, min(pg_catalog.split_part(sense_key, ':', 1)::bigint), base_form";

/// Links of a form to its full words with the gloss of each linking sense (025
/// FR-004). The word that most senses name comes first, then the one named earliest
/// in the file; the links of one word keep the source order.
const ALTERNATIVE_FORMS_SQL: &str = "\
SELECT alternative_of, gloss
FROM (
    SELECT alternative_of, gloss,
           pg_catalog.split_part(sense_key, ':', 1)::bigint AS line,
           pg_catalog.substr(pg_catalog.split_part(sense_key, ':', 2), 2)::bigint AS idx
    FROM knowledge.l0_entry_senses
    WHERE source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
      AND lang = $2 AND lookup_key = $3 AND alternative_of IS NOT NULL
) AS links
ORDER BY count(*) OVER (PARTITION BY alternative_of) DESC,
         min(line) OVER (PARTITION BY alternative_of), alternative_of, line, idx";

/// Links of the senses of a form with the gloss of each linking sense (028 data-model.md,
/// Form link). A row with both columns gives two links. Inflections come first, then
/// alternatives; inside each kind the order of `BASE_FORMS_SQL` and
/// `ALTERNATIVE_FORMS_SQL`: the word that most senses name, then the one named earliest
/// in the file, then source order.
const FORM_LINKS_SQL: &str = "\
SELECT kind, word, gloss
FROM (
    SELECT l.kind, l.word, s.gloss,
           pg_catalog.split_part(s.sense_key, ':', 1)::bigint AS line,
           pg_catalog.substr(pg_catalog.split_part(s.sense_key, ':', 2), 2)::bigint AS idx
    FROM knowledge.l0_entry_senses AS s
    CROSS JOIN LATERAL (VALUES ('inflection', s.base_form),
                               ('alternative', s.alternative_of)) AS l (kind, word)
    WHERE s.source_version_id = pg_catalog.encode($1::bytea, 'hex')::uuid
      AND s.lang = $2 AND s.lookup_key = $3 AND l.word IS NOT NULL
) AS links
ORDER BY kind <> 'inflection',
         count(*) OVER (PARTITION BY kind, word) DESC,
         min(line) OVER (PARTITION BY kind, word), word, line, idx";

/// (concept key, display form, English title, category, gloss, derivation rule,
/// derived from).
type SenseRow = (
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
);
/// (concept key, language, display form, derivation rule, derived from).
type TranslationRow = (String, String, String, Option<String>, Option<String>);

/// The declaration of this source, equal to the row seeded by migration 6001.
pub fn wiktionary_declaration() -> Result<SourceDeclaration, crate::domain::DomainError> {
    Ok(SourceDeclaration {
        source_id: SourceId::parse(WIKTIONARY_SOURCE_ID)?,
        declaration_version: DECLARATION_VERSION,
        licence: Licence::parse(LICENCE)?,
        storage_permission: StoragePermission::Store,
        kind: SourceKind::Dictionary,
        languages: LANGUAGES.iter().map(|&tag| tag.to_owned()).collect(),
        privacy_class: PrivacyClass::Local,
        quota: None,
        attribution_template: ATTRIBUTION_TEMPLATE.to_owned(),
    })
}

/// Local Wiktionary snapshot source over the runtime `lewo_knowledge` pool.
#[derive(Debug, Clone)]
pub struct WiktionarySource {
    pool: PgPool,
    declaration: SourceDeclaration,
}

impl WiktionarySource {
    pub fn new(pool: PgPool) -> Result<Self, crate::domain::DomainError> {
        Ok(Self {
            pool,
            declaration: wiktionary_declaration()?,
        })
    }

    async fn active_version(&self) -> Result<Vec<u8>, SourceError> {
        sqlx::query_scalar(ACTIVE_VERSION_SQL)
            .bind(self.declaration.source_id.as_str())
            .fetch_optional(&self.pool)
            .await
            .map_err(unavailable)?
            .ok_or(SourceError::NoActiveVersion)
    }
}

#[async_trait]
impl KnowledgeSource for WiktionarySource {
    fn declaration(&self) -> &SourceDeclaration {
        &self.declaration
    }

    fn mapping_rule(&self) -> &str {
        WIKTEXTRACT_MAPPING_RULE
    }

    async fn lookup(&self, request: &SourceRequest) -> Result<SourceAnswer, SourceError> {
        let version = self.active_version().await?;
        let source_version_id = SourceVersionId::from_bytes(
            version
                .as_slice()
                .try_into()
                .map_err(|_| SourceError::Unavailable)?,
        );
        let rows: Vec<SenseRow> = sqlx::query_as(SENSES_SQL)
            .bind(version.as_slice())
            .bind(request.language.as_str())
            .bind(request.lookup_key.as_str())
            .fetch_all(&self.pool)
            .await
            .map_err(unavailable)?;

        let targets: Vec<&str> = request
            .target_languages
            .iter()
            .map(|tag| tag.as_str())
            .collect();
        let mut translations: HashMap<String, Vec<SourceTranslation>> = HashMap::new();
        if !rows.is_empty() && !targets.is_empty() {
            let concept_keys: Vec<&str> = rows.iter().map(|row| row.0.as_str()).collect();
            let found: Vec<TranslationRow> = sqlx::query_as(TRANSLATIONS_SQL)
                .bind(version.as_slice())
                .bind(concept_keys)
                .bind(&targets)
                .fetch_all(&self.pool)
                .await
                .map_err(unavailable)?;
            for (concept_key, lang, display_form, rule, derived_from) in found {
                if let Some(language) = request.target_languages.iter().find(|t| t.as_str() == lang)
                {
                    translations
                        .entry(concept_key)
                        .or_default()
                        .push(SourceTranslation {
                            language: language.clone(),
                            display_form,
                            derivation: derivation(rule, derived_from)?,
                        });
                }
            }
        }
        // The English headword is the English translation of a non-English form.
        let english = (request.language.as_str() != ENTRY_LANGUAGE)
            .then(|| {
                request
                    .target_languages
                    .iter()
                    .find(|t| t.as_str() == ENTRY_LANGUAGE)
            })
            .flatten();

        let senses = rows
            .into_iter()
            .map(
                |(concept_key, display_form, title, pos, gloss, rule, derived_from)| {
                    let mut sense_translations = Vec::new();
                    if let Some(language) = english {
                        sense_translations.push(SourceTranslation {
                            language: language.clone(),
                            display_form: title.clone(),
                            derivation: None,
                        });
                    }
                    sense_translations
                        .extend(translations.remove(&concept_key).unwrap_or_default());
                    Ok(SourceSense {
                        lexical_category: LexicalCategory::parse(&pos)
                            .map_err(|_| SourceError::Unavailable)?,
                        gloss: Gloss::parse(&gloss).map_err(|_| SourceError::Unavailable)?,
                        attribution_url: attribution_url(&title)?,
                        source_sense_key: concept_key,
                        display_form,
                        derivation: derivation(rule, derived_from)?,
                        translations: sense_translations,
                    })
                },
            )
            .collect::<Result<Vec<_>, SourceError>>()?;
        Ok(SourceAnswer {
            source_version_id,
            senses,
        })
    }

    async fn base_forms(
        &self,
        language: &LanguageTag,
        lookup_key: &str,
    ) -> Result<Vec<String>, SourceError> {
        let version = self.active_version().await?;
        sqlx::query_scalar(BASE_FORMS_SQL)
            .bind(version.as_slice())
            .bind(language.as_str())
            .bind(lookup_key)
            .fetch_all(&self.pool)
            .await
            .map_err(unavailable)
    }

    async fn alternative_forms(
        &self,
        language: &LanguageTag,
        lookup_key: &str,
    ) -> Result<Vec<AlternativeForm>, SourceError> {
        let version = self.active_version().await?;
        let rows: Vec<(String, String)> = sqlx::query_as(ALTERNATIVE_FORMS_SQL)
            .bind(version.as_slice())
            .bind(language.as_str())
            .bind(lookup_key)
            .fetch_all(&self.pool)
            .await
            .map_err(unavailable)?;
        rows.into_iter()
            .map(|(full_word, gloss)| {
                Ok(AlternativeForm {
                    full_word,
                    gloss: Gloss::parse(&gloss).map_err(|_| SourceError::Unavailable)?,
                })
            })
            .collect()
    }

    async fn form_links(
        &self,
        language: &LanguageTag,
        lookup_key: &str,
    ) -> Result<Vec<FormLink>, SourceError> {
        let version = self.active_version().await?;
        let rows: Vec<(String, String, String)> = sqlx::query_as(FORM_LINKS_SQL)
            .bind(version.as_slice())
            .bind(language.as_str())
            .bind(lookup_key)
            .fetch_all(&self.pool)
            .await
            .map_err(unavailable)?;
        rows.into_iter()
            .map(|(kind, word, gloss)| {
                let kind = match kind.as_str() {
                    "inflection" => FormLinkKind::Inflection,
                    "alternative" => FormLinkKind::Alternative,
                    _ => return Err(SourceError::Unavailable),
                };
                Ok(FormLink {
                    kind,
                    word,
                    gloss: Gloss::parse(&gloss).map_err(|_| SourceError::Unavailable)?,
                })
            })
            .collect()
    }
}

/// Entry URL of an English page title: spaces become `_` as in Wiktionary titles,
/// and every byte outside the URL unreserved set is percent-encoded.
pub(super) fn attribution_url(title: &str) -> Result<AttributionUrl, SourceError> {
    let mut encoded = String::with_capacity(title.len());
    for byte in title.replace(' ', "_").bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    AttributionUrl::parse(&ATTRIBUTION_TEMPLATE.replace(TITLE_PLACEHOLDER, &encoded))
        .map_err(|_| SourceError::Unavailable)
}

/// The derivation of an L0 row. The columns are set both or neither (migration 6008).
fn derivation(
    rule: Option<String>,
    derived_from: Option<String>,
) -> Result<Option<Derivation>, SourceError> {
    match (rule, derived_from) {
        (None, None) => Ok(None),
        (Some(rule), Some(derived_from)) => Ok(Some(Derivation {
            rule: RuleVersion::parse(&rule).map_err(|_| SourceError::Unavailable)?,
            derived_from,
        })),
        _ => Err(SourceError::Unavailable),
    }
}

fn unavailable(_: sqlx::Error) -> SourceError {
    SourceError::Unavailable
}

#[cfg(test)]
mod tests {
    use super::{WIKTIONARY_SOURCE_ID, attribution_url, wiktionary_declaration};
    use crate::application::ports::source::{PrivacyClass, SourceKind, StoragePermission};

    #[test]
    fn declaration_is_a_local_store_dictionary_without_quota() {
        let declaration = wiktionary_declaration().expect("declaration");
        assert_eq!(declaration.source_id.as_str(), WIKTIONARY_SOURCE_ID);
        assert_eq!(declaration.licence.as_str(), "CC-BY-SA-4.0");
        assert_eq!(declaration.kind, SourceKind::Dictionary);
        assert_eq!(declaration.storage_permission, StoragePermission::Store);
        assert_eq!(declaration.privacy_class, PrivacyClass::Local);
        assert_eq!(declaration.quota, None);
        assert!(declaration.languages.iter().any(|tag| tag == "ru"));
    }

    #[test]
    fn attribution_url_encodes_the_english_title() {
        assert_eq!(
            attribution_url("dog").expect("url").as_str(),
            "https://en.wiktionary.org/wiki/dog"
        );
        assert_eq!(
            attribution_url("hot dog?").expect("url").as_str(),
            "https://en.wiktionary.org/wiki/hot_dog%3F"
        );
        assert_eq!(
            attribution_url("café").expect("url").as_str(),
            "https://en.wiktionary.org/wiki/caf%C3%A9"
        );
    }
}
