//! ScreenDocument domain assembly (FR-SCR-001..005, ADR-0003, ADR-0007).
//!
//! Issued documents accept exactly one authoritative [`AccountBindingId`]. When
//! `current_profile` is present, assembly enforces
//! `TS-ScreenDocument-accountBindingId-currentProfile-match` and rejects mismatch
//! before any wire serialization exists. Compatibility failures never receive a
//! binding and this module never invents one. Binding is never copied from a nested
//! profile projection without an equality check against the authoritative value.
//!
//! Component types, variants, and actions are closed allowlists. The model has no
//! URL, script, HTML, CSS, platform view class, or unrestricted command field.

use std::collections::BTreeSet;
use std::fmt;

use shared_kernel::{AccountBindingId, ServerInstant};

/// v1 contract major carried on issued documents.
pub const CONTRACT_MAJOR: u16 = 1;
const MAX_REQUIRED_SECTIONS: usize = 12;
const MAX_ALLOWLIST_COMPONENTS: usize = 32;
const MAX_ALLOWLIST_VARIANTS: usize = 16;
const MAX_ALLOWLIST_ACTIONS: usize = 16;
const MAX_SEMANTIC_ID_CHARS: usize = 80;
const MAX_MESSAGE_ID_CHARS: usize = 80;
const MAX_FALLBACK_TEXT_CHARS: usize = 512;
const MAX_LANGUAGE_TAG_CHARS: usize = 35;
const MIN_LANGUAGE_TAG_CHARS: usize = 2;
const MAX_SCHEMA_VERSION_CHARS: usize = 128;
const MAX_CATALOG_SNAPSHOT_ID_CHARS: usize = 128;
const SCREEN_CACHE_LIFETIME_MICROS: i64 = 24 * 60 * 60 * 1_000_000;
/// Mutation authorization lifetime: exactly seven days after issue (CL-002).
const OPERATION_LIFETIME_MICROS: i64 = 7 * SCREEN_CACHE_LIFETIME_MICROS;

/// Closed v1 semantic component types (FR-SCR-004, ADR-0003).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScreenComponentType {
    RoleExplanation,
    LanguageRoleSelector,
    CompactLanguageProfileSelector,
    GuidedLanguageProfileSelectionFallback,
    LanguageProfileConfirmation,
    LanguageProfileSubmission,
    TextNoticeFallback,
    NativeLanguageSelectorFallback,
    LearningLanguageSelectorFallback,
    TargetLanguageSelectorFallback,
    ProfileSummaryFallback,
    SubmissionFallback,
    ProgressIndicator,
    ValidationSummary,
}

impl ScreenComponentType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RoleExplanation => "role_explanation",
            Self::LanguageRoleSelector => "language_role_selector",
            Self::CompactLanguageProfileSelector => "compact_language_profile_selector",
            Self::GuidedLanguageProfileSelectionFallback => {
                "guided_language_profile_selection_fallback"
            }
            Self::LanguageProfileConfirmation => "language_profile_confirmation",
            Self::LanguageProfileSubmission => "language_profile_submission",
            Self::TextNoticeFallback => "text_notice_fallback",
            Self::NativeLanguageSelectorFallback => "native_language_selector_fallback",
            Self::LearningLanguageSelectorFallback => "learning_language_selector_fallback",
            Self::TargetLanguageSelectorFallback => "target_language_selector_fallback",
            Self::ProfileSummaryFallback => "profile_summary_fallback",
            Self::SubmissionFallback => "submission_fallback",
            Self::ProgressIndicator => "progress_indicator",
            Self::ValidationSummary => "validation_summary",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "role_explanation" => Some(Self::RoleExplanation),
            "language_role_selector" => Some(Self::LanguageRoleSelector),
            "compact_language_profile_selector" => Some(Self::CompactLanguageProfileSelector),
            "guided_language_profile_selection_fallback" => {
                Some(Self::GuidedLanguageProfileSelectionFallback)
            }
            "language_profile_confirmation" => Some(Self::LanguageProfileConfirmation),
            "language_profile_submission" => Some(Self::LanguageProfileSubmission),
            "text_notice_fallback" => Some(Self::TextNoticeFallback),
            "native_language_selector_fallback" => Some(Self::NativeLanguageSelectorFallback),
            "learning_language_selector_fallback" => Some(Self::LearningLanguageSelectorFallback),
            "target_language_selector_fallback" => Some(Self::TargetLanguageSelectorFallback),
            "profile_summary_fallback" => Some(Self::ProfileSummaryFallback),
            "submission_fallback" => Some(Self::SubmissionFallback),
            "progress_indicator" => Some(Self::ProgressIndicator),
            "validation_summary" => Some(Self::ValidationSummary),
            _ => None,
        }
    }
}

/// Closed v1 semantic variants (FR-SCR-004).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScreenVariant {
    Default,
    Guided,
    Compact,
}

impl ScreenVariant {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Guided => "guided",
            Self::Compact => "compact",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "default" => Some(Self::Default),
            "guided" => Some(Self::Guided),
            "compact" => Some(Self::Compact),
            _ => None,
        }
    }
}

/// Closed v1 declarative actions (FR-SCR-004, FR-SCR-005).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScreenActionType {
    Advance,
    GoBack,
    ConfirmRole,
    SubmitLanguageProfile,
    ExitOnboarding,
}

impl ScreenActionType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Advance => "advance",
            Self::GoBack => "go_back",
            Self::ConfirmRole => "confirm_role",
            Self::SubmitLanguageProfile => "submit_language_profile",
            Self::ExitOnboarding => "exit_onboarding",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "advance" => Some(Self::Advance),
            "go_back" => Some(Self::GoBack),
            "confirm_role" => Some(Self::ConfirmRole),
            "submit_language_profile" => Some(Self::SubmitLanguageProfile),
            "exit_onboarding" => Some(Self::ExitOnboarding),
            _ => None,
        }
    }
}

/// Visual emphasis for a declarative action. Not a navigation program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionEmphasis {
    Primary,
    Secondary,
    Quiet,
}

impl ActionEmphasis {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Secondary => "secondary",
            Self::Quiet => "quiet",
        }
    }
}

/// Bounded language-role discriminator used by role selectors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguageRole {
    Native,
    Learning,
    Target,
}

impl LanguageRole {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Learning => "learning",
            Self::Target => "target",
        }
    }
}

/// Text direction for presentation locale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextDirection {
    Ltr,
    Rtl,
}

impl TextDirection {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ltr => "ltr",
            Self::Rtl => "rtl",
        }
    }
}

/// Why guided delivery is issued without an experiment assignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuidedWithoutAssignmentReason {
    NotEligible,
    EligibilityUnknown,
    EligibilityUnavailable,
    ClientIncompatible,
    ExistingProfile,
    ExcludedByPolicy,
    ExperimentInactive,
}

impl GuidedWithoutAssignmentReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotEligible => "not_eligible",
            Self::EligibilityUnknown => "eligibility_unknown",
            Self::EligibilityUnavailable => "eligibility_unavailable",
            Self::ClientIncompatible => "client_incompatible",
            Self::ExistingProfile => "existing_profile",
            Self::ExcludedByPolicy => "excluded_by_policy",
            Self::ExperimentInactive => "experiment_inactive",
        }
    }
}

/// Closed assigned layout variant carried on an issued document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignedExperimentVariant {
    Guided,
    Compact,
}

impl AssignedExperimentVariant {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Guided => "guided",
            Self::Compact => "compact",
        }
    }
}

/// Reviewed layout-experiment identity encoded into assigned documents.
const ASSIGNED_LAYOUT_EXPERIMENT_ID: &str = "language-profile-onboarding-layout";
const ASSIGNED_LAYOUT_EXPERIMENT_VERSION: i32 = 1;

/// Applicable experiment delivery for an issued document (FR-SCR-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExperimentDelivery {
    GuidedWithoutAssignment {
        reason: GuidedWithoutAssignmentReason,
    },
    Assigned {
        assignment_id: AssignmentId,
        variant: AssignedExperimentVariant,
        assigned_at: ServerInstant,
    },
}

impl ExperimentDelivery {
    #[must_use]
    pub const fn is_assigned(self) -> bool {
        matches!(self, Self::Assigned { .. })
    }
}

/// Fail-closed assembly failures. No variant carries binding or owner identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenDocumentAssemblyError {
    InvalidSemanticId,
    InvalidLocalizedCopy,
    InvalidLanguageTag,
    InvalidCatalogSnapshotId,
    InvalidSchemaVersion,
    InvalidAllowlists,
    ComponentNotAllowlisted,
    VariantNotAllowlisted,
    ActionNotAllowlisted,
    UnexpectedActionType,
    MissingRequiredSection,
    TooManyRequiredSections,
    DuplicateSectionId,
    AccountBindingMismatch,
    InvalidTimeWindow,
    InvalidDocumentVersion,
    InvalidCatalogVersion,
    InvalidAllowlistVersion,
    UnexpectedComponentVariant,
}

impl fmt::Display for ScreenDocumentAssemblyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidSemanticId => "invalid semantic identifier",
            Self::InvalidLocalizedCopy => "invalid localized copy",
            Self::InvalidLanguageTag => "invalid presentation locale",
            Self::InvalidCatalogSnapshotId => "invalid catalogue snapshot identifier",
            Self::InvalidSchemaVersion => "invalid schema version",
            Self::InvalidAllowlists => "invalid screen allowlists",
            Self::ComponentNotAllowlisted => "component type is not allowlisted",
            Self::VariantNotAllowlisted => "variant is not allowlisted",
            Self::ActionNotAllowlisted => "action type is not allowlisted",
            Self::UnexpectedActionType => "action type does not match the semantic slot",
            Self::MissingRequiredSection => "at least one required section is required",
            Self::TooManyRequiredSections => "required section limit exceeded",
            Self::DuplicateSectionId => "duplicate section identifier",
            Self::AccountBindingMismatch => {
                "current profile account binding does not match the issued document binding"
            }
            Self::InvalidTimeWindow => "document, cache, or operation expiry window is invalid",
            Self::InvalidDocumentVersion => "document version must be positive",
            Self::InvalidCatalogVersion => "catalogue version must be positive",
            Self::InvalidAllowlistVersion => "allowlist version must be positive",
            Self::UnexpectedComponentVariant => "component variant does not match its type",
        })
    }
}

impl std::error::Error for ScreenDocumentAssemblyError {}

macro_rules! uuid_id {
    ($name:ident) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash)]
        pub struct $name([u8; 16]);

        impl $name {
            #[must_use]
            pub const fn from_bytes(bytes: [u8; 16]) -> Self {
                Self(bytes)
            }

            #[must_use]
            pub const fn as_bytes(self) -> [u8; 16] {
                self.0
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "([REDACTED])"))
            }
        }
    };
}

uuid_id!(ScreenDocumentId);
uuid_id!(OnboardingSessionId);
uuid_id!(OperationId);
uuid_id!(CorrelationId);
uuid_id!(AssignmentId);

/// Bounded semantic identifier (TypeSpec `SemanticId`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SemanticId(String);

impl SemanticId {
    pub fn new(value: impl Into<String>) -> Result<Self, ScreenDocumentAssemblyError> {
        let value = value.into();
        if value.is_empty() || value.chars().count() > MAX_SEMANTIC_ID_CHARS {
            return Err(ScreenDocumentAssemblyError::InvalidSemanticId);
        }
        Ok(Self(value))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Bounded schema version string (TypeSpec `SchemaVersion`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaVersion(String);

impl SchemaVersion {
    pub fn new(value: impl Into<String>) -> Result<Self, ScreenDocumentAssemblyError> {
        let value = value.into();
        if value.is_empty() || value.chars().count() > MAX_SCHEMA_VERSION_CHARS {
            return Err(ScreenDocumentAssemblyError::InvalidSchemaVersion);
        }
        Ok(Self(value))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Bounded presentation locale (length only; canonical BCP 47 is application-owned).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageTag(String);

impl LanguageTag {
    pub fn new(value: impl Into<String>) -> Result<Self, ScreenDocumentAssemblyError> {
        let value = value.into();
        let chars = value.chars().count();
        if !(MIN_LANGUAGE_TAG_CHARS..=MAX_LANGUAGE_TAG_CHARS).contains(&chars) {
            return Err(ScreenDocumentAssemblyError::InvalidLanguageTag);
        }
        Ok(Self(value))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Bounded catalogue snapshot identifier referenced by selectors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogSnapshotId(String);

impl CatalogSnapshotId {
    pub fn new(value: impl Into<String>) -> Result<Self, ScreenDocumentAssemblyError> {
        let value = value.into();
        if value.is_empty() || value.chars().count() > MAX_CATALOG_SNAPSHOT_ID_CHARS {
            return Err(ScreenDocumentAssemblyError::InvalidCatalogSnapshotId);
        }
        Ok(Self(value))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Client-rendered copy: message identifier plus bounded fallback text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalizedCopy {
    message_id: String,
    fallback_text: String,
}

impl LocalizedCopy {
    pub fn new(
        message_id: impl Into<String>,
        fallback_text: impl Into<String>,
    ) -> Result<Self, ScreenDocumentAssemblyError> {
        let message_id = message_id.into();
        let fallback_text = fallback_text.into();
        if message_id.is_empty() || message_id.chars().count() > MAX_MESSAGE_ID_CHARS {
            return Err(ScreenDocumentAssemblyError::InvalidLocalizedCopy);
        }
        if fallback_text.chars().count() > MAX_FALLBACK_TEXT_CHARS {
            return Err(ScreenDocumentAssemblyError::InvalidLocalizedCopy);
        }
        Ok(Self {
            message_id,
            fallback_text,
        })
    }

    #[must_use]
    pub fn message_id(&self) -> &str {
        &self.message_id
    }

    #[must_use]
    pub fn fallback_text(&self) -> &str {
        &self.fallback_text
    }
}

/// Nested profile projection whose binding is compared, never copied blindly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurrentProfileBinding {
    account_binding_id: AccountBindingId,
}

impl CurrentProfileBinding {
    #[must_use]
    pub const fn new(account_binding_id: AccountBindingId) -> Self {
        Self { account_binding_id }
    }

    #[must_use]
    pub const fn account_binding_id(self) -> AccountBindingId {
        self.account_binding_id
    }
}

/// Versioned closed allowlists for one issued document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenAllowlists {
    version: u32,
    components: Vec<ScreenComponentType>,
    variants: Vec<ScreenVariant>,
    actions: Vec<ScreenActionType>,
}

impl ScreenAllowlists {
    pub fn try_new(
        version: u32,
        components: Vec<ScreenComponentType>,
        variants: Vec<ScreenVariant>,
        actions: Vec<ScreenActionType>,
    ) -> Result<Self, ScreenDocumentAssemblyError> {
        if version == 0 {
            return Err(ScreenDocumentAssemblyError::InvalidAllowlistVersion);
        }
        if components.is_empty()
            || components.len() > MAX_ALLOWLIST_COMPONENTS
            || variants.is_empty()
            || variants.len() > MAX_ALLOWLIST_VARIANTS
            || actions.is_empty()
            || actions.len() > MAX_ALLOWLIST_ACTIONS
        {
            return Err(ScreenDocumentAssemblyError::InvalidAllowlists);
        }
        if has_duplicates(&components) || has_duplicates(&variants) || has_duplicates(&actions) {
            return Err(ScreenDocumentAssemblyError::InvalidAllowlists);
        }
        Ok(Self {
            version,
            components,
            variants,
            actions,
        })
    }

    #[must_use]
    pub const fn version(&self) -> u32 {
        self.version
    }

    #[must_use]
    pub fn components(&self) -> &[ScreenComponentType] {
        &self.components
    }

    #[must_use]
    pub fn variants(&self) -> &[ScreenVariant] {
        &self.variants
    }

    #[must_use]
    pub fn actions(&self) -> &[ScreenActionType] {
        &self.actions
    }

    fn contains_component(&self, component: ScreenComponentType) -> bool {
        self.components.contains(&component)
    }

    fn contains_variant(&self, variant: ScreenVariant) -> bool {
        self.variants.contains(&variant)
    }

    fn contains_action(&self, action: ScreenActionType) -> bool {
        self.actions.contains(&action)
    }

    fn require(
        &self,
        component: ScreenComponentType,
        variant: ScreenVariant,
        actions: &[ScreenActionType],
    ) -> Result<(), ScreenDocumentAssemblyError> {
        if !self.contains_component(component) {
            return Err(ScreenDocumentAssemblyError::ComponentNotAllowlisted);
        }
        if !self.contains_variant(variant) {
            return Err(ScreenDocumentAssemblyError::VariantNotAllowlisted);
        }
        for action in actions {
            if !self.contains_action(*action) {
                return Err(ScreenDocumentAssemblyError::ActionNotAllowlisted);
            }
        }
        Ok(())
    }
}

/// Declarative semantic action. There is no URL, script, or navigation program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenAction {
    action_id: SemanticId,
    action_type: ScreenActionType,
    label: LocalizedCopy,
    emphasis: ActionEmphasis,
}

impl ScreenAction {
    pub fn new(
        action_id: SemanticId,
        action_type: ScreenActionType,
        label: LocalizedCopy,
        emphasis: ActionEmphasis,
    ) -> Self {
        Self {
            action_id,
            action_type,
            label,
            emphasis,
        }
    }

    #[must_use]
    pub const fn action_type(&self) -> ScreenActionType {
        self.action_type
    }

    #[must_use]
    pub fn action_id(&self) -> &SemanticId {
        &self.action_id
    }

    #[must_use]
    pub fn label(&self) -> &LocalizedCopy {
        &self.label
    }

    #[must_use]
    pub const fn emphasis(&self) -> ActionEmphasis {
        self.emphasis
    }

    fn require_type(&self, expected: ScreenActionType) -> Result<(), ScreenDocumentAssemblyError> {
        if self.action_type == expected {
            Ok(())
        } else {
            Err(ScreenDocumentAssemblyError::UnexpectedActionType)
        }
    }
}

/// Guided role-explanation primary component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleExplanationComponent {
    component_id: SemanticId,
    heading: LocalizedCopy,
    body: LocalizedCopy,
    advance_action: ScreenAction,
}

impl RoleExplanationComponent {
    pub fn new(
        component_id: SemanticId,
        heading: LocalizedCopy,
        body: LocalizedCopy,
        advance_action: ScreenAction,
    ) -> Result<Self, ScreenDocumentAssemblyError> {
        advance_action.require_type(ScreenActionType::Advance)?;
        Ok(Self {
            component_id,
            heading,
            body,
            advance_action,
        })
    }

    #[must_use]
    pub fn component_id(&self) -> &SemanticId {
        &self.component_id
    }

    #[must_use]
    pub fn heading(&self) -> &LocalizedCopy {
        &self.heading
    }

    #[must_use]
    pub fn body(&self) -> &LocalizedCopy {
        &self.body
    }

    #[must_use]
    pub fn advance_action(&self) -> &ScreenAction {
        &self.advance_action
    }

    fn assert_allowlisted(
        &self,
        allowlists: &ScreenAllowlists,
    ) -> Result<(), ScreenDocumentAssemblyError> {
        allowlists.require(
            ScreenComponentType::RoleExplanation,
            ScreenVariant::Guided,
            &[ScreenActionType::Advance],
        )
    }
}

/// Baseline text fallback that every compatible v1 client must render.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextNoticeFallbackComponent {
    component_id: SemanticId,
    heading: LocalizedCopy,
    body: LocalizedCopy,
    advance_action: ScreenAction,
}

impl TextNoticeFallbackComponent {
    pub fn new(
        component_id: SemanticId,
        heading: LocalizedCopy,
        body: LocalizedCopy,
        advance_action: ScreenAction,
    ) -> Result<Self, ScreenDocumentAssemblyError> {
        advance_action.require_type(ScreenActionType::Advance)?;
        Ok(Self {
            component_id,
            heading,
            body,
            advance_action,
        })
    }

    #[must_use]
    pub fn component_id(&self) -> &SemanticId {
        &self.component_id
    }

    #[must_use]
    pub fn heading(&self) -> &LocalizedCopy {
        &self.heading
    }

    #[must_use]
    pub fn body(&self) -> &LocalizedCopy {
        &self.body
    }

    #[must_use]
    pub fn advance_action(&self) -> &ScreenAction {
        &self.advance_action
    }

    fn assert_allowlisted(
        &self,
        allowlists: &ScreenAllowlists,
    ) -> Result<(), ScreenDocumentAssemblyError> {
        allowlists.require(
            ScreenComponentType::TextNoticeFallback,
            ScreenVariant::Default,
            &[ScreenActionType::Advance],
        )
    }
}

/// Guided language-role selector (native, learning, or target).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageRoleSelectorComponent {
    component_id: SemanticId,
    role: LanguageRole,
    prompt: LocalizedCopy,
    catalog_snapshot_id: CatalogSnapshotId,
    confirm_action: ScreenAction,
}

impl LanguageRoleSelectorComponent {
    pub fn new(
        component_id: SemanticId,
        role: LanguageRole,
        prompt: LocalizedCopy,
        catalog_snapshot_id: CatalogSnapshotId,
        confirm_action: ScreenAction,
    ) -> Result<Self, ScreenDocumentAssemblyError> {
        confirm_action.require_type(ScreenActionType::ConfirmRole)?;
        Ok(Self {
            component_id,
            role,
            prompt,
            catalog_snapshot_id,
            confirm_action,
        })
    }

    #[must_use]
    pub fn component_id(&self) -> &SemanticId {
        &self.component_id
    }

    #[must_use]
    pub const fn role(&self) -> LanguageRole {
        self.role
    }

    #[must_use]
    pub fn prompt(&self) -> &LocalizedCopy {
        &self.prompt
    }

    #[must_use]
    pub fn catalog_snapshot_id(&self) -> &CatalogSnapshotId {
        &self.catalog_snapshot_id
    }

    #[must_use]
    pub fn confirm_action(&self) -> &ScreenAction {
        &self.confirm_action
    }

    fn assert_allowlisted(
        &self,
        allowlists: &ScreenAllowlists,
    ) -> Result<(), ScreenDocumentAssemblyError> {
        allowlists.require(
            ScreenComponentType::LanguageRoleSelector,
            ScreenVariant::Guided,
            &[ScreenActionType::ConfirmRole],
        )
    }
}

/// Native-language selector fallback, independent of `language_role_selector` / `guided`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeLanguageSelectorFallbackComponent {
    component_id: SemanticId,
    prompt: LocalizedCopy,
    catalog_snapshot_id: CatalogSnapshotId,
    confirm_action: ScreenAction,
}

impl NativeLanguageSelectorFallbackComponent {
    pub fn new(
        component_id: SemanticId,
        prompt: LocalizedCopy,
        catalog_snapshot_id: CatalogSnapshotId,
        confirm_action: ScreenAction,
    ) -> Result<Self, ScreenDocumentAssemblyError> {
        confirm_action.require_type(ScreenActionType::ConfirmRole)?;
        Ok(Self {
            component_id,
            prompt,
            catalog_snapshot_id,
            confirm_action,
        })
    }

    #[must_use]
    pub fn component_id(&self) -> &SemanticId {
        &self.component_id
    }

    #[must_use]
    pub fn prompt(&self) -> &LocalizedCopy {
        &self.prompt
    }

    #[must_use]
    pub fn catalog_snapshot_id(&self) -> &CatalogSnapshotId {
        &self.catalog_snapshot_id
    }

    #[must_use]
    pub fn confirm_action(&self) -> &ScreenAction {
        &self.confirm_action
    }

    fn assert_allowlisted(
        &self,
        allowlists: &ScreenAllowlists,
    ) -> Result<(), ScreenDocumentAssemblyError> {
        allowlists.require(
            ScreenComponentType::NativeLanguageSelectorFallback,
            ScreenVariant::Default,
            &[ScreenActionType::ConfirmRole],
        )
    }
}

/// Baseline learning-language fallback (`learning_language_selector_fallback` / `default`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearningLanguageSelectorFallbackComponent {
    component_id: SemanticId,
    prompt: LocalizedCopy,
    catalog_snapshot_id: CatalogSnapshotId,
    confirm_action: ScreenAction,
}

impl LearningLanguageSelectorFallbackComponent {
    pub fn new(
        component_id: SemanticId,
        prompt: LocalizedCopy,
        catalog_snapshot_id: CatalogSnapshotId,
        confirm_action: ScreenAction,
    ) -> Result<Self, ScreenDocumentAssemblyError> {
        confirm_action.require_type(ScreenActionType::ConfirmRole)?;
        Ok(Self {
            component_id,
            prompt,
            catalog_snapshot_id,
            confirm_action,
        })
    }

    #[must_use]
    pub fn component_id(&self) -> &SemanticId {
        &self.component_id
    }

    #[must_use]
    pub fn prompt(&self) -> &LocalizedCopy {
        &self.prompt
    }

    #[must_use]
    pub fn catalog_snapshot_id(&self) -> &CatalogSnapshotId {
        &self.catalog_snapshot_id
    }

    #[must_use]
    pub fn confirm_action(&self) -> &ScreenAction {
        &self.confirm_action
    }

    fn assert_allowlisted(
        &self,
        allowlists: &ScreenAllowlists,
    ) -> Result<(), ScreenDocumentAssemblyError> {
        allowlists.require(
            ScreenComponentType::LearningLanguageSelectorFallback,
            ScreenVariant::Default,
            &[ScreenActionType::ConfirmRole],
        )
    }
}

/// Target-language selector fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetLanguageSelectorFallbackComponent {
    component_id: SemanticId,
    prompt: LocalizedCopy,
    catalog_snapshot_id: CatalogSnapshotId,
    confirm_action: ScreenAction,
}

impl TargetLanguageSelectorFallbackComponent {
    pub fn new(
        component_id: SemanticId,
        prompt: LocalizedCopy,
        catalog_snapshot_id: CatalogSnapshotId,
        confirm_action: ScreenAction,
    ) -> Result<Self, ScreenDocumentAssemblyError> {
        confirm_action.require_type(ScreenActionType::ConfirmRole)?;
        Ok(Self {
            component_id,
            prompt,
            catalog_snapshot_id,
            confirm_action,
        })
    }

    #[must_use]
    pub fn component_id(&self) -> &SemanticId {
        &self.component_id
    }

    #[must_use]
    pub fn prompt(&self) -> &LocalizedCopy {
        &self.prompt
    }

    #[must_use]
    pub fn catalog_snapshot_id(&self) -> &CatalogSnapshotId {
        &self.catalog_snapshot_id
    }

    #[must_use]
    pub fn confirm_action(&self) -> &ScreenAction {
        &self.confirm_action
    }

    fn assert_allowlisted(
        &self,
        allowlists: &ScreenAllowlists,
    ) -> Result<(), ScreenDocumentAssemblyError> {
        allowlists.require(
            ScreenComponentType::TargetLanguageSelectorFallback,
            ScreenVariant::Default,
            &[ScreenActionType::ConfirmRole],
        )
    }
}

/// Compact selector primary. Variant is always `compact`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompactLanguageProfileSelectorComponent {
    component_id: SemanticId,
    heading: LocalizedCopy,
    catalog_snapshot_id: CatalogSnapshotId,
    advance_action: ScreenAction,
}

impl CompactLanguageProfileSelectorComponent {
    pub fn new(
        component_id: SemanticId,
        heading: LocalizedCopy,
        catalog_snapshot_id: CatalogSnapshotId,
        advance_action: ScreenAction,
    ) -> Result<Self, ScreenDocumentAssemblyError> {
        advance_action.require_type(ScreenActionType::Advance)?;
        Ok(Self {
            component_id,
            heading,
            catalog_snapshot_id,
            advance_action,
        })
    }

    #[must_use]
    pub fn component_id(&self) -> &SemanticId {
        &self.component_id
    }

    #[must_use]
    pub fn heading(&self) -> &LocalizedCopy {
        &self.heading
    }

    #[must_use]
    pub fn catalog_snapshot_id(&self) -> &CatalogSnapshotId {
        &self.catalog_snapshot_id
    }

    #[must_use]
    pub fn advance_action(&self) -> &ScreenAction {
        &self.advance_action
    }

    fn assert_allowlisted(
        &self,
        allowlists: &ScreenAllowlists,
    ) -> Result<(), ScreenDocumentAssemblyError> {
        allowlists.require(
            ScreenComponentType::CompactLanguageProfileSelector,
            ScreenVariant::Compact,
            &[ScreenActionType::Advance],
        )
    }
}

/// Compact delivery falls back to the complete known guided role selectors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuidedLanguageProfileSelectionFallbackComponent {
    component_id: SemanticId,
    native_language_selector: NativeLanguageSelectorFallbackComponent,
    learning_language_selector: LearningLanguageSelectorFallbackComponent,
    target_languages_selector: TargetLanguageSelectorFallbackComponent,
}

impl GuidedLanguageProfileSelectionFallbackComponent {
    pub fn new(
        component_id: SemanticId,
        native_language_selector: NativeLanguageSelectorFallbackComponent,
        learning_language_selector: LearningLanguageSelectorFallbackComponent,
        target_languages_selector: TargetLanguageSelectorFallbackComponent,
    ) -> Self {
        Self {
            component_id,
            native_language_selector,
            learning_language_selector,
            target_languages_selector,
        }
    }

    #[must_use]
    pub fn component_id(&self) -> &SemanticId {
        &self.component_id
    }

    #[must_use]
    pub fn native_language_selector(&self) -> &NativeLanguageSelectorFallbackComponent {
        &self.native_language_selector
    }

    #[must_use]
    pub fn learning_language_selector(&self) -> &LearningLanguageSelectorFallbackComponent {
        &self.learning_language_selector
    }

    #[must_use]
    pub fn target_languages_selector(&self) -> &TargetLanguageSelectorFallbackComponent {
        &self.target_languages_selector
    }

    fn assert_allowlisted(
        &self,
        allowlists: &ScreenAllowlists,
    ) -> Result<(), ScreenDocumentAssemblyError> {
        allowlists.require(
            ScreenComponentType::GuidedLanguageProfileSelectionFallback,
            ScreenVariant::Guided,
            &[],
        )?;
        self.native_language_selector
            .assert_allowlisted(allowlists)?;
        self.learning_language_selector
            .assert_allowlisted(allowlists)?;
        self.target_languages_selector
            .assert_allowlisted(allowlists)
    }
}

/// Confirmation primary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageProfileConfirmationComponent {
    component_id: SemanticId,
    heading: LocalizedCopy,
    confirm_action: ScreenAction,
    back_action: ScreenAction,
}

impl LanguageProfileConfirmationComponent {
    pub fn new(
        component_id: SemanticId,
        heading: LocalizedCopy,
        confirm_action: ScreenAction,
        back_action: ScreenAction,
    ) -> Result<Self, ScreenDocumentAssemblyError> {
        confirm_action.require_type(ScreenActionType::Advance)?;
        back_action.require_type(ScreenActionType::GoBack)?;
        Ok(Self {
            component_id,
            heading,
            confirm_action,
            back_action,
        })
    }

    #[must_use]
    pub fn component_id(&self) -> &SemanticId {
        &self.component_id
    }

    #[must_use]
    pub fn heading(&self) -> &LocalizedCopy {
        &self.heading
    }

    #[must_use]
    pub fn confirm_action(&self) -> &ScreenAction {
        &self.confirm_action
    }

    #[must_use]
    pub fn back_action(&self) -> &ScreenAction {
        &self.back_action
    }

    fn assert_allowlisted(
        &self,
        allowlists: &ScreenAllowlists,
    ) -> Result<(), ScreenDocumentAssemblyError> {
        allowlists.require(
            ScreenComponentType::LanguageProfileConfirmation,
            ScreenVariant::Default,
            &[ScreenActionType::Advance, ScreenActionType::GoBack],
        )
    }
}

/// Profile-summary fallback for confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileSummaryFallbackComponent {
    component_id: SemanticId,
    heading: LocalizedCopy,
    confirm_action: ScreenAction,
    back_action: ScreenAction,
}

impl ProfileSummaryFallbackComponent {
    pub fn new(
        component_id: SemanticId,
        heading: LocalizedCopy,
        confirm_action: ScreenAction,
        back_action: ScreenAction,
    ) -> Result<Self, ScreenDocumentAssemblyError> {
        confirm_action.require_type(ScreenActionType::Advance)?;
        back_action.require_type(ScreenActionType::GoBack)?;
        Ok(Self {
            component_id,
            heading,
            confirm_action,
            back_action,
        })
    }

    #[must_use]
    pub fn component_id(&self) -> &SemanticId {
        &self.component_id
    }

    #[must_use]
    pub fn heading(&self) -> &LocalizedCopy {
        &self.heading
    }

    #[must_use]
    pub fn confirm_action(&self) -> &ScreenAction {
        &self.confirm_action
    }

    #[must_use]
    pub fn back_action(&self) -> &ScreenAction {
        &self.back_action
    }

    fn assert_allowlisted(
        &self,
        allowlists: &ScreenAllowlists,
    ) -> Result<(), ScreenDocumentAssemblyError> {
        allowlists.require(
            ScreenComponentType::ProfileSummaryFallback,
            ScreenVariant::Default,
            &[ScreenActionType::Advance, ScreenActionType::GoBack],
        )
    }
}

/// Submission primary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageProfileSubmissionComponent {
    component_id: SemanticId,
    heading: LocalizedCopy,
    body: LocalizedCopy,
    submit_action: ScreenAction,
    exit_action: ScreenAction,
}

impl LanguageProfileSubmissionComponent {
    pub fn new(
        component_id: SemanticId,
        heading: LocalizedCopy,
        body: LocalizedCopy,
        submit_action: ScreenAction,
        exit_action: ScreenAction,
    ) -> Result<Self, ScreenDocumentAssemblyError> {
        submit_action.require_type(ScreenActionType::SubmitLanguageProfile)?;
        exit_action.require_type(ScreenActionType::ExitOnboarding)?;
        Ok(Self {
            component_id,
            heading,
            body,
            submit_action,
            exit_action,
        })
    }

    #[must_use]
    pub fn component_id(&self) -> &SemanticId {
        &self.component_id
    }

    #[must_use]
    pub fn heading(&self) -> &LocalizedCopy {
        &self.heading
    }

    #[must_use]
    pub fn body(&self) -> &LocalizedCopy {
        &self.body
    }

    #[must_use]
    pub fn submit_action(&self) -> &ScreenAction {
        &self.submit_action
    }

    #[must_use]
    pub fn exit_action(&self) -> &ScreenAction {
        &self.exit_action
    }

    fn assert_allowlisted(
        &self,
        allowlists: &ScreenAllowlists,
    ) -> Result<(), ScreenDocumentAssemblyError> {
        allowlists.require(
            ScreenComponentType::LanguageProfileSubmission,
            ScreenVariant::Default,
            &[
                ScreenActionType::SubmitLanguageProfile,
                ScreenActionType::ExitOnboarding,
            ],
        )
    }
}

/// Submission fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmissionFallbackComponent {
    component_id: SemanticId,
    body: LocalizedCopy,
    submit_action: ScreenAction,
    exit_action: ScreenAction,
}

impl SubmissionFallbackComponent {
    pub fn new(
        component_id: SemanticId,
        body: LocalizedCopy,
        submit_action: ScreenAction,
        exit_action: ScreenAction,
    ) -> Result<Self, ScreenDocumentAssemblyError> {
        submit_action.require_type(ScreenActionType::SubmitLanguageProfile)?;
        exit_action.require_type(ScreenActionType::ExitOnboarding)?;
        Ok(Self {
            component_id,
            body,
            submit_action,
            exit_action,
        })
    }

    #[must_use]
    pub fn component_id(&self) -> &SemanticId {
        &self.component_id
    }

    #[must_use]
    pub fn body(&self) -> &LocalizedCopy {
        &self.body
    }

    #[must_use]
    pub fn submit_action(&self) -> &ScreenAction {
        &self.submit_action
    }

    #[must_use]
    pub fn exit_action(&self) -> &ScreenAction {
        &self.exit_action
    }

    fn assert_allowlisted(
        &self,
        allowlists: &ScreenAllowlists,
    ) -> Result<(), ScreenDocumentAssemblyError> {
        allowlists.require(
            ScreenComponentType::SubmissionFallback,
            ScreenVariant::Default,
            &[
                ScreenActionType::SubmitLanguageProfile,
                ScreenActionType::ExitOnboarding,
            ],
        )
    }
}

/// Closed required-section union. Primary and fallback types are fixed per variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequiredScreenSection {
    RoleExplanation {
        section_id: SemanticId,
        primary: RoleExplanationComponent,
        fallback: TextNoticeFallbackComponent,
    },
    NativeLanguageSelection {
        section_id: SemanticId,
        primary: LanguageRoleSelectorComponent,
        fallback: NativeLanguageSelectorFallbackComponent,
    },
    LearningLanguageSelection {
        section_id: SemanticId,
        primary: LanguageRoleSelectorComponent,
        fallback: LearningLanguageSelectorFallbackComponent,
    },
    TargetLanguagesSelection {
        section_id: SemanticId,
        primary: LanguageRoleSelectorComponent,
        fallback: TargetLanguageSelectorFallbackComponent,
    },
    CompactLanguageProfileSelection {
        section_id: SemanticId,
        primary: CompactLanguageProfileSelectorComponent,
        fallback: Box<GuidedLanguageProfileSelectionFallbackComponent>,
    },
    LanguageProfileConfirmation {
        section_id: SemanticId,
        primary: LanguageProfileConfirmationComponent,
        fallback: ProfileSummaryFallbackComponent,
    },
    LanguageProfileSubmission {
        section_id: SemanticId,
        primary: LanguageProfileSubmissionComponent,
        fallback: SubmissionFallbackComponent,
    },
}

impl RequiredScreenSection {
    fn section_id(&self) -> &SemanticId {
        match self {
            Self::RoleExplanation { section_id, .. }
            | Self::NativeLanguageSelection { section_id, .. }
            | Self::LearningLanguageSelection { section_id, .. }
            | Self::TargetLanguagesSelection { section_id, .. }
            | Self::CompactLanguageProfileSelection { section_id, .. }
            | Self::LanguageProfileConfirmation { section_id, .. }
            | Self::LanguageProfileSubmission { section_id, .. } => section_id,
        }
    }

    fn assert_allowlisted(
        &self,
        allowlists: &ScreenAllowlists,
    ) -> Result<(), ScreenDocumentAssemblyError> {
        match self {
            Self::RoleExplanation {
                primary, fallback, ..
            } => {
                primary.assert_allowlisted(allowlists)?;
                fallback.assert_allowlisted(allowlists)
            }
            Self::NativeLanguageSelection {
                primary, fallback, ..
            } => {
                if primary.role() != LanguageRole::Native {
                    return Err(ScreenDocumentAssemblyError::UnexpectedComponentVariant);
                }
                primary.assert_allowlisted(allowlists)?;
                fallback.assert_allowlisted(allowlists)
            }
            Self::LearningLanguageSelection {
                primary, fallback, ..
            } => {
                if primary.role() != LanguageRole::Learning {
                    return Err(ScreenDocumentAssemblyError::UnexpectedComponentVariant);
                }
                primary.assert_allowlisted(allowlists)?;
                fallback.assert_allowlisted(allowlists)
            }
            Self::TargetLanguagesSelection {
                primary, fallback, ..
            } => {
                if primary.role() != LanguageRole::Target {
                    return Err(ScreenDocumentAssemblyError::UnexpectedComponentVariant);
                }
                primary.assert_allowlisted(allowlists)?;
                fallback.assert_allowlisted(allowlists)
            }
            Self::CompactLanguageProfileSelection {
                primary, fallback, ..
            } => {
                primary.assert_allowlisted(allowlists)?;
                fallback.assert_allowlisted(allowlists)
            }
            Self::LanguageProfileConfirmation {
                primary, fallback, ..
            } => {
                primary.assert_allowlisted(allowlists)?;
                fallback.assert_allowlisted(allowlists)
            }
            Self::LanguageProfileSubmission {
                primary, fallback, ..
            } => {
                primary.assert_allowlisted(allowlists)?;
                fallback.assert_allowlisted(allowlists)
            }
        }
    }
}

/// Catalogue snapshot identity embedded on the issued document (FR-SCR-001).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogSnapshotRef {
    snapshot_id: CatalogSnapshotId,
    version: u32,
}

impl CatalogSnapshotRef {
    pub fn new(
        snapshot_id: CatalogSnapshotId,
        version: u32,
    ) -> Result<Self, ScreenDocumentAssemblyError> {
        if version == 0 {
            return Err(ScreenDocumentAssemblyError::InvalidCatalogVersion);
        }
        Ok(Self {
            snapshot_id,
            version,
        })
    }

    #[must_use]
    pub fn snapshot_id(&self) -> &CatalogSnapshotId {
        &self.snapshot_id
    }

    #[must_use]
    pub const fn version(&self) -> u32 {
        self.version
    }
}

/// Validated inputs for issued ScreenDocument assembly.
pub struct ScreenDocumentAssembly {
    pub document_version: u32,
    pub schema_version: SchemaVersion,
    pub screen_document_id: ScreenDocumentId,
    pub operation_id: OperationId,
    pub onboarding_session_id: OnboardingSessionId,
    pub correlation_id: CorrelationId,
    /// Authoritative server-issued binding. Never taken from a nested profile DTO.
    pub account_binding_id: AccountBindingId,
    pub issued_at: ServerInstant,
    pub expires_at: ServerInstant,
    pub operation_expires_at: ServerInstant,
    pub cache_until: ServerInstant,
    pub locale: LanguageTag,
    pub direction: TextDirection,
    pub allowlists: ScreenAllowlists,
    pub catalog: CatalogSnapshotRef,
    pub current_profile: Option<CurrentProfileBinding>,
    pub experiment_delivery: ExperimentDelivery,
    pub required_sections: Vec<RequiredScreenSection>,
}

/// Issued semantic ScreenDocument. Binding is present; compatibility failures use
/// [`CompatibilityUnavailable`] instead and cannot be converted into this type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenDocument {
    contract_major: u16,
    document_version: u32,
    schema_version: SchemaVersion,
    screen_document_id: ScreenDocumentId,
    operation_id: OperationId,
    onboarding_session_id: OnboardingSessionId,
    correlation_id: CorrelationId,
    account_binding_id: AccountBindingId,
    issued_at: ServerInstant,
    expires_at: ServerInstant,
    operation_expires_at: ServerInstant,
    cache_until: ServerInstant,
    locale: LanguageTag,
    direction: TextDirection,
    allowlists: ScreenAllowlists,
    catalog: CatalogSnapshotRef,
    current_profile: Option<CurrentProfileBinding>,
    experiment_delivery: ExperimentDelivery,
    required_sections: Vec<RequiredScreenSection>,
}

impl ScreenDocument {
    /// Assemble an issued document from allowlisted sections and one authoritative binding.
    ///
    /// Rejects `TS-ScreenDocument-accountBindingId-currentProfile-match` violations
    /// before any caller can serialize a wire payload.
    pub fn assemble(input: ScreenDocumentAssembly) -> Result<Self, ScreenDocumentAssemblyError> {
        reject_binding_mismatch(input.account_binding_id, input.current_profile)?;
        if input.document_version == 0 {
            return Err(ScreenDocumentAssemblyError::InvalidDocumentVersion);
        }
        validate_time_window(
            input.issued_at,
            input.expires_at,
            input.operation_expires_at,
            input.cache_until,
        )?;
        if input.required_sections.is_empty() {
            return Err(ScreenDocumentAssemblyError::MissingRequiredSection);
        }
        if input.required_sections.len() > MAX_REQUIRED_SECTIONS {
            return Err(ScreenDocumentAssemblyError::TooManyRequiredSections);
        }
        reject_duplicate_section_ids(&input.required_sections)?;
        for section in &input.required_sections {
            section.assert_allowlisted(&input.allowlists)?;
        }
        Ok(Self {
            contract_major: CONTRACT_MAJOR,
            document_version: input.document_version,
            schema_version: input.schema_version,
            screen_document_id: input.screen_document_id,
            operation_id: input.operation_id,
            onboarding_session_id: input.onboarding_session_id,
            correlation_id: input.correlation_id,
            account_binding_id: input.account_binding_id,
            issued_at: input.issued_at,
            expires_at: input.expires_at,
            operation_expires_at: input.operation_expires_at,
            cache_until: input.cache_until,
            locale: input.locale,
            direction: input.direction,
            allowlists: input.allowlists,
            catalog: input.catalog,
            current_profile: input.current_profile,
            experiment_delivery: input.experiment_delivery,
            required_sections: input.required_sections,
        })
    }

    #[must_use]
    pub const fn contract_major(&self) -> u16 {
        self.contract_major
    }

    #[must_use]
    pub const fn document_version(&self) -> u32 {
        self.document_version
    }

    #[must_use]
    pub fn schema_version(&self) -> &SchemaVersion {
        &self.schema_version
    }

    #[must_use]
    pub const fn screen_document_id(&self) -> ScreenDocumentId {
        self.screen_document_id
    }

    #[must_use]
    pub const fn operation_id(&self) -> OperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn onboarding_session_id(&self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn correlation_id(&self) -> CorrelationId {
        self.correlation_id
    }

    #[must_use]
    pub const fn account_binding_id(&self) -> AccountBindingId {
        self.account_binding_id
    }

    #[must_use]
    pub const fn issued_at(&self) -> ServerInstant {
        self.issued_at
    }

    #[must_use]
    pub const fn expires_at(&self) -> ServerInstant {
        self.expires_at
    }

    #[must_use]
    pub const fn operation_expires_at(&self) -> ServerInstant {
        self.operation_expires_at
    }

    #[must_use]
    pub const fn cache_until(&self) -> ServerInstant {
        self.cache_until
    }

    #[must_use]
    pub fn locale(&self) -> &LanguageTag {
        &self.locale
    }

    #[must_use]
    pub const fn direction(&self) -> TextDirection {
        self.direction
    }

    #[must_use]
    pub fn allowlists(&self) -> &ScreenAllowlists {
        &self.allowlists
    }

    #[must_use]
    pub fn catalog(&self) -> &CatalogSnapshotRef {
        &self.catalog
    }

    #[must_use]
    pub const fn current_profile(&self) -> Option<CurrentProfileBinding> {
        self.current_profile
    }

    #[must_use]
    pub const fn experiment_delivery(&self) -> ExperimentDelivery {
        self.experiment_delivery
    }

    #[must_use]
    pub fn required_sections(&self) -> &[RequiredScreenSection] {
        &self.required_sections
    }

    /// Length-prefixed encoding of every response-affecting logical field.
    ///
    /// Composition persists a digest of this encoding so an exact retry can return
    /// the stored logical document or fail closed. This is not a wire format.
    #[must_use]
    pub fn canonical_logical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        append_u16(&mut out, self.contract_major);
        append_u32(&mut out, self.document_version);
        append_str(&mut out, self.schema_version.as_str());
        out.extend_from_slice(&self.screen_document_id.as_bytes());
        out.extend_from_slice(&self.operation_id.as_bytes());
        out.extend_from_slice(&self.onboarding_session_id.as_bytes());
        out.extend_from_slice(&self.correlation_id.as_bytes());
        out.extend_from_slice(self.account_binding_id.as_uuid_bytes());
        append_i64(&mut out, self.issued_at.as_unix_micros());
        append_i64(&mut out, self.expires_at.as_unix_micros());
        append_i64(&mut out, self.operation_expires_at.as_unix_micros());
        append_i64(&mut out, self.cache_until.as_unix_micros());
        append_str(&mut out, self.locale.as_str());
        append_str(&mut out, self.direction.as_str());
        append_allowlists(&mut out, &self.allowlists);
        append_str(&mut out, self.catalog.snapshot_id.as_str());
        append_u32(&mut out, self.catalog.version);
        match self.current_profile {
            None => out.push(0),
            Some(binding) => {
                out.push(1);
                let account_binding_id = binding.account_binding_id();
                out.extend_from_slice(account_binding_id.as_uuid_bytes());
            }
        }
        append_experiment_delivery(&mut out, self.experiment_delivery);
        append_u32(
            &mut out,
            u32::try_from(self.required_sections.len()).expect("required section count fits u32"),
        );
        for section in &self.required_sections {
            append_required_section(&mut out, section);
        }
        out
    }
}

/// Compatibility failure identifiers. Binding is intentionally absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompatibilityUnavailable {
    screen_document_id: ScreenDocumentId,
    onboarding_session_id: OnboardingSessionId,
    correlation_id: CorrelationId,
}

impl CompatibilityUnavailable {
    /// Record a capability-negotiation failure. No binding is accepted or generated.
    #[must_use]
    pub const fn record(
        screen_document_id: ScreenDocumentId,
        onboarding_session_id: OnboardingSessionId,
        correlation_id: CorrelationId,
    ) -> Self {
        Self {
            screen_document_id,
            onboarding_session_id,
            correlation_id,
        }
    }

    #[must_use]
    pub const fn screen_document_id(self) -> ScreenDocumentId {
        self.screen_document_id
    }

    #[must_use]
    pub const fn onboarding_session_id(self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn correlation_id(self) -> CorrelationId {
        self.correlation_id
    }
}

fn reject_binding_mismatch(
    authoritative: AccountBindingId,
    current_profile: Option<CurrentProfileBinding>,
) -> Result<(), ScreenDocumentAssemblyError> {
    let Some(profile) = current_profile else {
        return Ok(());
    };
    if profile.account_binding_id() == authoritative {
        Ok(())
    } else {
        Err(ScreenDocumentAssemblyError::AccountBindingMismatch)
    }
}

fn validate_time_window(
    issued_at: ServerInstant,
    expires_at: ServerInstant,
    operation_expires_at: ServerInstant,
    cache_until: ServerInstant,
) -> Result<(), ScreenDocumentAssemblyError> {
    let issued = issued_at.as_unix_micros();
    let expires = expires_at.as_unix_micros();
    let operation_expires = operation_expires_at.as_unix_micros();
    let cache = cache_until.as_unix_micros();
    if expires <= issued || cache < issued || cache > expires {
        return Err(ScreenDocumentAssemblyError::InvalidTimeWindow);
    }
    let Some(cache_limit) = issued.checked_add(SCREEN_CACHE_LIFETIME_MICROS) else {
        return Err(ScreenDocumentAssemblyError::InvalidTimeWindow);
    };
    if cache > cache_limit {
        return Err(ScreenDocumentAssemblyError::InvalidTimeWindow);
    }
    let Some(required_operation_expires) = issued.checked_add(OPERATION_LIFETIME_MICROS) else {
        return Err(ScreenDocumentAssemblyError::InvalidTimeWindow);
    };
    if operation_expires != required_operation_expires {
        return Err(ScreenDocumentAssemblyError::InvalidTimeWindow);
    }
    Ok(())
}

fn reject_duplicate_section_ids(
    sections: &[RequiredScreenSection],
) -> Result<(), ScreenDocumentAssemblyError> {
    let mut seen = BTreeSet::new();
    for section in sections {
        if !seen.insert(section.section_id().as_str()) {
            return Err(ScreenDocumentAssemblyError::DuplicateSectionId);
        }
    }
    Ok(())
}

fn has_duplicates<T: Ord>(items: &[T]) -> bool {
    let mut seen = BTreeSet::new();
    items.iter().any(|item| !seen.insert(item))
}

fn append_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn append_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn append_i64(out: &mut Vec<u8>, value: i64) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn append_str(out: &mut Vec<u8>, value: &str) {
    append_u32(
        out,
        u32::try_from(value.len()).expect("canonical string length fits u32"),
    );
    out.extend_from_slice(value.as_bytes());
}

fn append_copy(out: &mut Vec<u8>, copy: &LocalizedCopy) {
    append_str(out, copy.message_id());
    append_str(out, copy.fallback_text());
}

fn append_action(out: &mut Vec<u8>, action: &ScreenAction) {
    append_str(out, action.action_id().as_str());
    append_str(out, action.action_type().as_str());
    append_copy(out, action.label());
    append_str(out, action_emphasis_token(action.emphasis()));
}

fn action_emphasis_token(emphasis: ActionEmphasis) -> &'static str {
    match emphasis {
        ActionEmphasis::Primary => "primary",
        ActionEmphasis::Secondary => "secondary",
        ActionEmphasis::Quiet => "quiet",
    }
}

fn language_role_token(role: LanguageRole) -> &'static str {
    match role {
        LanguageRole::Native => "native",
        LanguageRole::Learning => "learning",
        LanguageRole::Target => "target",
    }
}

fn append_allowlists(out: &mut Vec<u8>, allowlists: &ScreenAllowlists) {
    append_u32(out, allowlists.version());
    append_u32(
        out,
        u32::try_from(allowlists.components().len()).expect("allowlist component count fits u32"),
    );
    for component in allowlists.components() {
        append_str(out, component.as_str());
    }
    append_u32(
        out,
        u32::try_from(allowlists.variants().len()).expect("allowlist variant count fits u32"),
    );
    for variant in allowlists.variants() {
        append_str(out, variant.as_str());
    }
    append_u32(
        out,
        u32::try_from(allowlists.actions().len()).expect("allowlist action count fits u32"),
    );
    for action in allowlists.actions() {
        append_str(out, action.as_str());
    }
}

fn append_experiment_delivery(out: &mut Vec<u8>, delivery: ExperimentDelivery) {
    match delivery {
        ExperimentDelivery::GuidedWithoutAssignment { reason } => {
            append_str(out, "guided_without_assignment");
            append_str(out, guided_without_assignment_reason_token(reason));
        }
        ExperimentDelivery::Assigned {
            assignment_id,
            variant,
            assigned_at,
        } => {
            append_str(out, "assigned");
            append_str(out, ASSIGNED_LAYOUT_EXPERIMENT_ID);
            append_i64(out, i64::from(ASSIGNED_LAYOUT_EXPERIMENT_VERSION));
            out.extend_from_slice(&assignment_id.as_bytes());
            append_str(out, variant.as_str());
            append_i64(out, assigned_at.as_unix_micros());
        }
    }
}

fn guided_without_assignment_reason_token(reason: GuidedWithoutAssignmentReason) -> &'static str {
    match reason {
        GuidedWithoutAssignmentReason::NotEligible => "not_eligible",
        GuidedWithoutAssignmentReason::EligibilityUnknown => "eligibility_unknown",
        GuidedWithoutAssignmentReason::EligibilityUnavailable => "eligibility_unavailable",
        GuidedWithoutAssignmentReason::ClientIncompatible => "client_incompatible",
        GuidedWithoutAssignmentReason::ExistingProfile => "existing_profile",
        GuidedWithoutAssignmentReason::ExcludedByPolicy => "excluded_by_policy",
        GuidedWithoutAssignmentReason::ExperimentInactive => "experiment_inactive",
    }
}

fn append_role_explanation(out: &mut Vec<u8>, component: &RoleExplanationComponent) {
    append_str(out, component.component_id.as_str());
    append_copy(out, &component.heading);
    append_copy(out, &component.body);
    append_action(out, &component.advance_action);
}

fn append_text_notice(out: &mut Vec<u8>, component: &TextNoticeFallbackComponent) {
    append_str(out, component.component_id.as_str());
    append_copy(out, &component.heading);
    append_copy(out, &component.body);
    append_action(out, &component.advance_action);
}

fn append_role_selector(out: &mut Vec<u8>, component: &LanguageRoleSelectorComponent) {
    append_str(out, component.component_id.as_str());
    append_str(out, language_role_token(component.role));
    append_copy(out, &component.prompt);
    append_str(out, component.catalog_snapshot_id.as_str());
    append_action(out, &component.confirm_action);
}

fn append_native_fallback(out: &mut Vec<u8>, component: &NativeLanguageSelectorFallbackComponent) {
    append_str(out, component.component_id.as_str());
    append_copy(out, &component.prompt);
    append_str(out, component.catalog_snapshot_id.as_str());
    append_action(out, &component.confirm_action);
}

fn append_learning_fallback(
    out: &mut Vec<u8>,
    component: &LearningLanguageSelectorFallbackComponent,
) {
    append_str(out, component.component_id.as_str());
    append_copy(out, &component.prompt);
    append_str(out, component.catalog_snapshot_id.as_str());
    append_action(out, &component.confirm_action);
}

fn append_target_fallback(out: &mut Vec<u8>, component: &TargetLanguageSelectorFallbackComponent) {
    append_str(out, component.component_id.as_str());
    append_copy(out, &component.prompt);
    append_str(out, component.catalog_snapshot_id.as_str());
    append_action(out, &component.confirm_action);
}

fn append_compact_selector(out: &mut Vec<u8>, component: &CompactLanguageProfileSelectorComponent) {
    append_str(out, component.component_id.as_str());
    append_copy(out, &component.heading);
    append_str(out, component.catalog_snapshot_id.as_str());
    append_action(out, &component.advance_action);
}

fn append_guided_selection_fallback(
    out: &mut Vec<u8>,
    component: &GuidedLanguageProfileSelectionFallbackComponent,
) {
    append_str(out, component.component_id.as_str());
    append_native_fallback(out, &component.native_language_selector);
    append_learning_fallback(out, &component.learning_language_selector);
    append_target_fallback(out, &component.target_languages_selector);
}

fn append_confirmation(out: &mut Vec<u8>, component: &LanguageProfileConfirmationComponent) {
    append_str(out, component.component_id.as_str());
    append_copy(out, &component.heading);
    append_action(out, &component.confirm_action);
    append_action(out, &component.back_action);
}

fn append_profile_summary(out: &mut Vec<u8>, component: &ProfileSummaryFallbackComponent) {
    append_str(out, component.component_id.as_str());
    append_copy(out, &component.heading);
    append_action(out, &component.confirm_action);
    append_action(out, &component.back_action);
}

fn append_submission(out: &mut Vec<u8>, component: &LanguageProfileSubmissionComponent) {
    append_str(out, component.component_id.as_str());
    append_copy(out, &component.heading);
    append_copy(out, &component.body);
    append_action(out, &component.submit_action);
    append_action(out, &component.exit_action);
}

fn append_submission_fallback(out: &mut Vec<u8>, component: &SubmissionFallbackComponent) {
    append_str(out, component.component_id.as_str());
    append_copy(out, &component.body);
    append_action(out, &component.submit_action);
    append_action(out, &component.exit_action);
}

fn append_required_section(out: &mut Vec<u8>, section: &RequiredScreenSection) {
    match section {
        RequiredScreenSection::RoleExplanation {
            section_id,
            primary,
            fallback,
        } => {
            append_str(out, "role_explanation");
            append_str(out, section_id.as_str());
            append_role_explanation(out, primary);
            append_text_notice(out, fallback);
        }
        RequiredScreenSection::NativeLanguageSelection {
            section_id,
            primary,
            fallback,
        } => {
            append_str(out, "native_language_selection");
            append_str(out, section_id.as_str());
            append_role_selector(out, primary);
            append_native_fallback(out, fallback);
        }
        RequiredScreenSection::LearningLanguageSelection {
            section_id,
            primary,
            fallback,
        } => {
            append_str(out, "learning_language_selection");
            append_str(out, section_id.as_str());
            append_role_selector(out, primary);
            append_learning_fallback(out, fallback);
        }
        RequiredScreenSection::TargetLanguagesSelection {
            section_id,
            primary,
            fallback,
        } => {
            append_str(out, "target_languages_selection");
            append_str(out, section_id.as_str());
            append_role_selector(out, primary);
            append_target_fallback(out, fallback);
        }
        RequiredScreenSection::CompactLanguageProfileSelection {
            section_id,
            primary,
            fallback,
        } => {
            append_str(out, "compact_language_profile_selection");
            append_str(out, section_id.as_str());
            append_compact_selector(out, primary);
            append_guided_selection_fallback(out, fallback);
        }
        RequiredScreenSection::LanguageProfileConfirmation {
            section_id,
            primary,
            fallback,
        } => {
            append_str(out, "language_profile_confirmation");
            append_str(out, section_id.as_str());
            append_confirmation(out, primary);
            append_profile_summary(out, fallback);
        }
        RequiredScreenSection::LanguageProfileSubmission {
            section_id,
            primary,
            fallback,
        } => {
            append_str(out, "language_profile_submission");
            append_str(out, section_id.as_str());
            append_submission(out, primary);
            append_submission_fallback(out, fallback);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn binding(seed: u8) -> AccountBindingId {
        AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(seed)).expect("v4 binding")
    }

    fn semantic(id: &str) -> SemanticId {
        SemanticId::new(id).expect("semantic id")
    }

    fn copy(message: &str, text: &str) -> LocalizedCopy {
        LocalizedCopy::new(message, text).expect("copy")
    }

    fn action(id: &str, action_type: ScreenActionType) -> ScreenAction {
        ScreenAction::new(
            semantic(id),
            action_type,
            copy("action.label", "Go"),
            ActionEmphasis::Primary,
        )
    }

    fn snapshot() -> CatalogSnapshotId {
        CatalogSnapshotId::new("00000000-0000-4000-8000-000000000010").expect("snapshot")
    }

    fn allowlists() -> ScreenAllowlists {
        ScreenAllowlists::try_new(
            1,
            vec![
                ScreenComponentType::RoleExplanation,
                ScreenComponentType::TextNoticeFallback,
                ScreenComponentType::LanguageRoleSelector,
                ScreenComponentType::NativeLanguageSelectorFallback,
                ScreenComponentType::LearningLanguageSelectorFallback,
                ScreenComponentType::TargetLanguageSelectorFallback,
                ScreenComponentType::GuidedLanguageProfileSelectionFallback,
                ScreenComponentType::CompactLanguageProfileSelector,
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
            vec![
                ScreenActionType::Advance,
                ScreenActionType::GoBack,
                ScreenActionType::ConfirmRole,
                ScreenActionType::SubmitLanguageProfile,
                ScreenActionType::ExitOnboarding,
            ],
        )
        .expect("allowlists")
    }

    fn role_section() -> RequiredScreenSection {
        RequiredScreenSection::RoleExplanation {
            section_id: semantic("role_explanation"),
            primary: RoleExplanationComponent::new(
                semantic("role_primary"),
                copy("role.heading", "Roles"),
                copy("role.body", "Choose roles."),
                action("advance_role", ScreenActionType::Advance),
            )
            .expect("primary"),
            fallback: TextNoticeFallbackComponent::new(
                semantic("role_fallback"),
                copy("role.fallback.heading", "Continue"),
                copy("role.fallback.body", "Continue in text."),
                action("advance_fallback", ScreenActionType::Advance),
            )
            .expect("fallback"),
        }
    }

    fn issued_at() -> ServerInstant {
        ServerInstant::from_unix_micros(1_000_000)
    }

    fn assembly(current_profile: Option<CurrentProfileBinding>) -> ScreenDocumentAssembly {
        let issued = issued_at();
        ScreenDocumentAssembly {
            document_version: 1,
            schema_version: SchemaVersion::new("1").expect("schema"),
            screen_document_id: ScreenDocumentId::from_bytes(uuid_bytes(0x04)),
            operation_id: OperationId::from_bytes(uuid_bytes(0x03)),
            onboarding_session_id: OnboardingSessionId::from_bytes(uuid_bytes(0x05)),
            correlation_id: CorrelationId::from_bytes(uuid_bytes(0x01)),
            account_binding_id: binding(0xaa),
            issued_at: issued,
            expires_at: ServerInstant::from_unix_micros(
                issued.as_unix_micros() + SCREEN_CACHE_LIFETIME_MICROS,
            ),
            operation_expires_at: ServerInstant::from_unix_micros(
                issued.as_unix_micros() + OPERATION_LIFETIME_MICROS,
            ),
            cache_until: ServerInstant::from_unix_micros(
                issued.as_unix_micros() + SCREEN_CACHE_LIFETIME_MICROS / 2,
            ),
            locale: LanguageTag::new("en").expect("locale"),
            direction: TextDirection::Ltr,
            allowlists: allowlists(),
            catalog: CatalogSnapshotRef::new(snapshot(), 1).expect("catalog"),
            current_profile,
            experiment_delivery: ExperimentDelivery::GuidedWithoutAssignment {
                reason: GuidedWithoutAssignmentReason::ExperimentInactive,
            },
            required_sections: vec![role_section()],
        }
    }

    #[test]
    fn issued_document_without_current_profile_keeps_authoritative_binding() {
        let document = ScreenDocument::assemble(assembly(None)).expect("issued");
        assert_eq!(document.account_binding_id(), binding(0xaa));
        assert_eq!(document.current_profile(), None);
        assert_eq!(document.contract_major(), CONTRACT_MAJOR);
        assert_ne!(document.expires_at(), document.operation_expires_at());
        assert_eq!(
            document.operation_expires_at().as_unix_micros(),
            document.issued_at().as_unix_micros() + OPERATION_LIFETIME_MICROS
        );
    }

    #[test]
    fn shorter_operation_expiry_is_rejected() {
        let mut input = assembly(None);
        input.operation_expires_at = ServerInstant::from_unix_micros(
            issued_at().as_unix_micros() + OPERATION_LIFETIME_MICROS - 1,
        );
        let error = ScreenDocument::assemble(input).expect_err("shorter operation expiry");
        assert_eq!(error, ScreenDocumentAssemblyError::InvalidTimeWindow);
    }

    #[test]
    fn longer_operation_expiry_is_rejected() {
        let mut input = assembly(None);
        input.operation_expires_at = ServerInstant::from_unix_micros(
            issued_at().as_unix_micros() + OPERATION_LIFETIME_MICROS + 1,
        );
        let error = ScreenDocument::assemble(input).expect_err("longer operation expiry");
        assert_eq!(error, ScreenDocumentAssemblyError::InvalidTimeWindow);
    }

    #[test]
    fn matching_current_profile_binding_is_accepted() {
        let profile = CurrentProfileBinding::new(binding(0xaa));
        let document = ScreenDocument::assemble(assembly(Some(profile))).expect("match");
        assert_eq!(document.account_binding_id(), profile.account_binding_id());
        assert_eq!(
            document.current_profile().map(|p| p.account_binding_id()),
            Some(binding(0xaa))
        );
    }

    #[test]
    fn mismatching_current_profile_binding_is_rejected_without_disclosing_values() {
        let profile = CurrentProfileBinding::new(binding(0xbb));
        let error = ScreenDocument::assemble(assembly(Some(profile))).expect_err("mismatch");
        assert_eq!(error, ScreenDocumentAssemblyError::AccountBindingMismatch);
        let rendered = format!("{error:?}{error}");
        let left = binding(0xaa).to_canonical_uuid_text();
        let right = binding(0xbb).to_canonical_uuid_text();
        assert!(
            !rendered.contains(&left) && !rendered.contains(&right),
            "mismatch failure must not disclose either binding"
        );
    }

    #[test]
    fn mismatch_does_not_copy_nested_profile_binding_onto_the_document() {
        let profile = CurrentProfileBinding::new(binding(0xbb));
        let result = ScreenDocument::assemble(assembly(Some(profile)));
        assert!(result.is_err(), "copy-without-check would succeed");
        assert_ne!(binding(0xaa), binding(0xbb));
    }

    #[test]
    fn compatibility_failure_has_no_binding_and_cannot_invent_one() {
        let failure = CompatibilityUnavailable::record(
            ScreenDocumentId::from_bytes(uuid_bytes(0x04)),
            OnboardingSessionId::from_bytes(uuid_bytes(0x05)),
            CorrelationId::from_bytes(uuid_bytes(0x01)),
        );
        let rendered = format!("{failure:?}");
        assert!(
            !rendered.contains("AccountBindingId"),
            "compatibility Debug must not mention AccountBindingId: {rendered}"
        );
        assert!(
            !rendered.contains(&binding(0xaa).to_canonical_uuid_text()),
            "compatibility Debug must not invent a binding value"
        );
    }

    #[test]
    fn component_absent_from_allowlists_is_rejected() {
        let mut input = assembly(None);
        input.allowlists = ScreenAllowlists::try_new(
            1,
            vec![ScreenComponentType::TextNoticeFallback],
            vec![ScreenVariant::Default, ScreenVariant::Guided],
            vec![ScreenActionType::Advance],
        )
        .expect("narrow allowlists");
        let error = ScreenDocument::assemble(input).expect_err("not allowlisted");
        assert_eq!(error, ScreenDocumentAssemblyError::ComponentNotAllowlisted);
    }

    #[test]
    fn unexpected_action_type_is_rejected_at_component_construction() {
        let error = RoleExplanationComponent::new(
            semantic("role_primary"),
            copy("role.heading", "Roles"),
            copy("role.body", "Choose roles."),
            action("submit", ScreenActionType::SubmitLanguageProfile),
        )
        .expect_err("wrong action");
        assert_eq!(error, ScreenDocumentAssemblyError::UnexpectedActionType);
    }

    #[test]
    fn empty_required_sections_are_rejected() {
        let mut input = assembly(None);
        input.required_sections.clear();
        let error = ScreenDocument::assemble(input).expect_err("empty");
        assert_eq!(error, ScreenDocumentAssemblyError::MissingRequiredSection);
    }

    #[test]
    fn canonical_logical_bytes_cover_catalog_snapshot_id() {
        let baseline = ScreenDocument::assemble(assembly(None)).expect("baseline");
        let mut mutated_input = assembly(None);
        mutated_input.catalog = CatalogSnapshotRef::new(
            CatalogSnapshotId::new("00000000-0000-4000-8000-000000000099").expect("snapshot"),
            1,
        )
        .expect("catalog");
        let mutated = ScreenDocument::assemble(mutated_input).expect("mutated snapshot");
        assert_eq!(baseline.catalog().version(), mutated.catalog().version());
        assert_ne!(
            baseline.catalog().snapshot_id().as_str(),
            mutated.catalog().snapshot_id().as_str()
        );
        assert_ne!(
            baseline.canonical_logical_bytes(),
            mutated.canonical_logical_bytes()
        );
    }

    #[test]
    fn canonical_logical_bytes_cover_required_section_payloads() {
        let baseline = ScreenDocument::assemble(assembly(None)).expect("baseline");
        let mut mutated_input = assembly(None);
        mutated_input.required_sections = vec![RequiredScreenSection::RoleExplanation {
            section_id: semantic("role_explanation"),
            primary: RoleExplanationComponent::new(
                semantic("role_primary"),
                copy("role.heading", "Roles"),
                copy("role.body", "Choose roles."),
                action("advance_role", ScreenActionType::Advance),
            )
            .expect("primary"),
            fallback: TextNoticeFallbackComponent::new(
                semantic("role_fallback"),
                copy("role.fallback.heading", "Continue"),
                copy("role.fallback.body", "Changed fallback body."),
                action("advance_fallback", ScreenActionType::Advance),
            )
            .expect("fallback"),
        }];
        let mutated = ScreenDocument::assemble(mutated_input).expect("mutated copy");
        assert_eq!(
            baseline.catalog().snapshot_id().as_str(),
            mutated.catalog().snapshot_id().as_str()
        );
        assert_ne!(baseline.required_sections(), mutated.required_sections());
        assert_ne!(
            baseline.canonical_logical_bytes(),
            mutated.canonical_logical_bytes()
        );
    }
}
