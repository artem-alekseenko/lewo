//! Bounded adapter for the reviewed language-catalogue JSON document.
//!
//! The production schema and catalogue source are embedded at compile time. No runtime path
//! or filesystem lookup is accepted.

use jsonschema::Draft;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::domain::catalogue::{CatalogueInput, LanguageOptionInput};

/// Maximum accepted source bytes, checked before parsing.
pub const MAX_CATALOGUE_SOURCE_BYTES: usize = 256 * 1024;
const MAX_CATALOGUE_SCHEMA_BYTES: usize = 64 * 1024;

const APPROVED_SCHEMA: &[u8] =
    include_bytes!("../../../../bootstrap/language-catalogue/schema.json");
const APPROVED_CATALOGUE: &[u8] =
    include_bytes!("../../../../bootstrap/language-catalogue/catalogue.json");

/// Bounded source-adapter failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CatalogueSourceError {
    #[error("catalogue source exceeds the byte limit")]
    TooLarge,
    #[error("catalogue source is not valid bounded JSON")]
    InvalidJson,
    #[error("reviewed catalogue schema is invalid")]
    InvalidReviewedSchema,
    #[error("catalogue source does not match the reviewed schema")]
    SchemaRejected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CatalogueSourceDto {
    schema_version: u32,
    catalogue_version: u64,
    content_digest: String,
    options: Vec<LanguageOptionSourceDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LanguageOptionSourceDto {
    language_option_id: String,
    language_subtag: String,
    script_subtag: Option<String>,
    region_subtag: Option<String>,
    bcp47_tag: String,
    direction: String,
    native_supported: bool,
    learning_supported: bool,
    target_supported: bool,
    requires_script_selection: bool,
    localized_name_key: String,
    autonym_nfc: String,
}

/// Compile-time embedded reviewed source bytes.
#[must_use]
pub const fn approved_source_bytes() -> &'static [u8] {
    APPROVED_CATALOGUE
}

/// Compile-time embedded reviewed JSON Schema bytes.
#[must_use]
pub const fn approved_schema_bytes() -> &'static [u8] {
    APPROVED_SCHEMA
}

/// Parse, structurally validate, and convert bounded source bytes.
///
/// Serde's struct visitors reject duplicate known fields and unknown fields. `from_slice`
/// consumes the complete input and therefore rejects trailing non-whitespace data.
pub fn parse_source_bytes(bytes: &[u8]) -> Result<CatalogueInput, CatalogueSourceError> {
    parse_source_bytes_with_schema(bytes, APPROVED_SCHEMA)
}

/// Bounded parser with an injected schema for focused tests.
fn parse_source_bytes_with_schema(
    bytes: &[u8],
    schema_bytes: &[u8],
) -> Result<CatalogueInput, CatalogueSourceError> {
    if bytes.len() > MAX_CATALOGUE_SOURCE_BYTES {
        return Err(CatalogueSourceError::TooLarge);
    }
    if schema_bytes.len() > MAX_CATALOGUE_SCHEMA_BYTES {
        return Err(CatalogueSourceError::InvalidReviewedSchema);
    }

    // Validate the source value itself. In particular, a required nullable field that is
    // absent must not be filled in as `None` by DTO deserialization before Schema sees it.
    let instance: Value =
        serde_json::from_slice(bytes).map_err(|_| CatalogueSourceError::InvalidJson)?;
    let dto: CatalogueSourceDto =
        serde_json::from_slice(bytes).map_err(|_| CatalogueSourceError::InvalidJson)?;
    validate_schema(schema_bytes, &instance)?;
    Ok(dto.into())
}

fn validate_schema(schema_bytes: &[u8], instance: &Value) -> Result<(), CatalogueSourceError> {
    let schema: Value = serde_json::from_slice(schema_bytes)
        .map_err(|_| CatalogueSourceError::InvalidReviewedSchema)?;
    let validator = jsonschema::options()
        .with_draft(Draft::Draft202012)
        .should_validate_formats(true)
        .build(&schema)
        .map_err(|_| CatalogueSourceError::InvalidReviewedSchema)?;
    validator
        .validate(instance)
        .map_err(|_| CatalogueSourceError::SchemaRejected)
}

impl From<CatalogueSourceDto> for CatalogueInput {
    fn from(value: CatalogueSourceDto) -> Self {
        Self {
            schema_version: value.schema_version,
            catalogue_version: value.catalogue_version,
            content_digest: value.content_digest,
            options: value.options.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<LanguageOptionSourceDto> for LanguageOptionInput {
    fn from(value: LanguageOptionSourceDto) -> Self {
        Self {
            language_option_id: value.language_option_id,
            language_subtag: value.language_subtag,
            script_subtag: value.script_subtag,
            region_subtag: value.region_subtag,
            bcp47_tag: value.bcp47_tag,
            direction: value.direction,
            native_supported: value.native_supported,
            learning_supported: value.learning_supported,
            target_supported: value.target_supported,
            requires_script_selection: value.requires_script_selection,
            localized_name_key: value.localized_name_key,
            autonym_nfc: value.autonym_nfc,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::catalogue::ValidatedCatalogue;

    #[test]
    fn profile_domain_catalogue_json_format_is_digest_independent() {
        let compact: CatalogueSourceDto =
            serde_json::from_slice(APPROVED_CATALOGUE).expect("reviewed source DTO");
        let pretty = serde_json::to_vec_pretty(&compact).expect("pretty source");
        let compact_catalogue = ValidatedCatalogue::try_from_input(
            parse_source_bytes(APPROVED_CATALOGUE).expect("compact source"),
        )
        .expect("compact catalogue");
        let pretty_catalogue =
            ValidatedCatalogue::try_from_input(parse_source_bytes(&pretty).expect("pretty source"))
                .expect("pretty catalogue");
        assert_eq!(compact_catalogue.digest(), pretty_catalogue.digest());
        assert_eq!(compact_catalogue, pretty_catalogue);
    }

    #[test]
    fn profile_domain_catalogue_source_rejects_duplicate_keys() {
        let duplicate = br#"{
            "schemaVersion": 1,
            "schemaVersion": 1,
            "catalogueVersion": 1,
            "contentDigest": "0000000000000000000000000000000000000000000000000000000000000000",
            "options": []
        }"#;
        assert_eq!(
            parse_source_bytes(duplicate),
            Err(CatalogueSourceError::InvalidJson)
        );
    }

    #[test]
    fn profile_domain_catalogue_source_rejects_trailing_data() {
        let mut source = APPROVED_CATALOGUE.to_vec();
        source.extend_from_slice(b" true");
        assert_eq!(
            parse_source_bytes(&source),
            Err(CatalogueSourceError::InvalidJson)
        );
    }

    #[test]
    fn profile_domain_catalogue_source_rejects_oversized_bytes() {
        let source = vec![b' '; MAX_CATALOGUE_SOURCE_BYTES + 1];
        assert_eq!(
            parse_source_bytes(&source),
            Err(CatalogueSourceError::TooLarge)
        );
    }

    #[test]
    fn profile_domain_catalogue_source_rejects_missing_nullable_field() {
        let source = br#"{
            "schemaVersion": 1,
            "catalogueVersion": 1,
            "contentDigest": "0000000000000000000000000000000000000000000000000000000000000000",
            "options": [{
                "languageOptionId": "00000000-0000-4000-8000-000000000001",
                "languageSubtag": "en",
                "regionSubtag": null,
                "bcp47Tag": "en",
                "direction": "ltr",
                "nativeSupported": true,
                "learningSupported": true,
                "targetSupported": true,
                "requiresScriptSelection": false,
                "localizedNameKey": "language.en",
                "autonymNfc": "English"
            }]
        }"#;
        assert_eq!(
            parse_source_bytes(source),
            Err(CatalogueSourceError::SchemaRejected)
        );
    }
}
