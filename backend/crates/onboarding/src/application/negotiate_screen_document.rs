//! Capability negotiation for semantic ScreenDocument delivery (FR-SCR-006..009).
//!
//! Selects the highest mutually supported document schema and a required-section
//! plan whose declared fallbacks are independently supportable of each primary,
//! including baseline `learning_language_selector_fallback` / `default`. Unknown
//! optional sections are skipped. This module does not assemble an issued
//! document, persist resolution state, or write audits.

use std::collections::BTreeSet;

use thiserror::Error;

use super::audit_policy::OnboardingCompatibilityFailure;
use crate::domain::screen_document::{
    CONTRACT_MAJOR, LanguageTag, SchemaVersion, ScreenActionType, ScreenComponentType,
    ScreenVariant,
};

/// Server-supported document schema versions, ordered lowest to highest (ADR-0003).
pub const SERVER_DOCUMENT_SCHEMA_VERSIONS: &[&str] = &["1"];

/// Guided baseline required sections for this slice (no experiment assignment).
pub const GUIDED_BASELINE_REQUIRED_SECTIONS: &[RequiredSectionKind] = &[
    RequiredSectionKind::RoleExplanation,
    RequiredSectionKind::NativeLanguageSelection,
    RequiredSectionKind::LearningLanguageSelection,
    RequiredSectionKind::TargetLanguagesSelection,
    RequiredSectionKind::LanguageProfileConfirmation,
    RequiredSectionKind::LanguageProfileSubmission,
];

const MAX_APPLICATION_VERSION_CHARS: usize = 64;
const MAX_SCHEMA_VERSIONS: usize = 8;
const MAX_COMPONENTS: usize = 32;
const MAX_ACTIONS: usize = 16;
const MAX_VARIANTS: usize = 16;
const MAX_EXTENSIONS: usize = 8;
const MAX_LOCALES: usize = 16;
const MAX_EXTENSION_VERSIONS: usize = 4;
const MAX_EXTENSION_VARIANTS: usize = 8;
const MAX_EXTENSION_COMPONENT_CHARS: usize = 64;
const MAX_EXTENSION_VARIANT_CHARS: usize = 32;

/// Provider-neutral client platform discriminator from TypeSpec `ClientPlatform`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientPlatform {
    Web,
    Android,
    Ios,
}

impl ClientPlatform {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "web" => Some(Self::Web),
            "android" => Some(Self::Android),
            "ios" => Some(Self::Ios),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Android => "android",
            Self::Ios => "ios",
        }
    }
}

/// Closed required-section kinds from TypeSpec `RequiredScreenSection`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RequiredSectionKind {
    RoleExplanation,
    NativeLanguageSelection,
    LearningLanguageSelection,
    TargetLanguagesSelection,
    CompactLanguageProfileSelection,
    LanguageProfileConfirmation,
    LanguageProfileSubmission,
}

/// Optional content the server may offer; unsupported tuples are skipped (FR-SCR-008).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfferedOptionalSection {
    ProgressIndicator,
    ValidationSummary,
    Extension {
        component_type: String,
        extension_version: u16,
        variant: String,
    },
}

/// Which typed path a capable client can render for one required section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectedComponentPath {
    Primary,
    Fallback,
}

/// Allowlisted component type and variant tuple.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComponentTuple {
    component: ScreenComponentType,
    variant: ScreenVariant,
}

impl ComponentTuple {
    #[must_use]
    pub const fn component(self) -> ScreenComponentType {
        self.component
    }

    #[must_use]
    pub const fn variant(self) -> ScreenVariant {
        self.variant
    }
}

/// One negotiated required section: primary plus an independent fallback tuple.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NegotiatedRequiredSection {
    kind: RequiredSectionKind,
    selected_path: SelectedComponentPath,
    primary: ComponentTuple,
    fallback: ComponentTuple,
    nested_fallback_components: Vec<ComponentTuple>,
}

impl NegotiatedRequiredSection {
    #[must_use]
    pub const fn kind(&self) -> RequiredSectionKind {
        self.kind
    }

    #[must_use]
    pub const fn selected_path(&self) -> SelectedComponentPath {
        self.selected_path
    }

    #[must_use]
    pub const fn primary(&self) -> ComponentTuple {
        self.primary
    }

    #[must_use]
    pub const fn fallback(&self) -> ComponentTuple {
        self.fallback
    }

    #[must_use]
    pub fn nested_fallback_components(&self) -> &[ComponentTuple] {
        &self.nested_fallback_components
    }

    #[must_use]
    pub fn selected_tuple(&self) -> ComponentTuple {
        match self.selected_path {
            SelectedComponentPath::Primary => self.primary,
            SelectedComponentPath::Fallback => self.fallback,
        }
    }
}

/// Capability-compatible plan. No `AccountBindingId` is selected or invented here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NegotiatedScreenDocument {
    schema_version: SchemaVersion,
    platform: ClientPlatform,
    requested_presentation_locale: LanguageTag,
    selected_locale: LanguageTag,
    required_sections: Vec<NegotiatedRequiredSection>,
    included_optional_sections: Vec<OfferedOptionalSection>,
    skipped_optional_sections: Vec<OfferedOptionalSection>,
}

impl NegotiatedScreenDocument {
    #[must_use]
    pub fn schema_version(&self) -> &SchemaVersion {
        &self.schema_version
    }

    #[must_use]
    pub const fn platform(&self) -> ClientPlatform {
        self.platform
    }

    #[must_use]
    pub fn requested_presentation_locale(&self) -> &LanguageTag {
        &self.requested_presentation_locale
    }

    #[must_use]
    pub fn selected_locale(&self) -> &LanguageTag {
        &self.selected_locale
    }

    #[must_use]
    pub fn required_sections(&self) -> &[NegotiatedRequiredSection] {
        &self.required_sections
    }

    #[must_use]
    pub fn included_optional_sections(&self) -> &[OfferedOptionalSection] {
        &self.included_optional_sections
    }

    #[must_use]
    pub fn skipped_optional_sections(&self) -> &[OfferedOptionalSection] {
        &self.skipped_optional_sections
    }
}

/// Validated client capability report (FR-SCR-006).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientCapabilities {
    contract_major: u16,
    platform: ClientPlatform,
    application_version: String,
    requested_presentation_locale: LanguageTag,
    document_schema_versions: Vec<SchemaVersion>,
    supported_components: BTreeSet<ScreenComponentType>,
    supported_actions: BTreeSet<ScreenActionType>,
    supported_variants: BTreeSet<ScreenVariant>,
    supported_extensions: Vec<ExtensionCapability>,
    supported_locales: Vec<LanguageTag>,
}

impl ClientCapabilities {
    /// Accept a structurally bounded capability report. Mutual schema selection happens
    /// in [`negotiate_screen_document`].
    pub fn try_from_input(input: ClientCapabilitiesInput) -> Result<Self, ClientCapabilitiesError> {
        let application_version = input.application_version;
        let chars = application_version.chars().count();
        if chars == 0 || chars > MAX_APPLICATION_VERSION_CHARS {
            return Err(ClientCapabilitiesError::InvalidApplicationVersion);
        }

        let document_schema_versions =
            parse_unique_schema_versions(input.document_schema_versions)?;
        let supported_components = unique_bounded_set(input.supported_components, MAX_COMPONENTS)?;
        let supported_actions = unique_bounded_set(input.supported_actions, MAX_ACTIONS)?;
        let supported_variants = unique_bounded_set(input.supported_variants, MAX_VARIANTS)?;
        if input.supported_extensions.len() > MAX_EXTENSIONS
            || has_duplicate_extension_objects(&input.supported_extensions)
        {
            return Err(ClientCapabilitiesError::InvalidExtensions);
        }
        let supported_extensions = input
            .supported_extensions
            .into_iter()
            .map(ExtensionCapability::try_from_input)
            .collect::<Result<Vec<_>, _>>()?;
        let requested_presentation_locale = LanguageTag::new(input.requested_presentation_locale)
            .map_err(|_| ClientCapabilitiesError::InvalidLocales)?;
        let supported_locales = parse_unique_locales(input.supported_locales)?;

        Ok(Self {
            contract_major: input.contract_major,
            platform: input.platform,
            application_version,
            requested_presentation_locale,
            document_schema_versions,
            supported_components,
            supported_actions,
            supported_variants,
            supported_extensions,
            supported_locales,
        })
    }

    #[must_use]
    pub const fn contract_major(&self) -> u16 {
        self.contract_major
    }

    #[must_use]
    pub const fn platform(&self) -> ClientPlatform {
        self.platform
    }

    #[must_use]
    pub fn application_version(&self) -> &str {
        &self.application_version
    }
}

/// Construction input matching TypeSpec `ClientCapabilities` bounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientCapabilitiesInput {
    pub contract_major: u16,
    pub platform: ClientPlatform,
    pub application_version: String,
    pub requested_presentation_locale: String,
    pub document_schema_versions: Vec<String>,
    pub supported_components: Vec<ScreenComponentType>,
    pub supported_actions: Vec<ScreenActionType>,
    pub supported_variants: Vec<ScreenVariant>,
    pub supported_extensions: Vec<ExtensionCapabilityInput>,
    pub supported_locales: Vec<String>,
}

/// Bounded optional extension capability tuple.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionCapabilityInput {
    pub component_type: String,
    pub versions: Vec<u16>,
    pub variants: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExtensionCapability {
    component_type: String,
    versions: BTreeSet<u16>,
    variants: BTreeSet<String>,
}

impl ExtensionCapability {
    fn try_from_input(input: ExtensionCapabilityInput) -> Result<Self, ClientCapabilitiesError> {
        if !is_extension_token(&input.component_type, MAX_EXTENSION_COMPONENT_CHARS) {
            return Err(ClientCapabilitiesError::InvalidExtensions);
        }
        if input.versions.is_empty()
            || input.versions.len() > MAX_EXTENSION_VERSIONS
            || has_duplicates(&input.versions)
        {
            return Err(ClientCapabilitiesError::InvalidExtensions);
        }
        if input.variants.is_empty()
            || input.variants.len() > MAX_EXTENSION_VARIANTS
            || has_duplicates(&input.variants)
            || input
                .variants
                .iter()
                .any(|variant| !is_extension_token(variant, MAX_EXTENSION_VARIANT_CHARS))
        {
            return Err(ClientCapabilitiesError::InvalidExtensions);
        }
        Ok(Self {
            component_type: input.component_type,
            versions: input.versions.into_iter().collect(),
            variants: input.variants.into_iter().collect(),
        })
    }

    fn supports(&self, component_type: &str, version: u16, variant: &str) -> bool {
        self.component_type == component_type
            && self.versions.contains(&version)
            && self.variants.contains(variant)
    }
}

/// Failures constructing a capability report before negotiation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ClientCapabilitiesError {
    #[error("application version is missing or exceeds the documented bound")]
    InvalidApplicationVersion,
    #[error("document schema versions are missing, duplicated, or invalid")]
    InvalidSchemaVersions,
    #[error("supported component, action, or variant allowlists are invalid")]
    InvalidAllowlists,
    #[error("supported extension capabilities are invalid")]
    InvalidExtensions,
    #[error("presentation locales are missing, duplicated, or invalid")]
    InvalidLocales,
}

/// Fail-closed negotiation outcomes mapped to [`OnboardingCompatibilityFailure`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum NegotiateScreenDocumentError {
    #[error("no mutually supported schema or contract major")]
    CapabilityMismatch,
    #[error("required section has no independently supportable fallback")]
    RequiredSectionUnsupported,
    #[error("required content would use a forbidden or non-independent tuple")]
    ForbiddenActionOrValue,
}

impl NegotiateScreenDocumentError {
    /// Typed audit/code mapping for later compatibility-failure recording (T128).
    #[must_use]
    pub const fn compatibility_failure(self) -> OnboardingCompatibilityFailure {
        match self {
            Self::CapabilityMismatch => OnboardingCompatibilityFailure::CapabilityMismatch,
            Self::RequiredSectionUnsupported => {
                OnboardingCompatibilityFailure::RequiredSectionUnsupported
            }
            Self::ForbiddenActionOrValue => OnboardingCompatibilityFailure::ForbiddenActionOrValue,
        }
    }
}

/// Select the highest mutual schema and independently supportable required fallbacks.
///
/// Does not issue a binding, assemble wire components, or record an audit.
#[must_use = "negotiation success or compatibility failure must be handled"]
pub fn negotiate_screen_document(
    capabilities: &ClientCapabilities,
    required_sections: &[RequiredSectionKind],
    optional_sections: &[OfferedOptionalSection],
) -> Result<NegotiatedScreenDocument, NegotiateScreenDocumentError> {
    if capabilities.contract_major != CONTRACT_MAJOR {
        return Err(NegotiateScreenDocumentError::CapabilityMismatch);
    }
    let Some(schema_version) = highest_mutual_schema(
        &capabilities.document_schema_versions,
        SERVER_DOCUMENT_SCHEMA_VERSIONS,
    ) else {
        return Err(NegotiateScreenDocumentError::CapabilityMismatch);
    };
    if required_sections.is_empty() {
        return Err(NegotiateScreenDocumentError::RequiredSectionUnsupported);
    }
    let mut seen_kinds = BTreeSet::new();
    let mut negotiated_required = Vec::with_capacity(required_sections.len());
    for kind in required_sections {
        if !seen_kinds.insert(*kind) {
            return Err(NegotiateScreenDocumentError::RequiredSectionUnsupported);
        }
        negotiated_required.push(negotiate_required_section(capabilities, *kind)?);
    }

    let selected_locale = select_locale(capabilities);
    let mut included_optional_sections = Vec::new();
    let mut skipped_optional_sections = Vec::new();
    for offered in optional_sections {
        if optional_is_supported(capabilities, offered) {
            included_optional_sections.push(offered.clone());
        } else {
            skipped_optional_sections.push(offered.clone());
        }
    }

    Ok(NegotiatedScreenDocument {
        schema_version,
        platform: capabilities.platform,
        requested_presentation_locale: capabilities.requested_presentation_locale.clone(),
        selected_locale,
        required_sections: negotiated_required,
        included_optional_sections,
        skipped_optional_sections,
    })
}

fn highest_mutual_schema(
    client_versions: &[SchemaVersion],
    server_low_to_high: &[&str],
) -> Option<SchemaVersion> {
    server_low_to_high.iter().rev().find_map(|server| {
        client_versions
            .iter()
            .find(|client| client.as_str() == *server)
            .cloned()
    })
}

fn select_locale(capabilities: &ClientCapabilities) -> LanguageTag {
    if capabilities
        .supported_locales
        .iter()
        .any(|locale| locale.as_str() == capabilities.requested_presentation_locale.as_str())
    {
        capabilities.requested_presentation_locale.clone()
    } else {
        capabilities
            .supported_locales
            .first()
            .cloned()
            .expect("supported_locales is non-empty after ClientCapabilities::try_from_input")
    }
}

fn negotiate_required_section(
    capabilities: &ClientCapabilities,
    kind: RequiredSectionKind,
) -> Result<NegotiatedRequiredSection, NegotiateScreenDocumentError> {
    let catalog = required_section_catalog(kind);
    if !catalog.fallback.is_independent_of(&catalog.primary) {
        return Err(NegotiateScreenDocumentError::ForbiddenActionOrValue);
    }
    let primary_supported = capabilities.supports_spec(&catalog.primary);
    let fallback_supported = capabilities.supports_spec(&catalog.fallback);
    let selected_path = if primary_supported {
        SelectedComponentPath::Primary
    } else if fallback_supported {
        SelectedComponentPath::Fallback
    } else {
        return Err(NegotiateScreenDocumentError::RequiredSectionUnsupported);
    };
    Ok(NegotiatedRequiredSection {
        kind,
        selected_path,
        primary: catalog.primary.tuple(),
        fallback: catalog.fallback.tuple(),
        nested_fallback_components: catalog
            .fallback
            .nested
            .iter()
            .map(ComponentSpec::tuple)
            .collect(),
    })
}

fn optional_is_supported(
    capabilities: &ClientCapabilities,
    offered: &OfferedOptionalSection,
) -> bool {
    match offered {
        OfferedOptionalSection::ProgressIndicator => {
            capabilities.supports_spec(&PROGRESS_INDICATOR)
        }
        OfferedOptionalSection::ValidationSummary => {
            capabilities.supports_spec(&VALIDATION_SUMMARY)
        }
        OfferedOptionalSection::Extension {
            component_type,
            extension_version,
            variant,
        } => capabilities
            .supported_extensions
            .iter()
            .any(|extension| extension.supports(component_type, *extension_version, variant)),
    }
}

impl ClientCapabilities {
    fn supports_spec(&self, spec: &ComponentSpec) -> bool {
        self.supported_components.contains(&spec.component)
            && self.supported_variants.contains(&spec.variant)
            && spec
                .actions
                .iter()
                .all(|action| self.supported_actions.contains(action))
            && spec.nested.iter().all(|nested| self.supports_spec(nested))
    }
}

#[derive(Clone, Copy)]
struct ComponentSpec {
    component: ScreenComponentType,
    variant: ScreenVariant,
    actions: &'static [ScreenActionType],
    nested: &'static [ComponentSpec],
}

impl ComponentSpec {
    const fn tuple(&self) -> ComponentTuple {
        ComponentTuple {
            component: self.component,
            variant: self.variant,
        }
    }

    fn is_independent_of(&self, primary: &ComponentSpec) -> bool {
        self.component != primary.component || self.variant != primary.variant
    }
}

struct RequiredSectionCatalog {
    primary: ComponentSpec,
    fallback: ComponentSpec,
}

fn required_section_catalog(kind: RequiredSectionKind) -> RequiredSectionCatalog {
    match kind {
        RequiredSectionKind::RoleExplanation => RequiredSectionCatalog {
            primary: ROLE_EXPLANATION_PRIMARY,
            fallback: TEXT_NOTICE_FALLBACK,
        },
        RequiredSectionKind::NativeLanguageSelection => RequiredSectionCatalog {
            primary: LANGUAGE_ROLE_SELECTOR_PRIMARY,
            fallback: NATIVE_LANGUAGE_SELECTOR_FALLBACK,
        },
        RequiredSectionKind::LearningLanguageSelection => RequiredSectionCatalog {
            primary: LANGUAGE_ROLE_SELECTOR_PRIMARY,
            fallback: LEARNING_LANGUAGE_SELECTOR_FALLBACK,
        },
        RequiredSectionKind::TargetLanguagesSelection => RequiredSectionCatalog {
            primary: LANGUAGE_ROLE_SELECTOR_PRIMARY,
            fallback: TARGET_LANGUAGE_SELECTOR_FALLBACK,
        },
        RequiredSectionKind::CompactLanguageProfileSelection => RequiredSectionCatalog {
            primary: COMPACT_LANGUAGE_PROFILE_SELECTOR_PRIMARY,
            fallback: GUIDED_LANGUAGE_PROFILE_SELECTION_FALLBACK,
        },
        RequiredSectionKind::LanguageProfileConfirmation => RequiredSectionCatalog {
            primary: LANGUAGE_PROFILE_CONFIRMATION_PRIMARY,
            fallback: PROFILE_SUMMARY_FALLBACK,
        },
        RequiredSectionKind::LanguageProfileSubmission => RequiredSectionCatalog {
            primary: LANGUAGE_PROFILE_SUBMISSION_PRIMARY,
            fallback: SUBMISSION_FALLBACK,
        },
    }
}

const ROLE_EXPLANATION_PRIMARY: ComponentSpec = ComponentSpec {
    component: ScreenComponentType::RoleExplanation,
    variant: ScreenVariant::Guided,
    actions: &[ScreenActionType::Advance],
    nested: &[],
};

const TEXT_NOTICE_FALLBACK: ComponentSpec = ComponentSpec {
    component: ScreenComponentType::TextNoticeFallback,
    variant: ScreenVariant::Default,
    actions: &[ScreenActionType::Advance],
    nested: &[],
};

const LANGUAGE_ROLE_SELECTOR_PRIMARY: ComponentSpec = ComponentSpec {
    component: ScreenComponentType::LanguageRoleSelector,
    variant: ScreenVariant::Guided,
    actions: &[ScreenActionType::ConfirmRole],
    nested: &[],
};

const NATIVE_LANGUAGE_SELECTOR_FALLBACK: ComponentSpec = ComponentSpec {
    component: ScreenComponentType::NativeLanguageSelectorFallback,
    variant: ScreenVariant::Default,
    actions: &[ScreenActionType::ConfirmRole],
    nested: &[],
};

const LEARNING_LANGUAGE_SELECTOR_FALLBACK: ComponentSpec = ComponentSpec {
    component: ScreenComponentType::LearningLanguageSelectorFallback,
    variant: ScreenVariant::Default,
    actions: &[ScreenActionType::ConfirmRole],
    nested: &[],
};

const TARGET_LANGUAGE_SELECTOR_FALLBACK: ComponentSpec = ComponentSpec {
    component: ScreenComponentType::TargetLanguageSelectorFallback,
    variant: ScreenVariant::Default,
    actions: &[ScreenActionType::ConfirmRole],
    nested: &[],
};

const COMPACT_LANGUAGE_PROFILE_SELECTOR_PRIMARY: ComponentSpec = ComponentSpec {
    component: ScreenComponentType::CompactLanguageProfileSelector,
    variant: ScreenVariant::Compact,
    actions: &[ScreenActionType::Advance],
    nested: &[],
};

const GUIDED_LANGUAGE_PROFILE_SELECTION_FALLBACK: ComponentSpec = ComponentSpec {
    component: ScreenComponentType::GuidedLanguageProfileSelectionFallback,
    variant: ScreenVariant::Guided,
    actions: &[],
    nested: &[
        NATIVE_LANGUAGE_SELECTOR_FALLBACK,
        LEARNING_LANGUAGE_SELECTOR_FALLBACK,
        TARGET_LANGUAGE_SELECTOR_FALLBACK,
    ],
};

const LANGUAGE_PROFILE_CONFIRMATION_PRIMARY: ComponentSpec = ComponentSpec {
    component: ScreenComponentType::LanguageProfileConfirmation,
    variant: ScreenVariant::Default,
    actions: &[ScreenActionType::Advance, ScreenActionType::GoBack],
    nested: &[],
};

const PROFILE_SUMMARY_FALLBACK: ComponentSpec = ComponentSpec {
    component: ScreenComponentType::ProfileSummaryFallback,
    variant: ScreenVariant::Default,
    actions: &[ScreenActionType::Advance, ScreenActionType::GoBack],
    nested: &[],
};

const LANGUAGE_PROFILE_SUBMISSION_PRIMARY: ComponentSpec = ComponentSpec {
    component: ScreenComponentType::LanguageProfileSubmission,
    variant: ScreenVariant::Default,
    actions: &[
        ScreenActionType::SubmitLanguageProfile,
        ScreenActionType::ExitOnboarding,
    ],
    nested: &[],
};

const SUBMISSION_FALLBACK: ComponentSpec = ComponentSpec {
    component: ScreenComponentType::SubmissionFallback,
    variant: ScreenVariant::Default,
    actions: &[
        ScreenActionType::SubmitLanguageProfile,
        ScreenActionType::ExitOnboarding,
    ],
    nested: &[],
};

const PROGRESS_INDICATOR: ComponentSpec = ComponentSpec {
    component: ScreenComponentType::ProgressIndicator,
    variant: ScreenVariant::Default,
    actions: &[],
    nested: &[],
};

const VALIDATION_SUMMARY: ComponentSpec = ComponentSpec {
    component: ScreenComponentType::ValidationSummary,
    variant: ScreenVariant::Default,
    actions: &[],
    nested: &[],
};

fn parse_unique_schema_versions(
    versions: Vec<String>,
) -> Result<Vec<SchemaVersion>, ClientCapabilitiesError> {
    if versions.is_empty() || versions.len() > MAX_SCHEMA_VERSIONS || has_duplicates(&versions) {
        return Err(ClientCapabilitiesError::InvalidSchemaVersions);
    }
    versions
        .into_iter()
        .map(|version| {
            SchemaVersion::new(version).map_err(|_| ClientCapabilitiesError::InvalidSchemaVersions)
        })
        .collect()
}

fn parse_unique_locales(locales: Vec<String>) -> Result<Vec<LanguageTag>, ClientCapabilitiesError> {
    if locales.is_empty() || locales.len() > MAX_LOCALES || has_duplicates(&locales) {
        return Err(ClientCapabilitiesError::InvalidLocales);
    }
    locales
        .into_iter()
        .map(|locale| LanguageTag::new(locale).map_err(|_| ClientCapabilitiesError::InvalidLocales))
        .collect()
}

fn unique_bounded_set<T: Copy + Ord>(
    items: Vec<T>,
    max: usize,
) -> Result<BTreeSet<T>, ClientCapabilitiesError> {
    if items.is_empty() || items.len() > max || has_duplicates(&items) {
        return Err(ClientCapabilitiesError::InvalidAllowlists);
    }
    Ok(items.into_iter().collect())
}

/// TypeSpec `uniqueItems` on `supportedExtensions` compares complete
/// `ExtensionCapability` objects. Distinct objects may share `componentType`
/// (for example, disjoint version or variant sets) and remain contract-valid.
fn has_duplicate_extension_objects(extensions: &[ExtensionCapabilityInput]) -> bool {
    let mut seen = BTreeSet::new();
    extensions.iter().any(|extension| {
        !seen.insert((
            &extension.component_type,
            &extension.versions,
            &extension.variants,
        ))
    })
}

fn has_duplicates<T: Ord>(items: &[T]) -> bool {
    let mut seen = BTreeSet::new();
    items.iter().any(|item| !seen.insert(item))
}

fn is_extension_token(value: &str, max_chars: usize) -> bool {
    let count = value.chars().count();
    if count == 0 || count > max_chars {
        return false;
    }
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {
            chars.all(|item| item.is_ascii_lowercase() || item.is_ascii_digit() || item == '_')
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_actions() -> Vec<ScreenActionType> {
        vec![
            ScreenActionType::Advance,
            ScreenActionType::GoBack,
            ScreenActionType::ConfirmRole,
            ScreenActionType::SubmitLanguageProfile,
            ScreenActionType::ExitOnboarding,
        ]
    }

    fn capabilities(
        schema_versions: &[&str],
        components: Vec<ScreenComponentType>,
        variants: Vec<ScreenVariant>,
    ) -> ClientCapabilities {
        ClientCapabilities::try_from_input(ClientCapabilitiesInput {
            contract_major: CONTRACT_MAJOR,
            platform: ClientPlatform::Web,
            application_version: "0.0.0-fixture".to_owned(),
            requested_presentation_locale: "en".to_owned(),
            document_schema_versions: schema_versions
                .iter()
                .map(|version| (*version).to_owned())
                .collect(),
            supported_components: components,
            supported_actions: all_actions(),
            supported_variants: variants,
            supported_extensions: Vec::new(),
            supported_locales: vec!["en".to_owned(), "ar".to_owned()],
        })
        .expect("valid capabilities")
    }

    fn learning_fallback_only() -> ClientCapabilities {
        capabilities(
            &["1"],
            vec![
                ScreenComponentType::TextNoticeFallback,
                ScreenComponentType::NativeLanguageSelectorFallback,
                ScreenComponentType::LearningLanguageSelectorFallback,
                ScreenComponentType::TargetLanguageSelectorFallback,
                ScreenComponentType::GuidedLanguageProfileSelectionFallback,
                ScreenComponentType::ProfileSummaryFallback,
                ScreenComponentType::SubmissionFallback,
            ],
            vec![ScreenVariant::Default, ScreenVariant::Guided],
        )
    }

    fn guided_with_primaries() -> ClientCapabilities {
        capabilities(
            &["1"],
            vec![
                ScreenComponentType::RoleExplanation,
                ScreenComponentType::TextNoticeFallback,
                ScreenComponentType::LanguageRoleSelector,
                ScreenComponentType::NativeLanguageSelectorFallback,
                ScreenComponentType::LearningLanguageSelectorFallback,
                ScreenComponentType::TargetLanguageSelectorFallback,
                ScreenComponentType::LanguageProfileConfirmation,
                ScreenComponentType::ProfileSummaryFallback,
                ScreenComponentType::LanguageProfileSubmission,
                ScreenComponentType::SubmissionFallback,
            ],
            vec![ScreenVariant::Default, ScreenVariant::Guided],
        )
    }

    fn section(
        plan: &NegotiatedScreenDocument,
        kind: RequiredSectionKind,
    ) -> &NegotiatedRequiredSection {
        plan.required_sections()
            .iter()
            .find(|section| section.kind() == kind)
            .expect("section present")
    }

    #[test]
    fn highest_mutual_schema_prefers_the_highest_shared_server_version() {
        let client = [
            SchemaVersion::new("1").expect("v1"),
            SchemaVersion::new("2").expect("v2"),
        ];
        let selected = highest_mutual_schema(&client, &["1", "2"]).expect("mutual");
        assert_eq!(selected.as_str(), "2");
        let older_only =
            highest_mutual_schema(&[SchemaVersion::new("1").expect("v1")], &["1", "2"])
                .expect("older");
        assert_eq!(older_only.as_str(), "1");
        assert!(highest_mutual_schema(&client, &["3"]).is_none());
    }

    #[test]
    fn newer_client_with_future_schema_still_selects_current_server_schema() {
        let plan = negotiate_screen_document(
            &guided_with_primaries_versions(&["2", "1"]),
            GUIDED_BASELINE_REQUIRED_SECTIONS,
            &[],
        )
        .expect("mutual current schema");
        assert_eq!(plan.schema_version().as_str(), "1");
    }

    fn guided_with_primaries_versions(versions: &[&str]) -> ClientCapabilities {
        ClientCapabilities::try_from_input(ClientCapabilitiesInput {
            contract_major: CONTRACT_MAJOR,
            platform: ClientPlatform::Web,
            application_version: "0.0.0-fixture".to_owned(),
            requested_presentation_locale: "en".to_owned(),
            document_schema_versions: versions
                .iter()
                .map(|version| (*version).to_owned())
                .collect(),
            supported_components: vec![
                ScreenComponentType::RoleExplanation,
                ScreenComponentType::TextNoticeFallback,
                ScreenComponentType::LanguageRoleSelector,
                ScreenComponentType::NativeLanguageSelectorFallback,
                ScreenComponentType::LearningLanguageSelectorFallback,
                ScreenComponentType::TargetLanguageSelectorFallback,
                ScreenComponentType::LanguageProfileConfirmation,
                ScreenComponentType::ProfileSummaryFallback,
                ScreenComponentType::LanguageProfileSubmission,
                ScreenComponentType::SubmissionFallback,
            ],
            supported_actions: all_actions(),
            supported_variants: vec![ScreenVariant::Default, ScreenVariant::Guided],
            supported_extensions: Vec::new(),
            supported_locales: vec!["en".to_owned()],
        })
        .expect("valid capabilities")
    }

    #[test]
    fn future_only_schema_is_capability_mismatch() {
        let error = negotiate_screen_document(
            &guided_with_primaries_versions(&["2"]),
            GUIDED_BASELINE_REQUIRED_SECTIONS,
            &[],
        )
        .expect_err("no mutual schema");
        assert_eq!(error, NegotiateScreenDocumentError::CapabilityMismatch);
        assert_eq!(
            error.compatibility_failure(),
            OnboardingCompatibilityFailure::CapabilityMismatch
        );
    }

    #[test]
    fn wrong_contract_major_is_capability_mismatch() {
        let capabilities = ClientCapabilities::try_from_input(ClientCapabilitiesInput {
            contract_major: 2,
            platform: ClientPlatform::Ios,
            application_version: "0.0.0-fixture".to_owned(),
            requested_presentation_locale: "en".to_owned(),
            document_schema_versions: vec!["1".to_owned()],
            supported_components: vec![
                ScreenComponentType::TextNoticeFallback,
                ScreenComponentType::NativeLanguageSelectorFallback,
                ScreenComponentType::LearningLanguageSelectorFallback,
                ScreenComponentType::TargetLanguageSelectorFallback,
                ScreenComponentType::GuidedLanguageProfileSelectionFallback,
                ScreenComponentType::ProfileSummaryFallback,
                ScreenComponentType::SubmissionFallback,
            ],
            supported_actions: all_actions(),
            supported_variants: vec![ScreenVariant::Default, ScreenVariant::Guided],
            supported_extensions: Vec::new(),
            supported_locales: vec!["en".to_owned()],
        })
        .expect("structurally valid");
        let error =
            negotiate_screen_document(&capabilities, GUIDED_BASELINE_REQUIRED_SECTIONS, &[])
                .expect_err("wrong major");
        assert_eq!(error, NegotiateScreenDocumentError::CapabilityMismatch);
    }

    #[test]
    fn learning_fallback_only_selects_independent_learning_language_selector_fallback_default() {
        let plan = negotiate_screen_document(
            &learning_fallback_only(),
            GUIDED_BASELINE_REQUIRED_SECTIONS,
            &[],
        )
        .expect("compatible via independent fallbacks");
        let learning = section(&plan, RequiredSectionKind::LearningLanguageSelection);
        assert_eq!(learning.selected_path(), SelectedComponentPath::Fallback);
        assert_eq!(
            learning.primary(),
            ComponentTuple {
                component: ScreenComponentType::LanguageRoleSelector,
                variant: ScreenVariant::Guided,
            }
        );
        assert_eq!(
            learning.fallback(),
            ComponentTuple {
                component: ScreenComponentType::LearningLanguageSelectorFallback,
                variant: ScreenVariant::Default,
            }
        );
        assert_ne!(learning.primary(), learning.fallback());
        assert_eq!(
            section(&plan, RequiredSectionKind::NativeLanguageSelection).selected_tuple(),
            ComponentTuple {
                component: ScreenComponentType::NativeLanguageSelectorFallback,
                variant: ScreenVariant::Default,
            }
        );
        assert_eq!(
            section(&plan, RequiredSectionKind::RoleExplanation).selected_path(),
            SelectedComponentPath::Fallback
        );
    }

    #[test]
    fn guided_primaries_are_selected_when_independently_supportable_fallbacks_also_exist() {
        let plan = negotiate_screen_document(
            &guided_with_primaries(),
            GUIDED_BASELINE_REQUIRED_SECTIONS,
            &[],
        )
        .expect("compatible");
        let learning = section(&plan, RequiredSectionKind::LearningLanguageSelection);
        assert_eq!(learning.selected_path(), SelectedComponentPath::Primary);
        assert_eq!(
            learning.fallback().component(),
            ScreenComponentType::LearningLanguageSelectorFallback
        );
        assert_eq!(learning.fallback().variant(), ScreenVariant::Default);
    }

    #[test]
    fn compact_without_compact_selector_uses_guided_fallback_including_learning_default() {
        let caps = capabilities(
            &["1"],
            vec![
                ScreenComponentType::GuidedLanguageProfileSelectionFallback,
                ScreenComponentType::NativeLanguageSelectorFallback,
                ScreenComponentType::LearningLanguageSelectorFallback,
                ScreenComponentType::TargetLanguageSelectorFallback,
                ScreenComponentType::TextNoticeFallback,
                ScreenComponentType::ProfileSummaryFallback,
                ScreenComponentType::SubmissionFallback,
                ScreenComponentType::RoleExplanation,
                ScreenComponentType::LanguageProfileConfirmation,
                ScreenComponentType::LanguageProfileSubmission,
            ],
            vec![ScreenVariant::Default, ScreenVariant::Guided],
        );
        let plan = negotiate_screen_document(
            &caps,
            &[RequiredSectionKind::CompactLanguageProfileSelection],
            &[],
        )
        .expect("downgrade to guided fallback");
        let compact = section(&plan, RequiredSectionKind::CompactLanguageProfileSelection);
        assert_eq!(compact.selected_path(), SelectedComponentPath::Fallback);
        assert_eq!(
            compact.fallback().component(),
            ScreenComponentType::GuidedLanguageProfileSelectionFallback
        );
        assert_eq!(compact.fallback().variant(), ScreenVariant::Guided);
        assert!(
            compact
                .nested_fallback_components()
                .contains(&ComponentTuple {
                    component: ScreenComponentType::LearningLanguageSelectorFallback,
                    variant: ScreenVariant::Default,
                })
        );
    }

    #[test]
    fn compact_guided_fallback_without_nested_learning_fallback_is_unsupported() {
        let caps = capabilities(
            &["1"],
            vec![
                ScreenComponentType::GuidedLanguageProfileSelectionFallback,
                ScreenComponentType::NativeLanguageSelectorFallback,
                ScreenComponentType::TargetLanguageSelectorFallback,
            ],
            vec![ScreenVariant::Default, ScreenVariant::Guided],
        );
        let error = negotiate_screen_document(
            &caps,
            &[RequiredSectionKind::CompactLanguageProfileSelection],
            &[],
        )
        .expect_err("nested learning fallback is required for independent compact fallback");
        assert_eq!(
            error,
            NegotiateScreenDocumentError::RequiredSectionUnsupported
        );
    }

    #[test]
    fn compact_primary_is_selected_when_client_reports_compact_selector() {
        let caps = capabilities(
            &["1"],
            vec![
                ScreenComponentType::CompactLanguageProfileSelector,
                ScreenComponentType::GuidedLanguageProfileSelectionFallback,
                ScreenComponentType::LearningLanguageSelectorFallback,
                ScreenComponentType::NativeLanguageSelectorFallback,
                ScreenComponentType::TargetLanguageSelectorFallback,
                ScreenComponentType::LanguageProfileConfirmation,
                ScreenComponentType::ProfileSummaryFallback,
                ScreenComponentType::LanguageProfileSubmission,
                ScreenComponentType::SubmissionFallback,
            ],
            vec![
                ScreenVariant::Default,
                ScreenVariant::Guided,
                ScreenVariant::Compact,
            ],
        );
        let plan = negotiate_screen_document(
            &caps,
            &[RequiredSectionKind::CompactLanguageProfileSelection],
            &[],
        )
        .expect("compact primary");
        let compact = section(&plan, RequiredSectionKind::CompactLanguageProfileSelection);
        assert_eq!(compact.selected_path(), SelectedComponentPath::Primary);
        assert_eq!(
            compact.primary().component(),
            ScreenComponentType::CompactLanguageProfileSelector
        );
        assert_eq!(compact.primary().variant(), ScreenVariant::Compact);
        assert_ne!(compact.primary(), compact.fallback());
    }

    #[test]
    fn required_section_without_independent_fallback_support_is_rejected() {
        let caps = capabilities(
            &["1"],
            vec![ScreenComponentType::TextNoticeFallback],
            vec![ScreenVariant::Default],
        );
        let error = negotiate_screen_document(
            &caps,
            &[RequiredSectionKind::LearningLanguageSelection],
            &[],
        )
        .expect_err("unsupported required");
        assert_eq!(
            error,
            NegotiateScreenDocumentError::RequiredSectionUnsupported
        );
        assert_eq!(
            error.compatibility_failure(),
            OnboardingCompatibilityFailure::RequiredSectionUnsupported
        );
    }

    #[test]
    fn language_role_selector_without_learning_fallback_still_uses_primary() {
        let caps = capabilities(
            &["1"],
            vec![ScreenComponentType::LanguageRoleSelector],
            vec![ScreenVariant::Guided],
        );
        let plan = negotiate_screen_document(
            &caps,
            &[RequiredSectionKind::LearningLanguageSelection],
            &[],
        )
        .expect("primary path");
        assert_eq!(
            section(&plan, RequiredSectionKind::LearningLanguageSelection).selected_path(),
            SelectedComponentPath::Primary
        );
    }

    fn guided_with_extensions(extensions: Vec<ExtensionCapabilityInput>) -> ClientCapabilities {
        ClientCapabilities::try_from_input(ClientCapabilitiesInput {
            contract_major: CONTRACT_MAJOR,
            platform: ClientPlatform::Web,
            application_version: "0.0.0-fixture".to_owned(),
            requested_presentation_locale: "en".to_owned(),
            document_schema_versions: vec!["1".to_owned()],
            supported_components: vec![
                ScreenComponentType::RoleExplanation,
                ScreenComponentType::TextNoticeFallback,
                ScreenComponentType::LanguageRoleSelector,
                ScreenComponentType::NativeLanguageSelectorFallback,
                ScreenComponentType::LearningLanguageSelectorFallback,
                ScreenComponentType::TargetLanguageSelectorFallback,
                ScreenComponentType::LanguageProfileConfirmation,
                ScreenComponentType::ProfileSummaryFallback,
                ScreenComponentType::LanguageProfileSubmission,
                ScreenComponentType::SubmissionFallback,
            ],
            supported_actions: all_actions(),
            supported_variants: vec![ScreenVariant::Default, ScreenVariant::Guided],
            supported_extensions: extensions,
            supported_locales: vec!["en".to_owned()],
        })
        .expect("valid capabilities")
    }

    #[test]
    fn distinct_extension_objects_sharing_component_type_are_accepted_and_evaluated_independently()
    {
        let caps = guided_with_extensions(vec![
            ExtensionCapabilityInput {
                component_type: "beta_notice".to_owned(),
                versions: vec![1],
                variants: vec!["default".to_owned()],
            },
            ExtensionCapabilityInput {
                component_type: "beta_notice".to_owned(),
                versions: vec![2],
                variants: vec!["compact".to_owned()],
            },
        ]);
        let matching_default = OfferedOptionalSection::Extension {
            component_type: "beta_notice".to_owned(),
            extension_version: 1,
            variant: "default".to_owned(),
        };
        let matching_compact = OfferedOptionalSection::Extension {
            component_type: "beta_notice".to_owned(),
            extension_version: 2,
            variant: "compact".to_owned(),
        };
        let unmatched_cross_product = OfferedOptionalSection::Extension {
            component_type: "beta_notice".to_owned(),
            extension_version: 1,
            variant: "compact".to_owned(),
        };
        let plan = negotiate_screen_document(
            &caps,
            GUIDED_BASELINE_REQUIRED_SECTIONS,
            &[
                matching_default.clone(),
                matching_compact.clone(),
                unmatched_cross_product.clone(),
            ],
        )
        .expect("required sections remain compatible");
        assert_eq!(
            plan.included_optional_sections(),
            &[matching_default, matching_compact]
        );
        assert_eq!(plan.skipped_optional_sections(), &[unmatched_cross_product]);
    }

    #[test]
    fn duplicate_complete_extension_capability_objects_are_rejected() {
        let error = ClientCapabilities::try_from_input(ClientCapabilitiesInput {
            contract_major: CONTRACT_MAJOR,
            platform: ClientPlatform::Web,
            application_version: "0.0.0-fixture".to_owned(),
            requested_presentation_locale: "en".to_owned(),
            document_schema_versions: vec!["1".to_owned()],
            supported_components: vec![
                ScreenComponentType::RoleExplanation,
                ScreenComponentType::TextNoticeFallback,
                ScreenComponentType::LanguageRoleSelector,
                ScreenComponentType::NativeLanguageSelectorFallback,
                ScreenComponentType::LearningLanguageSelectorFallback,
                ScreenComponentType::TargetLanguageSelectorFallback,
                ScreenComponentType::LanguageProfileConfirmation,
                ScreenComponentType::ProfileSummaryFallback,
                ScreenComponentType::LanguageProfileSubmission,
                ScreenComponentType::SubmissionFallback,
            ],
            supported_actions: all_actions(),
            supported_variants: vec![ScreenVariant::Default, ScreenVariant::Guided],
            supported_extensions: vec![
                ExtensionCapabilityInput {
                    component_type: "beta_notice".to_owned(),
                    versions: vec![1],
                    variants: vec!["default".to_owned()],
                },
                ExtensionCapabilityInput {
                    component_type: "beta_notice".to_owned(),
                    versions: vec![1],
                    variants: vec!["default".to_owned()],
                },
            ],
            supported_locales: vec!["en".to_owned()],
        })
        .expect_err("uniqueItems applies to complete extension objects");
        assert_eq!(error, ClientCapabilitiesError::InvalidExtensions);
    }

    #[test]
    fn unknown_optional_extension_is_skipped_without_breaking_required_sections() {
        let plan = negotiate_screen_document(
            &guided_with_primaries(),
            GUIDED_BASELINE_REQUIRED_SECTIONS,
            &[
                OfferedOptionalSection::ProgressIndicator,
                OfferedOptionalSection::Extension {
                    component_type: "beta_notice".to_owned(),
                    extension_version: 1,
                    variant: "default".to_owned(),
                },
            ],
        )
        .expect("required sections remain compatible");
        assert!(plan.included_optional_sections().is_empty());
        assert_eq!(plan.skipped_optional_sections().len(), 2);
        assert_eq!(
            plan.required_sections().len(),
            GUIDED_BASELINE_REQUIRED_SECTIONS.len()
        );
    }

    #[test]
    fn known_optional_progress_is_included_when_the_client_supports_it() {
        let caps = capabilities(
            &["1"],
            vec![
                ScreenComponentType::RoleExplanation,
                ScreenComponentType::TextNoticeFallback,
                ScreenComponentType::LanguageRoleSelector,
                ScreenComponentType::NativeLanguageSelectorFallback,
                ScreenComponentType::LearningLanguageSelectorFallback,
                ScreenComponentType::TargetLanguageSelectorFallback,
                ScreenComponentType::LanguageProfileConfirmation,
                ScreenComponentType::ProfileSummaryFallback,
                ScreenComponentType::LanguageProfileSubmission,
                ScreenComponentType::SubmissionFallback,
                ScreenComponentType::ProgressIndicator,
            ],
            vec![ScreenVariant::Default, ScreenVariant::Guided],
        );
        let plan = negotiate_screen_document(
            &caps,
            GUIDED_BASELINE_REQUIRED_SECTIONS,
            &[OfferedOptionalSection::ProgressIndicator],
        )
        .expect("optional included");
        assert_eq!(
            plan.included_optional_sections(),
            &[OfferedOptionalSection::ProgressIndicator]
        );
        assert!(plan.skipped_optional_sections().is_empty());
    }

    #[test]
    fn learning_fallback_catalog_is_independent_of_language_role_selector_guided() {
        let catalog = required_section_catalog(RequiredSectionKind::LearningLanguageSelection);
        assert!(catalog.fallback.is_independent_of(&catalog.primary));
        assert_eq!(
            catalog.fallback.component,
            ScreenComponentType::LearningLanguageSelectorFallback
        );
        assert_eq!(catalog.fallback.variant, ScreenVariant::Default);
        assert_eq!(
            catalog.primary.component,
            ScreenComponentType::LanguageRoleSelector
        );
        assert_eq!(catalog.primary.variant, ScreenVariant::Guided);
    }

    #[test]
    fn requested_locale_is_selected_when_listed_in_supported_locales() {
        let plan = negotiate_screen_document(
            &guided_with_primaries(),
            GUIDED_BASELINE_REQUIRED_SECTIONS,
            &[],
        )
        .expect("compatible");
        assert_eq!(plan.selected_locale().as_str(), "en");
        assert_eq!(plan.requested_presentation_locale().as_str(), "en");
    }

    #[test]
    fn negotiation_result_debug_does_not_mention_account_binding() {
        let plan = negotiate_screen_document(
            &learning_fallback_only(),
            GUIDED_BASELINE_REQUIRED_SECTIONS,
            &[],
        )
        .expect("compatible");
        let rendered = format!("{plan:?}");
        assert!(
            !rendered.contains("AccountBindingId"),
            "negotiation must not invent a binding: {rendered}"
        );
    }
}
