//! Immutable `LanguageSet` domain model and role-selection invariants.
//!
//! Construction validates selections against a published catalogue snapshot.
//! Accepted sets store canonical option identities, the catalogue version used for
//! acceptance, and the stamped normalization-rule version required by the data model.
//! Live support annotations never rewrite an already constructed set.
//!
//! Target cardinality is the product-owner limit for this feature: exactly 1..=5
//! unique targets (CL-001 / FR-LS-001 / contracts / migration defense).
//!
//! Deterministic target ordering key: [`LanguageOptionId`]'s byte-wise `Ord`
//! (same order used by catalogue digest sorting). Caller input order is discarded
//! only after duplicate detection succeeds.
//!
//! # Canonical-ID boundary
//!
//! [`LanguageSet::try_accept`] accepts only canonical [`LanguageOptionId`] values.
//! T056 exposes no alias vocabulary or alias resolver; alias and caller-text
//! resolution belong to an earlier catalogue/input boundary. This module validates
//! catalogue membership and role support for those already-canonical IDs.

use std::fmt;

use super::catalogue::{
    CatalogueVersion, LanguageOptionId, LanguageOptionRevision, ValidatedCatalogue,
};

/// Product-approved maximum unique target languages (CL-001).
pub const MAX_TARGET_LANGUAGES: usize = 5;

/// Active rule identity stamped into newly accepted sets.
///
/// Data-model field: `language_profile.language_sets.normalization_rule_version`.
/// Each [`LanguageSet`] stores its own owned copy so later changes to this constant
/// cannot rewrite already constructed values.
const CURRENT_NORMALIZATION_RULE_VERSION: &str = "language-set-normalization-v1";

/// Role selected when validating catalogue support for a new `LanguageSet`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LanguageSetRole {
    Native,
    Learning,
    Target,
}

/// Closed, bounded domain failures for versioning and role-selection validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguageSetError {
    /// Version `0` is not a valid LanguageSet version.
    InvalidZeroVersion,
    /// Checked increment overflowed the representable positive version range.
    VersionOverflow,
    /// Target list was empty after resolution.
    TargetLanguageRequired,
    /// Target list exceeded [`MAX_TARGET_LANGUAGES`].
    TargetLanguageLimitExceeded,
    /// Two target inputs resolved to the same canonical option ID.
    DuplicateTargetLanguage,
    /// The canonical native option also appeared among targets.
    NativeLanguageIsTarget,
    /// Option unknown in the catalogue or unsupported for the requested role.
    UnsupportedLanguage { role: LanguageSetRole },
    /// Option requires an explicit script-qualified catalogue choice (FR-LS-010).
    WritingSystemRequired { role: LanguageSetRole },
}

impl fmt::Display for LanguageSetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidZeroVersion => f.write_str("language set version must be positive"),
            Self::VersionOverflow => f.write_str("language set version overflow"),
            Self::TargetLanguageRequired => f.write_str("at least one target language is required"),
            Self::TargetLanguageLimitExceeded => f.write_str("target language limit exceeded"),
            Self::DuplicateTargetLanguage => f.write_str("duplicate target language"),
            Self::NativeLanguageIsTarget => f.write_str("native language must not be a target"),
            Self::UnsupportedLanguage { role } => {
                write!(f, "unsupported language for role {role:?}")
            }
            Self::WritingSystemRequired { role } => {
                write!(f, "writing system required for role {role:?}")
            }
        }
    }
}

impl std::error::Error for LanguageSetError {}

/// Positive LanguageSet version. First accepted version is exactly `1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LanguageSetVersion(u64);

impl LanguageSetVersion {
    /// First accepted LanguageSet version.
    pub const FIRST: Self = Self(1);

    /// PostgreSQL `bigint`-compatible upper bound (matches catalogue version policy).
    const MAX: u64 = i64::MAX as u64;

    /// Construct a positive version. Rejects `0` and values above the signed bigint max.
    pub fn new(value: u64) -> Result<Self, LanguageSetError> {
        if value == 0 {
            return Err(LanguageSetError::InvalidZeroVersion);
        }
        if value > Self::MAX {
            return Err(LanguageSetError::VersionOverflow);
        }
        Ok(Self(value))
    }

    /// Borrow the positive integer version.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Checked successor: increments by exactly one.
    pub fn next(self) -> Result<Self, LanguageSetError> {
        let next = self
            .0
            .checked_add(1)
            .ok_or(LanguageSetError::VersionOverflow)?;
        Self::new(next)
    }
}

/// Normalized native/learning/target selection used for unchanged-save detection.
///
/// Equality ignores LanguageSet version, catalogue version, persistence state, labels,
/// and caller target order (targets are stored sorted by [`LanguageOptionId`] `Ord`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LanguageSetSelection {
    native_option_id: LanguageOptionId,
    learning_option_id: LanguageOptionId,
    target_option_ids: Vec<LanguageOptionId>,
}

impl LanguageSetSelection {
    #[must_use]
    pub const fn native_option_id(&self) -> LanguageOptionId {
        self.native_option_id
    }

    #[must_use]
    pub const fn learning_option_id(&self) -> LanguageOptionId {
        self.learning_option_id
    }

    #[must_use]
    pub fn target_option_ids(&self) -> &[LanguageOptionId] {
        &self.target_option_ids
    }
}

/// One accepted, immutable LanguageSet version.
#[derive(Debug, Clone)]
pub struct LanguageSet {
    version: LanguageSetVersion,
    catalogue_version: CatalogueVersion,
    normalization_rule_version: String,
    native_option_id: LanguageOptionId,
    learning_option_id: LanguageOptionId,
    target_option_ids: Vec<LanguageOptionId>,
}

impl LanguageSet {
    /// Validate and construct a LanguageSet from canonical catalogue option IDs.
    ///
    /// Inputs must already be canonical [`LanguageOptionId`] values. Alias or
    /// caller-text resolution is outside this boundary.
    ///
    /// Processing order:
    /// 1. look up native ID in the catalogue
    /// 2. look up learning ID in the catalogue
    /// 3. look up every target ID in the catalogue
    /// 4. reject unknown / role-unsupported / script-ambiguous selections
    /// 5. detect duplicate canonical target IDs (before any set deduplication)
    /// 6. reject native among targets
    /// 7. sort targets by [`LanguageOptionId`] `Ord`
    /// 8. construct the immutable value with stamped normalization-rule version
    pub fn try_accept(
        version: LanguageSetVersion,
        catalogue: &ValidatedCatalogue,
        native_option_id: LanguageOptionId,
        learning_option_id: LanguageOptionId,
        target_option_ids: impl IntoIterator<Item = LanguageOptionId>,
    ) -> Result<Self, LanguageSetError> {
        let native = lookup_for_role(catalogue, native_option_id, LanguageSetRole::Native)?;
        let learning = lookup_for_role(catalogue, learning_option_id, LanguageSetRole::Learning)?;

        let mut resolved_targets = Vec::new();
        for target_id in target_option_ids {
            let target = lookup_for_role(catalogue, target_id, LanguageSetRole::Target)?;
            resolved_targets.push(target.language_option_id());
        }

        if resolved_targets.is_empty() {
            return Err(LanguageSetError::TargetLanguageRequired);
        }
        if resolved_targets.len() > MAX_TARGET_LANGUAGES {
            return Err(LanguageSetError::TargetLanguageLimitExceeded);
        }

        // Duplicate detection before any set-based deduplication.
        for (index, candidate) in resolved_targets.iter().enumerate() {
            if resolved_targets[..index].contains(candidate) {
                return Err(LanguageSetError::DuplicateTargetLanguage);
            }
        }

        let native_id = native.language_option_id();
        if resolved_targets.contains(&native_id) {
            return Err(LanguageSetError::NativeLanguageIsTarget);
        }

        resolved_targets.sort_unstable();

        Ok(Self {
            version,
            catalogue_version: catalogue.catalogue_version(),
            normalization_rule_version: CURRENT_NORMALIZATION_RULE_VERSION.to_owned(),
            native_option_id: native_id,
            learning_option_id: learning.language_option_id(),
            target_option_ids: resolved_targets,
        })
    }

    #[must_use]
    pub const fn version(&self) -> LanguageSetVersion {
        self.version
    }

    #[must_use]
    pub const fn catalogue_version(&self) -> CatalogueVersion {
        self.catalogue_version
    }

    /// Stamped data-model `normalization_rule_version` for this accepted set.
    #[must_use]
    pub fn normalization_rule_version(&self) -> &str {
        &self.normalization_rule_version
    }

    #[must_use]
    pub const fn native_option_id(&self) -> LanguageOptionId {
        self.native_option_id
    }

    #[must_use]
    pub const fn learning_option_id(&self) -> LanguageOptionId {
        self.learning_option_id
    }

    #[must_use]
    pub fn target_option_ids(&self) -> &[LanguageOptionId] {
        &self.target_option_ids
    }

    /// Normalized selection for unchanged-save comparison (excludes version metadata).
    #[must_use]
    pub fn selection(&self) -> LanguageSetSelection {
        LanguageSetSelection {
            native_option_id: self.native_option_id,
            learning_option_id: self.learning_option_id,
            target_option_ids: self.target_option_ids.clone(),
        }
    }

    /// Explicit semantic comparison of normalized selections.
    #[must_use]
    pub fn selection_eq(&self, other: &Self) -> bool {
        self.selection() == other.selection()
    }
}

fn lookup_for_role(
    catalogue: &ValidatedCatalogue,
    option_id: LanguageOptionId,
    role: LanguageSetRole,
) -> Result<&LanguageOptionRevision, LanguageSetError> {
    let option = catalogue
        .options()
        .iter()
        .find(|option| option.language_option_id() == option_id)
        .ok_or(LanguageSetError::UnsupportedLanguage { role })?;

    if option.requires_script_selection() {
        return Err(LanguageSetError::WritingSystemRequired { role });
    }

    let supported = match role {
        LanguageSetRole::Native => option.role_support().native(),
        LanguageSetRole::Learning => option.role_support().learning(),
        LanguageSetRole::Target => option.role_support().target(),
    };
    if !supported {
        return Err(LanguageSetError::UnsupportedLanguage { role });
    }

    Ok(option)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::catalogue::{CatalogueInput, LanguageOptionInput};

    struct OptionSpec {
        id: &'static str,
        language: &'static str,
        script: Option<&'static str>,
        region: Option<&'static str>,
        direction: &'static str,
        native: bool,
        learning: bool,
        target: bool,
        requires_script: bool,
    }

    fn option(spec: OptionSpec) -> LanguageOptionInput {
        let mut tag = spec.language.to_owned();
        if let Some(script) = spec.script {
            tag.push('-');
            tag.push_str(script);
        }
        if let Some(region) = spec.region {
            tag.push('-');
            tag.push_str(region);
        }
        LanguageOptionInput {
            language_option_id: spec.id.to_owned(),
            language_subtag: spec.language.to_owned(),
            script_subtag: spec.script.map(str::to_owned),
            region_subtag: spec.region.map(str::to_owned),
            bcp47_tag: tag.clone(),
            direction: spec.direction.to_owned(),
            native_supported: spec.native,
            learning_supported: spec.learning,
            target_supported: spec.target,
            requires_script_selection: spec.requires_script,
            localized_name_key: format!("language.{tag}"),
            autonym_nfc: tag,
        }
    }

    fn full_support(
        id: &'static str,
        language: &'static str,
        script: Option<&'static str>,
        region: Option<&'static str>,
        direction: &'static str,
    ) -> OptionSpec {
        OptionSpec {
            id,
            language,
            script,
            region,
            direction,
            native: true,
            learning: true,
            target: true,
            requires_script: false,
        }
    }

    fn fixture_catalogue() -> ValidatedCatalogue {
        let input = CatalogueInput {
            schema_version: 1,
            catalogue_version: 1,
            content_digest: String::new(),
            options: vec![
                option(full_support(
                    "11111111-1111-4111-8111-111111111101",
                    "en",
                    None,
                    None,
                    "ltr",
                )),
                option(full_support(
                    "11111111-1111-4111-8111-111111111102",
                    "ru",
                    None,
                    None,
                    "ltr",
                )),
                option(full_support(
                    "11111111-1111-4111-8111-111111111103",
                    "ar",
                    None,
                    None,
                    "rtl",
                )),
                option(full_support(
                    "11111111-1111-4111-8111-111111111104",
                    "he",
                    None,
                    None,
                    "rtl",
                )),
                option(full_support(
                    "11111111-1111-4111-8111-111111111105",
                    "pt",
                    None,
                    Some("BR"),
                    "ltr",
                )),
                option(full_support(
                    "11111111-1111-4111-8111-111111111106",
                    "pt",
                    None,
                    Some("PT"),
                    "ltr",
                )),
                option(OptionSpec {
                    id: "11111111-1111-4111-8111-111111111107",
                    language: "zh",
                    script: None,
                    region: None,
                    direction: "ltr",
                    native: true,
                    learning: true,
                    target: true,
                    requires_script: true,
                }),
                option(full_support(
                    "11111111-1111-4111-8111-111111111108",
                    "zh",
                    Some("Hans"),
                    None,
                    "ltr",
                )),
                option(full_support(
                    "11111111-1111-4111-8111-111111111109",
                    "zh",
                    Some("Hant"),
                    None,
                    "ltr",
                )),
                option(full_support(
                    "11111111-1111-4111-8111-11111111110a",
                    "sr",
                    Some("Cyrl"),
                    None,
                    "ltr",
                )),
                option(full_support(
                    "11111111-1111-4111-8111-11111111110b",
                    "sr",
                    Some("Latn"),
                    None,
                    "ltr",
                )),
                option(OptionSpec {
                    id: "11111111-1111-4111-8111-11111111110c",
                    language: "fr",
                    script: None,
                    region: None,
                    direction: "ltr",
                    native: false,
                    learning: true,
                    target: true,
                    requires_script: false,
                }),
                option(OptionSpec {
                    id: "11111111-1111-4111-8111-11111111110d",
                    language: "de",
                    script: None,
                    region: None,
                    direction: "ltr",
                    native: true,
                    learning: false,
                    target: true,
                    requires_script: false,
                }),
                option(OptionSpec {
                    id: "11111111-1111-4111-8111-11111111110e",
                    language: "it",
                    script: None,
                    region: None,
                    direction: "ltr",
                    native: true,
                    learning: true,
                    target: false,
                    requires_script: false,
                }),
                option(full_support(
                    "11111111-1111-4111-8111-11111111110f",
                    "nl",
                    None,
                    None,
                    "ltr",
                )),
                option(full_support(
                    "11111111-1111-4111-8111-111111111110",
                    "pl",
                    None,
                    None,
                    "ltr",
                )),
                option(full_support(
                    "11111111-1111-4111-8111-111111111111",
                    "sv",
                    None,
                    None,
                    "ltr",
                )),
                option(full_support(
                    "11111111-1111-4111-8111-111111111112",
                    "cs",
                    None,
                    None,
                    "ltr",
                )),
            ],
        }
        .with_recomputed_digest()
        .expect("digest");
        ValidatedCatalogue::try_from_input(input).expect("catalogue")
    }

    fn id(catalogue: &ValidatedCatalogue, tag: &str) -> LanguageOptionId {
        catalogue
            .options()
            .iter()
            .find(|option| option.bcp47_tag().as_str() == tag)
            .unwrap_or_else(|| panic!("missing option {tag}"))
            .language_option_id()
    }

    fn accept(
        catalogue: &ValidatedCatalogue,
        native: &str,
        learning: &str,
        targets: &[&str],
    ) -> Result<LanguageSet, LanguageSetError> {
        LanguageSet::try_accept(
            LanguageSetVersion::FIRST,
            catalogue,
            id(catalogue, native),
            id(catalogue, learning),
            targets.iter().map(|tag| id(catalogue, tag)),
        )
    }

    #[test]
    fn profile_domain_language_set_accepts_one_target() {
        let catalogue = fixture_catalogue();
        let set = accept(&catalogue, "en", "ru", &["ar"]).expect("one target");
        assert_eq!(set.target_option_ids().len(), 1);
        assert_eq!(set.target_option_ids()[0], id(&catalogue, "ar"));
        assert_eq!(set.version(), LanguageSetVersion::FIRST);
        assert_eq!(set.catalogue_version(), catalogue.catalogue_version());
        assert_eq!(
            set.normalization_rule_version(),
            CURRENT_NORMALIZATION_RULE_VERSION
        );
    }

    #[test]
    fn profile_domain_language_set_accepts_five_targets() {
        let catalogue = fixture_catalogue();
        let set = accept(
            &catalogue,
            "en",
            "ru",
            &["ar", "he", "pt-BR", "pt-PT", "nl"],
        )
        .expect("five targets");
        assert_eq!(set.target_option_ids().len(), MAX_TARGET_LANGUAGES);
    }

    #[test]
    fn profile_domain_language_set_rejects_empty_targets() {
        let catalogue = fixture_catalogue();
        let error = accept(&catalogue, "en", "ru", &[]).expect_err("empty");
        assert_eq!(error, LanguageSetError::TargetLanguageRequired);
    }

    #[test]
    fn profile_domain_language_set_rejects_six_targets() {
        let catalogue = fixture_catalogue();
        let six = ["ar", "he", "pt-BR", "pt-PT", "nl", "pl"];
        assert_eq!(six.len(), MAX_TARGET_LANGUAGES + 1);
        let error = accept(&catalogue, "en", "ru", &six).expect_err("six targets");
        // Six distinct inputs must not be truncated or deduplicated into a valid set.
        assert_eq!(error, LanguageSetError::TargetLanguageLimitExceeded);
    }

    #[test]
    fn profile_domain_language_set_rejects_duplicate_identical_target_ids() {
        let catalogue = fixture_catalogue();
        let ar = id(&catalogue, "ar");
        let error = LanguageSet::try_accept(
            LanguageSetVersion::FIRST,
            &catalogue,
            id(&catalogue, "en"),
            id(&catalogue, "ru"),
            [ar, ar],
        )
        .expect_err("identical duplicates");
        assert_eq!(error, LanguageSetError::DuplicateTargetLanguage);
    }

    #[test]
    fn profile_domain_language_set_rejects_native_among_targets() {
        let catalogue = fixture_catalogue();
        let error = accept(&catalogue, "en", "ru", &["en"]).expect_err("native target");
        assert_eq!(error, LanguageSetError::NativeLanguageIsTarget);
    }

    #[test]
    fn profile_domain_language_set_accepts_learning_among_targets() {
        let catalogue = fixture_catalogue();
        let set = accept(&catalogue, "en", "ru", &["ru"]).expect("learning target");
        assert_eq!(set.learning_option_id(), id(&catalogue, "ru"));
        assert_eq!(set.target_option_ids(), &[id(&catalogue, "ru")]);
    }

    #[test]
    fn profile_domain_language_set_accepts_native_equal_learning() {
        let catalogue = fixture_catalogue();
        let set = accept(&catalogue, "en", "en", &["ru"]).expect("native=learning");
        assert_eq!(set.native_option_id(), id(&catalogue, "en"));
        assert_eq!(set.learning_option_id(), id(&catalogue, "en"));
        assert_eq!(set.target_option_ids(), &[id(&catalogue, "ru")]);
    }

    #[test]
    fn profile_domain_language_set_rejects_unknown_native() {
        let catalogue = fixture_catalogue();
        let unknown = LanguageOptionId::parse("99999999-9999-4999-8999-999999999999").unwrap();
        let error = LanguageSet::try_accept(
            LanguageSetVersion::FIRST,
            &catalogue,
            unknown,
            id(&catalogue, "ru"),
            [id(&catalogue, "ar")],
        )
        .expect_err("unknown native");
        assert_eq!(
            error,
            LanguageSetError::UnsupportedLanguage {
                role: LanguageSetRole::Native
            }
        );
    }

    #[test]
    fn profile_domain_language_set_rejects_unknown_learning() {
        let catalogue = fixture_catalogue();
        let unknown = LanguageOptionId::parse("99999999-9999-4999-8999-999999999999").unwrap();
        let error = LanguageSet::try_accept(
            LanguageSetVersion::FIRST,
            &catalogue,
            id(&catalogue, "en"),
            unknown,
            [id(&catalogue, "ar")],
        )
        .expect_err("unknown learning");
        assert_eq!(
            error,
            LanguageSetError::UnsupportedLanguage {
                role: LanguageSetRole::Learning
            }
        );
    }

    #[test]
    fn profile_domain_language_set_rejects_unknown_target() {
        let catalogue = fixture_catalogue();
        let unknown = LanguageOptionId::parse("99999999-9999-4999-8999-999999999999").unwrap();
        let error = LanguageSet::try_accept(
            LanguageSetVersion::FIRST,
            &catalogue,
            id(&catalogue, "en"),
            id(&catalogue, "ru"),
            [unknown],
        )
        .expect_err("unknown target");
        assert_eq!(
            error,
            LanguageSetError::UnsupportedLanguage {
                role: LanguageSetRole::Target
            }
        );
    }

    #[test]
    fn profile_domain_language_set_rejects_native_unsupported_for_native_role() {
        let catalogue = fixture_catalogue();
        let error = accept(&catalogue, "fr", "en", &["ru"]).expect_err("native unsupported");
        assert_eq!(
            error,
            LanguageSetError::UnsupportedLanguage {
                role: LanguageSetRole::Native
            }
        );
    }

    #[test]
    fn profile_domain_language_set_rejects_learning_unsupported_for_learning_role() {
        let catalogue = fixture_catalogue();
        let error = accept(&catalogue, "en", "de", &["ru"]).expect_err("learning unsupported");
        assert_eq!(
            error,
            LanguageSetError::UnsupportedLanguage {
                role: LanguageSetRole::Learning
            }
        );
    }

    #[test]
    fn profile_domain_language_set_rejects_target_unsupported_for_target_role() {
        let catalogue = fixture_catalogue();
        let error = accept(&catalogue, "en", "ru", &["it"]).expect_err("target unsupported");
        assert_eq!(
            error,
            LanguageSetError::UnsupportedLanguage {
                role: LanguageSetRole::Target
            }
        );
    }

    #[test]
    fn profile_domain_language_set_rejects_script_required_base_option() {
        let catalogue = fixture_catalogue();
        let error = accept(&catalogue, "zh", "en", &["ru"]).expect_err("script required");
        assert_eq!(
            error,
            LanguageSetError::WritingSystemRequired {
                role: LanguageSetRole::Native
            }
        );
    }

    #[test]
    fn profile_domain_language_set_normalized_selection_ignores_target_order() {
        let catalogue = fixture_catalogue();
        let first = accept(&catalogue, "en", "ru", &["ar", "he", "nl"]).expect("first");
        let second = accept(&catalogue, "en", "ru", &["nl", "ar", "he"]).expect("second");
        assert_eq!(first.selection(), second.selection());
        assert!(first.selection_eq(&second));
        assert_eq!(first.target_option_ids(), second.target_option_ids());
    }

    #[test]
    fn profile_domain_language_set_target_iteration_is_deterministic() {
        let catalogue = fixture_catalogue();
        let set = accept(&catalogue, "en", "ru", &["nl", "ar", "he"]).expect("set");
        let mut expected = vec![
            id(&catalogue, "ar"),
            id(&catalogue, "he"),
            id(&catalogue, "nl"),
        ];
        expected.sort_unstable();
        assert_eq!(set.target_option_ids(), expected.as_slice());
    }

    #[test]
    fn profile_domain_language_set_duplicate_detection_precedes_set_dedup() {
        let catalogue = fixture_catalogue();
        let ar = id(&catalogue, "ar");
        let he = id(&catalogue, "he");
        // Three inputs with a duplicate must fail even though a set would collapse to two.
        let error = LanguageSet::try_accept(
            LanguageSetVersion::FIRST,
            &catalogue,
            id(&catalogue, "en"),
            id(&catalogue, "ru"),
            [ar, he, ar],
        )
        .expect_err("duplicate before dedup");
        assert_eq!(error, LanguageSetError::DuplicateTargetLanguage);
    }

    #[test]
    fn profile_domain_language_set_preserves_distinct_regional_variants() {
        let catalogue = fixture_catalogue();
        let set = accept(&catalogue, "en", "ru", &["pt-BR", "pt-PT"]).expect("regions");
        assert_eq!(set.target_option_ids().len(), 2);
        assert!(set.target_option_ids().contains(&id(&catalogue, "pt-BR")));
        assert!(set.target_option_ids().contains(&id(&catalogue, "pt-PT")));
        assert_ne!(id(&catalogue, "pt-BR"), id(&catalogue, "pt-PT"));
    }

    #[test]
    fn profile_domain_language_set_preserves_distinct_script_variants() {
        let catalogue = fixture_catalogue();
        let set = accept(&catalogue, "en", "ru", &["zh-Hans", "zh-Hant"]).expect("scripts");
        assert_eq!(set.target_option_ids().len(), 2);
        assert_ne!(id(&catalogue, "zh-Hans"), id(&catalogue, "zh-Hant"));
        assert_eq!(
            set.native_option_id(),
            LanguageOptionId::parse(&id(&catalogue, "en").canonical()).unwrap()
        );
    }

    #[test]
    fn profile_domain_language_set_accepts_rtl_options() {
        let catalogue = fixture_catalogue();
        let native_collision =
            accept(&catalogue, "ar", "he", &["ar"]).expect_err("native among targets");
        assert_eq!(native_collision, LanguageSetError::NativeLanguageIsTarget);

        let set = accept(&catalogue, "en", "ar", &["he"]).expect("rtl roles");
        assert_eq!(set.learning_option_id(), id(&catalogue, "ar"));
        assert_eq!(set.target_option_ids(), &[id(&catalogue, "he")]);
        assert_eq!(
            catalogue
                .options()
                .iter()
                .find(|option| option.language_option_id() == set.learning_option_id())
                .expect("ar")
                .direction()
                .as_str(),
            "rtl"
        );
    }

    #[test]
    fn profile_domain_language_set_preserves_canonical_option_identity() {
        let catalogue = fixture_catalogue();
        let en = id(&catalogue, "en");
        let set = accept(&catalogue, "en", "ru", &["ar"]).expect("set");
        assert_eq!(set.native_option_id(), en);
        assert_eq!(set.native_option_id().canonical(), en.canonical());
        // Identity is the option ID, not a reconstructed tag.
        assert_ne!(
            set.native_option_id(),
            id(&catalogue, "ru"),
            "must not collapse identities by shared catalogue membership"
        );
    }

    #[test]
    fn profile_domain_language_set_version_zero_rejected() {
        assert_eq!(
            LanguageSetVersion::new(0),
            Err(LanguageSetError::InvalidZeroVersion)
        );
    }

    #[test]
    fn profile_domain_language_set_version_first_is_one() {
        assert_eq!(LanguageSetVersion::FIRST.get(), 1);
        assert_eq!(
            LanguageSetVersion::new(1).unwrap(),
            LanguageSetVersion::FIRST
        );
    }

    #[test]
    fn profile_domain_language_set_version_next_from_one_is_two() {
        assert_eq!(LanguageSetVersion::FIRST.next().unwrap().get(), 2);
    }

    #[test]
    fn profile_domain_language_set_version_next_increments_by_one() {
        let version = LanguageSetVersion::new(41).unwrap();
        assert_eq!(version.next().unwrap().get(), 42);
    }

    #[test]
    fn profile_domain_language_set_version_max_cannot_wrap() {
        let max = LanguageSetVersion::new(i64::MAX as u64).unwrap();
        assert_eq!(max.next(), Err(LanguageSetError::VersionOverflow));
        assert_eq!(
            LanguageSetVersion::new((i64::MAX as u64) + 1),
            Err(LanguageSetError::VersionOverflow)
        );
    }

    #[test]
    fn profile_domain_language_set_selection_stable_when_catalogue_support_changes() {
        let catalogue = fixture_catalogue();
        let set = accept(&catalogue, "en", "ru", &["ar"]).expect("accepted");
        let before = set.selection();

        let mut evolved = CatalogueInput {
            schema_version: 1,
            catalogue_version: 2,
            content_digest: String::new(),
            options: catalogue
                .options()
                .iter()
                .map(|option| LanguageOptionInput {
                    language_option_id: option.language_option_id().canonical(),
                    language_subtag: option.language_subtag().as_str().to_owned(),
                    script_subtag: option.script_subtag().map(|s| s.as_str().to_owned()),
                    region_subtag: option.region_subtag().map(|s| s.as_str().to_owned()),
                    bcp47_tag: option.bcp47_tag().as_str().to_owned(),
                    direction: option.direction().as_str().to_owned(),
                    native_supported: option.role_support().native(),
                    learning_supported: option.role_support().learning(),
                    target_supported: option.role_support().target(),
                    requires_script_selection: option.requires_script_selection(),
                    localized_name_key: option.localized_name_key().to_owned(),
                    autonym_nfc: option.autonym_nfc().to_owned(),
                })
                .collect(),
        };
        // Flip live support for the stored target; must not mutate the accepted set.
        let ar = evolved
            .options
            .iter_mut()
            .find(|option| option.bcp47_tag == "ar")
            .expect("ar");
        ar.target_supported = false;
        let evolved = evolved.with_recomputed_digest().expect("digest");
        let evolved = ValidatedCatalogue::try_from_input(evolved).expect("evolved");
        assert!(
            !evolved
                .options()
                .iter()
                .find(|option| option.bcp47_tag().as_str() == "ar")
                .unwrap()
                .role_support()
                .target()
        );

        assert_eq!(set.selection(), before);
        assert_eq!(set.target_option_ids()[0], id(&catalogue, "ar"));
        assert_eq!(set.catalogue_version().get(), 1);
        assert_ne!(evolved.catalogue_version(), set.catalogue_version());
    }

    #[test]
    fn profile_domain_language_set_selection_excludes_version_from_equality() {
        let catalogue = fixture_catalogue();
        let first = accept(&catalogue, "en", "ru", &["ar"]).expect("v1");
        let second = LanguageSet::try_accept(
            LanguageSetVersion::new(2).unwrap(),
            &catalogue,
            id(&catalogue, "en"),
            id(&catalogue, "ru"),
            [id(&catalogue, "ar")],
        )
        .expect("v2");
        assert_ne!(first.version(), second.version());
        assert!(first.selection_eq(&second));
    }

    #[test]
    fn profile_domain_language_set_selection_excludes_catalogue_version_from_equality() {
        let first_catalogue = fixture_catalogue();
        let first = accept(&first_catalogue, "en", "ru", &["ar"]).expect("v1 catalogue");

        let mut later_input = CatalogueInput {
            schema_version: 1,
            catalogue_version: 2,
            content_digest: String::new(),
            options: first_catalogue
                .options()
                .iter()
                .map(|option| LanguageOptionInput {
                    language_option_id: option.language_option_id().canonical(),
                    language_subtag: option.language_subtag().as_str().to_owned(),
                    script_subtag: option.script_subtag().map(|s| s.as_str().to_owned()),
                    region_subtag: option.region_subtag().map(|s| s.as_str().to_owned()),
                    bcp47_tag: option.bcp47_tag().as_str().to_owned(),
                    direction: option.direction().as_str().to_owned(),
                    native_supported: option.role_support().native(),
                    learning_supported: option.role_support().learning(),
                    target_supported: option.role_support().target(),
                    requires_script_selection: option.requires_script_selection(),
                    localized_name_key: option.localized_name_key().to_owned(),
                    autonym_nfc: option.autonym_nfc().to_owned(),
                })
                .collect(),
        };
        later_input = later_input.with_recomputed_digest().expect("digest");
        let later_catalogue = ValidatedCatalogue::try_from_input(later_input).expect("later");
        let second = accept(&later_catalogue, "en", "ru", &["ar"]).expect("v2 catalogue");

        assert_ne!(first.catalogue_version(), second.catalogue_version());
        assert!(first.selection_eq(&second));
    }

    #[test]
    fn profile_domain_language_set_stamps_owned_normalization_rule_version() {
        let catalogue = fixture_catalogue();
        let set = accept(&catalogue, "en", "ru", &["ar"]).expect("set");
        let stamped = set.normalization_rule_version().to_owned();
        assert_eq!(stamped, CURRENT_NORMALIZATION_RULE_VERSION);
        // Stored as an owned field, not a live lookup of the active constant.
        assert_eq!(set.normalization_rule_version(), stamped.as_str());
    }
}
