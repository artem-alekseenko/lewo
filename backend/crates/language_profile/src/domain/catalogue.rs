//! Pure language-catalogue domain model and deterministic digest.
//!
//! The catalogue is intentionally bounded to the BCP 47 subset needed by onboarding.
//! Source parsing, JSON Schema, PostgreSQL, and runtime configuration live outside this
//! module. Values are validated, never normalized or silently rewritten.

use std::collections::{BTreeSet, HashSet};
use std::fmt;

use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

/// Digest domain separator, including its required terminating zero byte.
pub const CATALOGUE_DIGEST_DOMAIN: &[u8] = b"lewo-language-catalogue-digest-v1\0";
/// Only the reviewed source schema version is accepted.
pub const CATALOGUE_SCHEMA_VERSION: u32 = 1;
/// Deliberately conservative catalogue size ceiling.
pub const MAX_CATALOGUE_OPTIONS: usize = 512;

const MAX_BCP47_TAG_CHARS: usize = 35;
const MAX_LOCALIZED_NAME_KEY_CHARS: usize = 128;
const MAX_AUTONYM_CHARS: usize = 256;

/// Bounded field identifiers used by catalogue validation failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogueField {
    SchemaVersion,
    CatalogueVersion,
    OptionCount,
    LanguageOptionId,
    LanguageSubtag,
    ScriptSubtag,
    RegionSubtag,
    Bcp47Tag,
    Direction,
    LocalizedNameKey,
    AutonymNfc,
    SemanticIdentity,
    ScriptSelection,
    ContentDigest,
}

impl CatalogueField {
    const fn as_str(self) -> &'static str {
        match self {
            Self::SchemaVersion => "schema_version",
            Self::CatalogueVersion => "catalogue_version",
            Self::OptionCount => "option_count",
            Self::LanguageOptionId => "language_option_id",
            Self::LanguageSubtag => "language_subtag",
            Self::ScriptSubtag => "script_subtag",
            Self::RegionSubtag => "region_subtag",
            Self::Bcp47Tag => "bcp47_tag",
            Self::Direction => "direction",
            Self::LocalizedNameKey => "localized_name_key",
            Self::AutonymNfc => "autonym_nfc",
            Self::SemanticIdentity => "semantic_identity",
            Self::ScriptSelection => "script_selection",
            Self::ContentDigest => "content_digest",
        }
    }
}

/// Bounded validation categories. They never carry source strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogueValidationCategory {
    Unsupported,
    NotPositive,
    Empty,
    LimitExceeded,
    InvalidFormat,
    Duplicate,
    Inconsistent,
    ContainsControl,
    NotNfc,
    MissingSibling,
    DigestMismatch,
}

impl CatalogueValidationCategory {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::NotPositive => "not_positive",
            Self::Empty => "empty",
            Self::LimitExceeded => "limit_exceeded",
            Self::InvalidFormat => "invalid_format",
            Self::Duplicate => "duplicate",
            Self::Inconsistent => "inconsistent",
            Self::ContainsControl => "contains_control",
            Self::NotNfc => "not_nfc",
            Self::MissingSibling => "missing_sibling",
            Self::DigestMismatch => "digest_mismatch",
        }
    }
}

/// Typed and bounded domain validation failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatalogueValidationError {
    field: CatalogueField,
    category: CatalogueValidationCategory,
}

impl CatalogueValidationError {
    const fn new(field: CatalogueField, category: CatalogueValidationCategory) -> Self {
        Self { field, category }
    }

    #[must_use]
    pub const fn field(&self) -> CatalogueField {
        self.field
    }

    #[must_use]
    pub const fn category(&self) -> CatalogueValidationCategory {
        self.category
    }
}

impl fmt::Display for CatalogueValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "catalogue validation failed: {}:{}",
            self.field.as_str(),
            self.category.as_str()
        )
    }
}

impl std::error::Error for CatalogueValidationError {}

/// Positive, PostgreSQL-compatible published catalogue version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CatalogueVersion(u64);

impl CatalogueVersion {
    pub fn new(value: u64) -> Result<Self, CatalogueValidationError> {
        if value == 0 {
            return Err(CatalogueValidationError::new(
                CatalogueField::CatalogueVersion,
                CatalogueValidationCategory::NotPositive,
            ));
        }
        if value > i64::MAX as u64 {
            return Err(CatalogueValidationError::new(
                CatalogueField::CatalogueVersion,
                CatalogueValidationCategory::LimitExceeded,
            ));
        }
        Ok(Self(value))
    }

    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    #[must_use]
    pub const fn as_i64(self) -> i64 {
        self.0 as i64
    }
}

/// Opaque stable UUID identity, held as its exact 16 bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LanguageOptionId([u8; 16]);

impl LanguageOptionId {
    pub fn parse(value: &str) -> Result<Self, CatalogueValidationError> {
        let bytes = value.as_bytes();
        if bytes.len() != 36
            || bytes[8] != b'-'
            || bytes[13] != b'-'
            || bytes[18] != b'-'
            || bytes[23] != b'-'
        {
            return Err(invalid_format(CatalogueField::LanguageOptionId));
        }

        let mut decoded = [0_u8; 16];
        let mut high = None;
        let mut output = 0_usize;
        for (index, byte) in bytes.iter().copied().enumerate() {
            if matches!(index, 8 | 13 | 18 | 23) {
                continue;
            }
            let nibble = match byte {
                b'0'..=b'9' => byte - b'0',
                b'a'..=b'f' => byte - b'a' + 10,
                _ => return Err(invalid_format(CatalogueField::LanguageOptionId)),
            };
            if let Some(first) = high.take() {
                decoded[output] = (first << 4) | nibble;
                output += 1;
            } else {
                high = Some(nibble);
            }
        }
        if output != decoded.len() || high.is_some() {
            return Err(invalid_format(CatalogueField::LanguageOptionId));
        }
        Ok(Self(decoded))
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    #[must_use]
    pub fn canonical(&self) -> String {
        let hex = hex::encode(self.0);
        format!(
            "{}-{}-{}-{}-{}",
            &hex[0..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..32]
        )
    }
}

impl fmt::Display for LanguageOptionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.canonical())
    }
}

macro_rules! bounded_string_type {
    ($name:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}

bounded_string_type!(LanguageSubtag);
bounded_string_type!(ScriptSubtag);
bounded_string_type!(RegionSubtag);
bounded_string_type!(Bcp47Tag);

/// Text direction used by the bounded catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextDirection {
    Ltr,
    Rtl,
}

impl TextDirection {
    fn parse(value: &str) -> Result<Self, CatalogueValidationError> {
        match value {
            "ltr" => Ok(Self::Ltr),
            "rtl" => Ok(Self::Rtl),
            _ => Err(invalid_format(CatalogueField::Direction)),
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ltr => "ltr",
            Self::Rtl => "rtl",
        }
    }
}

/// Three independent support decisions. All-false is valid for historical identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RoleSupport {
    native: bool,
    learning: bool,
    target: bool,
}

impl RoleSupport {
    #[must_use]
    pub const fn new(native: bool, learning: bool, target: bool) -> Self {
        Self {
            native,
            learning,
            target,
        }
    }

    #[must_use]
    pub const fn native(self) -> bool {
        self.native
    }

    #[must_use]
    pub const fn learning(self) -> bool {
        self.learning
    }

    #[must_use]
    pub const fn target(self) -> bool {
        self.target
    }

    #[must_use]
    pub const fn any(self) -> bool {
        self.native || self.learning || self.target
    }
}

/// Immutable semantic identity that a stable option ID may never change across versions.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LanguageOptionIdentity {
    language_subtag: LanguageSubtag,
    script_subtag: Option<ScriptSubtag>,
    region_subtag: Option<RegionSubtag>,
    bcp47_tag: Bcp47Tag,
    direction: TextDirection,
    requires_script_selection: bool,
}

/// One validated option revision in a catalogue snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageOptionRevision {
    language_option_id: LanguageOptionId,
    language_subtag: LanguageSubtag,
    script_subtag: Option<ScriptSubtag>,
    region_subtag: Option<RegionSubtag>,
    bcp47_tag: Bcp47Tag,
    direction: TextDirection,
    role_support: RoleSupport,
    requires_script_selection: bool,
    localized_name_key: String,
    autonym_nfc: String,
}

impl LanguageOptionRevision {
    #[must_use]
    pub const fn language_option_id(&self) -> LanguageOptionId {
        self.language_option_id
    }

    #[must_use]
    pub fn language_subtag(&self) -> &LanguageSubtag {
        &self.language_subtag
    }

    #[must_use]
    pub fn script_subtag(&self) -> Option<&ScriptSubtag> {
        self.script_subtag.as_ref()
    }

    #[must_use]
    pub fn region_subtag(&self) -> Option<&RegionSubtag> {
        self.region_subtag.as_ref()
    }

    #[must_use]
    pub fn bcp47_tag(&self) -> &Bcp47Tag {
        &self.bcp47_tag
    }

    #[must_use]
    pub const fn direction(&self) -> TextDirection {
        self.direction
    }

    #[must_use]
    pub const fn role_support(&self) -> RoleSupport {
        self.role_support
    }

    #[must_use]
    pub const fn requires_script_selection(&self) -> bool {
        self.requires_script_selection
    }

    #[must_use]
    pub fn localized_name_key(&self) -> &str {
        &self.localized_name_key
    }

    #[must_use]
    pub fn autonym_nfc(&self) -> &str {
        &self.autonym_nfc
    }

    #[must_use]
    pub fn identity(&self) -> LanguageOptionIdentity {
        LanguageOptionIdentity {
            language_subtag: self.language_subtag.clone(),
            script_subtag: self.script_subtag.clone(),
            region_subtag: self.region_subtag.clone(),
            bcp47_tag: self.bcp47_tag.clone(),
            direction: self.direction,
            requires_script_selection: self.requires_script_selection,
        }
    }
}

/// Raw, adapter-independent option input converted from a reviewed source DTO.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageOptionInput {
    pub language_option_id: String,
    pub language_subtag: String,
    pub script_subtag: Option<String>,
    pub region_subtag: Option<String>,
    pub bcp47_tag: String,
    pub direction: String,
    pub native_supported: bool,
    pub learning_supported: bool,
    pub target_supported: bool,
    pub requires_script_selection: bool,
    pub localized_name_key: String,
    pub autonym_nfc: String,
}

/// Raw, adapter-independent catalogue input converted from the source adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueInput {
    pub schema_version: u32,
    pub catalogue_version: u64,
    pub content_digest: String,
    pub options: Vec<LanguageOptionInput>,
}

impl CatalogueInput {
    /// Recompute the declared digest after validating every non-digest invariant.
    pub fn recompute_digest(&self) -> Result<CatalogueDigest, CatalogueValidationError> {
        let (version, options) = validate_semantics(self)?;
        Ok(compute_digest(self.schema_version, version, &options))
    }

    /// Test/evolution-fixture helper that updates only the declared digest.
    pub fn with_recomputed_digest(mut self) -> Result<Self, CatalogueValidationError> {
        self.content_digest = self.recompute_digest()?.to_hex();
        Ok(self)
    }
}

/// Exact SHA-256 catalogue content digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CatalogueDigest([u8; 32]);

impl CatalogueDigest {
    pub fn parse_lower_hex(value: &str) -> Result<Self, CatalogueValidationError> {
        if value.len() != 64
            || !value
                .as_bytes()
                .iter()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        {
            return Err(invalid_format(CatalogueField::ContentDigest));
        }
        let decoded =
            hex::decode(value).map_err(|_| invalid_format(CatalogueField::ContentDigest))?;
        let bytes: [u8; 32] = decoded
            .try_into()
            .map_err(|_| invalid_format(CatalogueField::ContentDigest))?;
        Ok(Self(bytes))
    }

    pub fn from_bytes(value: &[u8]) -> Result<Self, CatalogueValidationError> {
        let bytes: [u8; 32] = value
            .try_into()
            .map_err(|_| invalid_format(CatalogueField::ContentDigest))?;
        Ok(Self(bytes))
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    #[must_use]
    pub fn to_hex(self) -> String {
        hex::encode(self.0)
    }
}

impl fmt::Display for CatalogueDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex::encode(self.0))
    }
}

/// Complete validated catalogue, stored in deterministic UUID-byte order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedCatalogue {
    schema_version: u32,
    catalogue_version: CatalogueVersion,
    content_digest: CatalogueDigest,
    options: Vec<LanguageOptionRevision>,
}

impl ValidatedCatalogue {
    pub fn try_from_input(input: CatalogueInput) -> Result<Self, CatalogueValidationError> {
        let declared = CatalogueDigest::parse_lower_hex(&input.content_digest)?;
        let (catalogue_version, mut options) = validate_semantics(&input)?;
        let recomputed = compute_digest(input.schema_version, catalogue_version, &options);
        if declared != recomputed {
            return Err(CatalogueValidationError::new(
                CatalogueField::ContentDigest,
                CatalogueValidationCategory::DigestMismatch,
            ));
        }
        options.sort_by_key(LanguageOptionRevision::language_option_id);
        Ok(Self {
            schema_version: input.schema_version,
            catalogue_version,
            content_digest: declared,
            options,
        })
    }

    #[must_use]
    pub const fn schema_version(&self) -> u32 {
        self.schema_version
    }

    #[must_use]
    pub const fn catalogue_version(&self) -> CatalogueVersion {
        self.catalogue_version
    }

    #[must_use]
    pub const fn digest(&self) -> CatalogueDigest {
        self.content_digest
    }

    #[must_use]
    pub fn options(&self) -> &[LanguageOptionRevision] {
        &self.options
    }

    #[must_use]
    pub fn has_required_role_coverage(&self) -> bool {
        self.options
            .iter()
            .any(|option| option.role_support.native())
            && self
                .options
                .iter()
                .any(|option| option.role_support.learning())
            && self
                .options
                .iter()
                .any(|option| option.role_support.target())
    }
}

fn validate_semantics(
    input: &CatalogueInput,
) -> Result<(CatalogueVersion, Vec<LanguageOptionRevision>), CatalogueValidationError> {
    if input.schema_version != CATALOGUE_SCHEMA_VERSION {
        return Err(CatalogueValidationError::new(
            CatalogueField::SchemaVersion,
            CatalogueValidationCategory::Unsupported,
        ));
    }
    let version = CatalogueVersion::new(input.catalogue_version)?;
    if input.options.is_empty() {
        return Err(CatalogueValidationError::new(
            CatalogueField::OptionCount,
            CatalogueValidationCategory::Empty,
        ));
    }
    if input.options.len() > MAX_CATALOGUE_OPTIONS {
        return Err(CatalogueValidationError::new(
            CatalogueField::OptionCount,
            CatalogueValidationCategory::LimitExceeded,
        ));
    }

    let mut options = Vec::with_capacity(input.options.len());
    let mut option_ids = HashSet::with_capacity(input.options.len());
    let mut tags = HashSet::with_capacity(input.options.len());
    let mut semantic_identities = HashSet::with_capacity(input.options.len());
    let mut script_identities = HashSet::with_capacity(input.options.len());

    for source in &input.options {
        let option = validate_option(source)?;
        if !option_ids.insert(option.language_option_id) {
            return Err(CatalogueValidationError::new(
                CatalogueField::LanguageOptionId,
                CatalogueValidationCategory::Duplicate,
            ));
        }
        if !semantic_identities.insert(option.identity()) {
            return Err(CatalogueValidationError::new(
                CatalogueField::SemanticIdentity,
                CatalogueValidationCategory::Duplicate,
            ));
        }
        if !tags.insert(option.bcp47_tag.clone()) {
            return Err(CatalogueValidationError::new(
                CatalogueField::Bcp47Tag,
                CatalogueValidationCategory::Duplicate,
            ));
        }
        if let Some(script) = &option.script_subtag {
            let script_identity = (option.language_subtag.clone(), script.clone());
            if !script_identities.insert(script_identity) {
                return Err(CatalogueValidationError::new(
                    CatalogueField::ScriptSelection,
                    CatalogueValidationCategory::Duplicate,
                ));
            }
        }
        options.push(option);
    }

    for base in options
        .iter()
        .filter(|option| option.requires_script_selection)
    {
        let siblings: BTreeSet<&ScriptSubtag> = options
            .iter()
            .filter(|candidate| candidate.language_subtag == base.language_subtag)
            .filter_map(|candidate| candidate.script_subtag.as_ref())
            .collect();
        if siblings.len() < 2 {
            return Err(CatalogueValidationError::new(
                CatalogueField::ScriptSelection,
                CatalogueValidationCategory::MissingSibling,
            ));
        }
    }

    Ok((version, options))
}

fn validate_option(
    input: &LanguageOptionInput,
) -> Result<LanguageOptionRevision, CatalogueValidationError> {
    let language_option_id = LanguageOptionId::parse(&input.language_option_id)?;
    let language_subtag = validate_language_subtag(&input.language_subtag)?;
    let script_subtag = input
        .script_subtag
        .as_deref()
        .map(validate_script_subtag)
        .transpose()?;
    let region_subtag = input
        .region_subtag
        .as_deref()
        .map(validate_region_subtag)
        .transpose()?;
    let bcp47_tag = validate_bcp47_tag(&input.bcp47_tag)?;
    let direction = TextDirection::parse(&input.direction)?;

    let mut composed = language_subtag.as_str().to_owned();
    if let Some(script) = &script_subtag {
        composed.push('-');
        composed.push_str(script.as_str());
    }
    if let Some(region) = &region_subtag {
        composed.push('-');
        composed.push_str(region.as_str());
    }
    if composed != bcp47_tag.as_str() {
        return Err(CatalogueValidationError::new(
            CatalogueField::Bcp47Tag,
            CatalogueValidationCategory::Inconsistent,
        ));
    }

    if input.requires_script_selection && script_subtag.is_some() {
        return Err(CatalogueValidationError::new(
            CatalogueField::ScriptSelection,
            CatalogueValidationCategory::Inconsistent,
        ));
    }

    validate_text(
        &input.localized_name_key,
        CatalogueField::LocalizedNameKey,
        MAX_LOCALIZED_NAME_KEY_CHARS,
        false,
    )?;
    validate_text(
        &input.autonym_nfc,
        CatalogueField::AutonymNfc,
        MAX_AUTONYM_CHARS,
        true,
    )?;

    Ok(LanguageOptionRevision {
        language_option_id,
        language_subtag,
        script_subtag,
        region_subtag,
        bcp47_tag,
        direction,
        role_support: RoleSupport::new(
            input.native_supported,
            input.learning_supported,
            input.target_supported,
        ),
        requires_script_selection: input.requires_script_selection,
        localized_name_key: input.localized_name_key.clone(),
        autonym_nfc: input.autonym_nfc.clone(),
    })
}

fn validate_language_subtag(value: &str) -> Result<LanguageSubtag, CatalogueValidationError> {
    if !(2..=8).contains(&value.len()) || !value.bytes().all(|byte| byte.is_ascii_lowercase()) {
        return Err(invalid_format(CatalogueField::LanguageSubtag));
    }
    Ok(LanguageSubtag(value.to_owned()))
}

fn validate_script_subtag(value: &str) -> Result<ScriptSubtag, CatalogueValidationError> {
    let bytes = value.as_bytes();
    if bytes.len() != 4
        || !bytes[0].is_ascii_uppercase()
        || !bytes[1..].iter().all(u8::is_ascii_lowercase)
    {
        return Err(invalid_format(CatalogueField::ScriptSubtag));
    }
    Ok(ScriptSubtag(value.to_owned()))
}

fn validate_region_subtag(value: &str) -> Result<RegionSubtag, CatalogueValidationError> {
    let bytes = value.as_bytes();
    let alpha = bytes.len() == 2 && bytes.iter().all(u8::is_ascii_uppercase);
    let numeric = bytes.len() == 3 && bytes.iter().all(u8::is_ascii_digit);
    if !alpha && !numeric {
        return Err(invalid_format(CatalogueField::RegionSubtag));
    }
    Ok(RegionSubtag(value.to_owned()))
}

fn validate_bcp47_tag(value: &str) -> Result<Bcp47Tag, CatalogueValidationError> {
    if value.len() < 2 || value.chars().count() > MAX_BCP47_TAG_CHARS || !value.is_ascii() {
        return Err(invalid_format(CatalogueField::Bcp47Tag));
    }
    Ok(Bcp47Tag(value.to_owned()))
}

fn validate_text(
    value: &str,
    field: CatalogueField,
    max_chars: usize,
    require_nfc: bool,
) -> Result<(), CatalogueValidationError> {
    let count = value.chars().count();
    if count == 0 {
        return Err(CatalogueValidationError::new(
            field,
            CatalogueValidationCategory::Empty,
        ));
    }
    if count > max_chars {
        return Err(CatalogueValidationError::new(
            field,
            CatalogueValidationCategory::LimitExceeded,
        ));
    }
    if value.chars().any(char::is_control) {
        return Err(CatalogueValidationError::new(
            field,
            CatalogueValidationCategory::ContainsControl,
        ));
    }
    if require_nfc && !value.nfc().eq(value.chars()) {
        return Err(CatalogueValidationError::new(
            field,
            CatalogueValidationCategory::NotNfc,
        ));
    }
    Ok(())
}

fn invalid_format(field: CatalogueField) -> CatalogueValidationError {
    CatalogueValidationError::new(field, CatalogueValidationCategory::InvalidFormat)
}

fn compute_digest(
    schema_version: u32,
    catalogue_version: CatalogueVersion,
    options: &[LanguageOptionRevision],
) -> CatalogueDigest {
    let mut ordered: Vec<&LanguageOptionRevision> = options.iter().collect();
    ordered.sort_by_key(|option| option.language_option_id);

    let mut hash = Sha256::new();
    hash.update(CATALOGUE_DIGEST_DOMAIN);
    hash.update(schema_version.to_be_bytes());
    hash.update(catalogue_version.get().to_be_bytes());
    hash.update((ordered.len() as u32).to_be_bytes());

    for option in ordered {
        hash.update(option.language_option_id.as_bytes());
        hash_string(&mut hash, option.language_subtag.as_str());
        hash_nullable_string(
            &mut hash,
            option.script_subtag.as_ref().map(ScriptSubtag::as_str),
        );
        hash_nullable_string(
            &mut hash,
            option.region_subtag.as_ref().map(RegionSubtag::as_str),
        );
        hash_string(&mut hash, option.bcp47_tag.as_str());
        hash_string(&mut hash, option.direction.as_str());
        hash_bool(&mut hash, option.role_support.native());
        hash_bool(&mut hash, option.role_support.learning());
        hash_bool(&mut hash, option.role_support.target());
        hash_bool(&mut hash, option.requires_script_selection);
        hash_string(&mut hash, &option.localized_name_key);
        hash_string(&mut hash, &option.autonym_nfc);
    }

    CatalogueDigest(hash.finalize().into())
}

fn hash_string(hash: &mut Sha256, value: &str) {
    let bytes = value.as_bytes();
    hash.update((bytes.len() as u32).to_be_bytes());
    hash.update(bytes);
}

fn hash_nullable_string(hash: &mut Sha256, value: Option<&str>) {
    match value {
        Some(value) => {
            hash.update([1]);
            hash_string(hash, value);
        }
        None => hash.update([0]),
    }
}

fn hash_bool(hash: &mut Sha256, value: bool) {
    hash.update([u8::from(value)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    const VECTOR_DIGEST: &str = "204587ff55592538e566f0862a6e631b6ff031465b0a942ddf07c4e66b68838b";

    fn option(id: &str, language: &str, autonym: &str) -> LanguageOptionInput {
        LanguageOptionInput {
            language_option_id: id.to_owned(),
            language_subtag: language.to_owned(),
            script_subtag: None,
            region_subtag: None,
            bcp47_tag: language.to_owned(),
            direction: "ltr".to_owned(),
            native_supported: true,
            learning_supported: true,
            target_supported: true,
            requires_script_selection: false,
            localized_name_key: format!("language.{language}"),
            autonym_nfc: autonym.to_owned(),
        }
    }

    fn vector_input() -> CatalogueInput {
        CatalogueInput {
            schema_version: 1,
            catalogue_version: 1,
            content_digest: VECTOR_DIGEST.to_owned(),
            options: vec![option(
                "00000000-0000-4000-8000-000000000001",
                "en",
                "English",
            )],
        }
    }

    fn two_option_input() -> CatalogueInput {
        CatalogueInput {
            schema_version: 1,
            catalogue_version: 2,
            content_digest: String::new(),
            options: vec![
                option("20000000-0000-4000-8000-000000000002", "fr", "Français"),
                option("10000000-0000-4000-8000-000000000001", "en", "English"),
            ],
        }
    }

    #[test]
    fn profile_domain_catalogue_published_digest_vector_matches() {
        let input = vector_input();
        assert_eq!(
            input.recompute_digest().expect("digest").to_hex(),
            VECTOR_DIGEST
        );
    }

    #[test]
    fn profile_domain_catalogue_declared_digest_matches() {
        let catalogue = ValidatedCatalogue::try_from_input(vector_input()).expect("catalogue");
        assert_eq!(catalogue.digest().to_hex(), VECTOR_DIGEST);
    }

    #[test]
    fn profile_domain_catalogue_declared_digest_mismatch_is_typed() {
        let mut input = vector_input();
        input.content_digest = "00".repeat(32);
        let error = ValidatedCatalogue::try_from_input(input).expect_err("mismatch");
        assert_eq!(error.field(), CatalogueField::ContentDigest);
        assert_eq!(
            error.category(),
            CatalogueValidationCategory::DigestMismatch
        );
        assert!(!error.to_string().contains("English"));
    }

    #[test]
    fn profile_domain_catalogue_option_order_does_not_change_digest() {
        let first = two_option_input();
        let first_digest = first.recompute_digest().expect("first digest");
        let mut second = first.clone();
        second.options.reverse();
        assert_eq!(
            first_digest,
            second.recompute_digest().expect("second digest")
        );
    }

    #[test]
    fn profile_domain_catalogue_semantic_field_changes_digest() {
        let first = vector_input();
        let first_digest = first.recompute_digest().expect("first digest");
        let mut second = first;
        second.options[0].localized_name_key = "language.english".to_owned();
        assert_ne!(
            first_digest,
            second.recompute_digest().expect("second digest")
        );
    }

    #[test]
    fn profile_domain_catalogue_one_boolean_bit_changes_digest() {
        let first = vector_input();
        let first_digest = first.recompute_digest().expect("first digest");
        let mut second = first;
        second.options[0].target_supported = false;
        assert_ne!(
            first_digest,
            second.recompute_digest().expect("second digest")
        );
    }

    #[test]
    fn profile_domain_catalogue_nullable_script_changes_digest() {
        let first = vector_input();
        let first_digest = first.recompute_digest().expect("first digest");
        let mut second = first;
        second.options[0].script_subtag = Some("Latn".to_owned());
        second.options[0].bcp47_tag = "en-Latn".to_owned();
        assert_ne!(
            first_digest,
            second.recompute_digest().expect("second digest")
        );
    }

    #[test]
    fn profile_domain_catalogue_nullable_region_changes_digest() {
        let first = vector_input();
        let first_digest = first.recompute_digest().expect("first digest");
        let mut second = first;
        second.options[0].region_subtag = Some("GB".to_owned());
        second.options[0].bcp47_tag = "en-GB".to_owned();
        assert_ne!(
            first_digest,
            second.recompute_digest().expect("second digest")
        );
    }

    #[test]
    fn profile_domain_catalogue_utf8_bytes_change_digest() {
        let first = vector_input();
        let first_digest = first.recompute_digest().expect("first digest");
        let mut second = first;
        second.options[0].autonym_nfc = "Énglish".to_owned();
        assert_ne!(
            first_digest,
            second.recompute_digest().expect("second digest")
        );
    }

    #[test]
    fn profile_domain_catalogue_all_false_support_is_valid() {
        let mut input = vector_input();
        input.options[0].native_supported = false;
        input.options[0].learning_supported = false;
        input.options[0].target_supported = false;
        input = input.with_recomputed_digest().expect("recomputed input");
        let catalogue = ValidatedCatalogue::try_from_input(input).expect("catalogue");
        assert!(!catalogue.options()[0].role_support().any());
    }
}
