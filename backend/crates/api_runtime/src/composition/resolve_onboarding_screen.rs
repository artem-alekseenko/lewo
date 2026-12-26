//! ScreenDocument composition with independent feature and experiment evaluation (T154).
//!
//! Wires public application services from `identity_access` (owner identity is the
//! `ProductUserId` returned by [`identity_access::application::ResolveProductUser`]),
//! `language_profile` ([`ReadLanguageProfile`], [`ReadCatalogue`],
//! [`AuthorizeProfileOperation`]), and
//! `onboarding` (create/resume, negotiate, finalize, compatibility failure,
//! feature-configuration, experiment-configuration, sticky assignment, and timing-anchor
//! issuance). Feature enablement is evaluated independently of experiment activation
//! (FR-EXP-001). Assigned delivery obtains or reuses a sticky assignment and issues a
//! timing anchor only for that assigned document. Stopped or protection state forces
//! guided delivery without new assignments (FR-EXP-015), including when activation
//! changes between composition evaluation and assignment persist. Exact retry of an
//! issued document is preserved. Assignment is not exposure (FR-EXP-006).
//!
//! `AccountBindingId` enters an issued document only from the public
//! [`AuthorizeProfileOperation`] result. Compatibility failures never receive a binding.
//! This module does not import another module's `infrastructure` namespace or SQLx row
//! types (ADR-0001, ADR-0007, data-model Semantic delivery).

use std::fmt;
use std::sync::Arc;

use language_profile::application::{
    ActiveLanguageProfile, AuthorizeProfileOperation, AuthorizeProfileOperationCommand,
    AuthorizeProfileOperationError, OnboardingSessionId as ProfileOnboardingSessionId,
    ProfileCorrelationId, ProfileOperationId, ReadCatalogue, ReadCatalogueError,
    ReadLanguageProfile, ReadLanguageProfileError, ScreenDocumentId as ProfileScreenDocumentId,
};
use language_profile::domain::catalogue::ValidatedCatalogue;
use onboarding::application::ports::{
    ExperimentAssignment, ExperimentAssignmentVariant, ExperimentConfigurationRepository,
    ExperimentConfigurationRepositoryError, ExperimentLifecycle, FeatureConfigurationRepository,
    FeatureConfigurationRepositoryError, IssueTimingAnchorCommand, IssuedScreenTimingAnchor,
    OnboardingAuditCorrelationId, OnboardingAuditDocumentId, OnboardingAuditError,
    TimingAnchorIssuer,
};
use onboarding::application::{
    AdultExperimentEligibility, AssignExperiment, AssignExperimentCommand, AssignExperimentError,
    AssignExperimentOutcome, ClientCapabilities, ClientCapabilitiesError, ClientCapabilitiesInput,
    ClientPlatform, CreateOrResumeScreenResolution, CreateOrResumeScreenResolutionCommand,
    CreateOrResumeScreenResolutionError, FinalizeScreenResolution, FinalizeScreenResolutionCommand,
    FinalizeScreenResolutionError, GUIDED_BASELINE_REQUIRED_SECTIONS,
    IssuedDocumentAssignmentBinding, NegotiateScreenDocumentError, NegotiatedRequiredSection,
    NegotiatedScreenDocument, OfferedOptionalSection, OnboardingAuditPolicy,
    OnboardingGuidedFallbackReason, RecordCompatibilityFailure, RecordCompatibilityFailureCommand,
    RecordCompatibilityFailureError, RequiredSectionKind, ScreenOperationId, ScreenResolution,
    ScreenResolutionState, negotiate_screen_document,
};
use onboarding::domain::screen_document::{
    ActionEmphasis, AssignedExperimentVariant, AssignmentId, CatalogSnapshotId, CatalogSnapshotRef,
    CompactLanguageProfileSelectorComponent, CompatibilityUnavailable,
    CorrelationId as DomainCorrelationId, CurrentProfileBinding, ExperimentDelivery,
    GuidedLanguageProfileSelectionFallbackComponent, GuidedWithoutAssignmentReason,
    LanguageProfileConfirmationComponent, LanguageProfileSubmissionComponent, LanguageRole,
    LanguageRoleSelectorComponent, LanguageTag, LearningLanguageSelectorFallbackComponent,
    LocalizedCopy, NativeLanguageSelectorFallbackComponent,
    OnboardingSessionId as DomainOnboardingSessionId, OperationId as DomainOperationId,
    ProfileSummaryFallbackComponent, RequiredScreenSection, RoleExplanationComponent,
    SchemaVersion, ScreenAction, ScreenActionType, ScreenAllowlists, ScreenComponentType,
    ScreenDocument, ScreenDocumentAssembly, ScreenDocumentAssemblyError,
    ScreenDocumentId as DomainScreenDocumentId, ScreenVariant, SemanticId,
    SubmissionFallbackComponent, TargetLanguageSelectorFallbackComponent, TextDirection,
    TextNoticeFallbackComponent,
};
use sha2::{Digest, Sha256};
use shared_kernel::{ProductUserId, ServerInstant};
use thiserror::Error;

/// Capability-rule version stored with guided-baseline resolution attempts.
const GUIDED_BASELINE_CAPABILITY_RULE_VERSION: &str = "guided-baseline-v1";
const GUIDED_BASELINE_DOCUMENT_VERSION: i32 = 1;
const GUIDED_BASELINE_ALLOWLIST_VERSION: u32 = 1;
const SCREEN_CACHE_LIFETIME_MICROS: i64 = 24 * 60 * 60 * 1_000_000;
const OPERATION_LIFETIME_MICROS: i64 = 7 * SCREEN_CACHE_LIFETIME_MICROS;
const CAPABILITIES_DIGEST_DOMAIN: &[u8] = b"lewo-screen-capabilities-digest-v1\0";
const ISSUED_DOCUMENT_DIGEST_DOMAIN: &[u8] = b"lewo-issued-screen-document-digest-v2\0";

/// Owner-authenticated resolve command.
///
/// `product_user_id` is accepted only as the public
/// [`identity_access::application::ResolveProductUser`] result.
/// `AccountBindingId` is deliberately absent: issued documents receive it only from
/// [`AuthorizeProfileOperation`].
#[derive(Clone, PartialEq, Eq)]
pub struct ResolveOnboardingScreenCommand {
    product_user_id: ProductUserId,
    adult_eligibility: AdultExperimentEligibility,
    operation_id: ScreenOperationId,
    capabilities: ClientCapabilitiesInput,
}

impl ResolveOnboardingScreenCommand {
    /// Construct a command after identity resolution. Binding is not accepted here.
    #[must_use]
    pub const fn new(
        product_user_id: ProductUserId,
        adult_eligibility: AdultExperimentEligibility,
        operation_id: ScreenOperationId,
        capabilities: ClientCapabilitiesInput,
    ) -> Self {
        Self {
            product_user_id,
            adult_eligibility,
            operation_id,
            capabilities,
        }
    }

    #[must_use]
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn adult_eligibility(&self) -> AdultExperimentEligibility {
        self.adult_eligibility
    }

    #[must_use]
    pub const fn operation_id(&self) -> ScreenOperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn capabilities(&self) -> &ClientCapabilitiesInput {
        &self.capabilities
    }
}

impl fmt::Debug for ResolveOnboardingScreenCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResolveOnboardingScreenCommand")
            .field("identifiers", &"REDACTED")
            .field("adult_eligibility", &self.adult_eligibility)
            .field("capabilities", &self.capabilities)
            .finish()
    }
}

/// Issued document plus the catalogue/profile projections required for TypeSpec wire.
#[derive(Clone, PartialEq, Eq)]
pub struct IssuedOnboardingScreen {
    document: Box<ScreenDocument>,
    catalogue: ValidatedCatalogue,
    current_profile: Option<ActiveLanguageProfile>,
    timing_anchor: Option<IssuedScreenTimingAnchor>,
}

impl IssuedOnboardingScreen {
    #[must_use]
    pub fn document(&self) -> &ScreenDocument {
        self.document.as_ref()
    }

    #[must_use]
    pub fn catalogue(&self) -> &ValidatedCatalogue {
        &self.catalogue
    }

    #[must_use]
    pub fn current_profile(&self) -> Option<&ActiveLanguageProfile> {
        self.current_profile.as_ref()
    }

    #[must_use]
    pub fn timing_anchor(&self) -> Option<&IssuedScreenTimingAnchor> {
        self.timing_anchor.as_ref()
    }
}

impl fmt::Debug for IssuedOnboardingScreen {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = formatter.debug_struct("IssuedOnboardingScreen");
        debug
            .field("document", &self.document)
            .field("catalogue", &"ValidatedCatalogue(REDACTED)")
            .field(
                "current_profile",
                &self
                    .current_profile
                    .as_ref()
                    .map(|_| "ActiveLanguageProfile(REDACTED)"),
            );
        if self.timing_anchor.is_some() {
            debug.field("anchor", &"IssuedScreenTimingAnchor");
        }
        debug.finish()
    }
}

/// Guided-baseline resolution outcome. Binding is present only on [`Self::Issued`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveOnboardingScreenOutcome {
    Issued(Box<IssuedOnboardingScreen>),
    CompatibilityUnavailable(CompatibilityUnavailable),
}

impl ResolveOnboardingScreenOutcome {
    #[must_use]
    pub fn issued_document(&self) -> Option<&ScreenDocument> {
        match self {
            Self::Issued(issued) => Some(issued.document()),
            Self::CompatibilityUnavailable(_) => None,
        }
    }

    #[must_use]
    pub fn issued(&self) -> Option<&IssuedOnboardingScreen> {
        match self {
            Self::Issued(issued) => Some(issued.as_ref()),
            Self::CompatibilityUnavailable(_) => None,
        }
    }

    #[must_use]
    pub const fn compatibility_unavailable(&self) -> Option<CompatibilityUnavailable> {
        match self {
            Self::Issued(_) => None,
            Self::CompatibilityUnavailable(unavailable) => Some(*unavailable),
        }
    }
}

/// Fail-closed composition errors mapped by the later HTTP adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ResolveOnboardingScreenError {
    #[error("language-profile onboarding feature is disabled")]
    FeatureDisabled,
    #[error("onboarding feature configuration is unavailable")]
    FeatureConfigurationUnavailable,
    #[error("onboarding feature configuration is invalid")]
    FeatureConfigurationInvalid,
    #[error("client capabilities are invalid")]
    InvalidCapabilities,
    #[error("onboarding screen resolution is unavailable")]
    Unavailable,
    #[error("onboarding screen resolution was not found")]
    ResourceNotFound,
    #[error("onboarding screen operation identifier was reused")]
    OperationIdentifierReused,
    #[error("onboarding screen resolution conflicts with stored state")]
    Conflict,
    #[error("language catalogue is unavailable")]
    CatalogueUnavailable,
    #[error("language profile read is unavailable")]
    ProfileUnavailable,
    #[error("profile authorization is unavailable")]
    AuthorizationUnavailable,
    #[error("profile operation identifier was reused")]
    AuthorizationOperationReused,
    #[error("account access is unavailable")]
    AccountAccessUnavailable,
}

/// ScreenDocument composition workflow. Depends only on public application services.
#[derive(Clone)]
pub struct ResolveOnboardingScreen {
    feature_configuration: Arc<dyn FeatureConfigurationRepository>,
    experiment_configuration: Arc<dyn ExperimentConfigurationRepository>,
    create_or_resume: CreateOrResumeScreenResolution,
    finalize: FinalizeScreenResolution,
    record_compatibility_failure: RecordCompatibilityFailure,
    assign_experiment: AssignExperiment,
    timing_anchors: Arc<dyn TimingAnchorIssuer>,
    audit_policy: OnboardingAuditPolicy,
    read_language_profile: ReadLanguageProfile,
    read_catalogue: ReadCatalogue,
    authorize_profile_operation: AuthorizeProfileOperation,
}

impl ResolveOnboardingScreen {
    /// Wire public application services. Callers must not pass infrastructure adapters.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        feature_configuration: Arc<dyn FeatureConfigurationRepository>,
        experiment_configuration: Arc<dyn ExperimentConfigurationRepository>,
        create_or_resume: CreateOrResumeScreenResolution,
        finalize: FinalizeScreenResolution,
        record_compatibility_failure: RecordCompatibilityFailure,
        assign_experiment: AssignExperiment,
        timing_anchors: Arc<dyn TimingAnchorIssuer>,
        audit_policy: OnboardingAuditPolicy,
        read_language_profile: ReadLanguageProfile,
        read_catalogue: ReadCatalogue,
        authorize_profile_operation: AuthorizeProfileOperation,
    ) -> Self {
        Self {
            feature_configuration,
            experiment_configuration,
            create_or_resume,
            finalize,
            record_compatibility_failure,
            assign_experiment,
            timing_anchors,
            audit_policy,
            read_language_profile,
            read_catalogue,
            authorize_profile_operation,
        }
    }

    /// Resolve a ScreenDocument with independent feature and experiment evaluation.
    #[must_use = "screen resolution success or failure must be handled"]
    pub async fn resolve(
        &self,
        command: ResolveOnboardingScreenCommand,
    ) -> Result<ResolveOnboardingScreenOutcome, ResolveOnboardingScreenError> {
        self.require_feature_enabled().await?;
        let capabilities = ClientCapabilities::try_from_input(command.capabilities.clone())
            .map_err(map_capabilities_error)?;
        let digest = capabilities_digest(&command.capabilities);
        let create_command = CreateOrResumeScreenResolutionCommand::new(
            command.product_user_id,
            command.operation_id,
            digest,
            GUIDED_BASELINE_CAPABILITY_RULE_VERSION,
        )
        .map_err(map_create_error)?;
        let resolution = self
            .create_or_resume
            .create_or_resume(create_command)
            .await
            .map_err(map_create_error)?;

        let current_profile = self.read_current_profile(command.product_user_id).await?;
        let delivery = self
            .evaluate_experiment_delivery(&command, &resolution, current_profile.is_some())
            .await?;
        let required_sections = required_sections_for(delivery.assigned_variant());

        match negotiate_screen_document(
            &capabilities,
            required_sections,
            GUIDED_BASELINE_OPTIONAL_SECTIONS,
        ) {
            Ok(plan) => {
                if resolution.resolution_state() == ScreenResolutionState::CompatibilityUnavailable
                {
                    return Err(ResolveOnboardingScreenError::Conflict);
                }
                let locale = screen_locale(&plan, &command.capabilities.supported_locales)?;
                self.issue_document(
                    command.product_user_id,
                    &resolution,
                    &plan,
                    locale,
                    delivery,
                    current_profile,
                )
                .await
            }
            Err(error) => {
                self.record_incompatible(command.product_user_id, &resolution, error)
                    .await
            }
        }
    }

    async fn require_feature_enabled(&self) -> Result<(), ResolveOnboardingScreenError> {
        let configuration = self
            .feature_configuration
            .load_language_profile_onboarding_feature()
            .await
            .map_err(map_feature_error)?
            .ok_or(ResolveOnboardingScreenError::FeatureConfigurationUnavailable)?;
        if configuration.enabled {
            Ok(())
        } else {
            Err(ResolveOnboardingScreenError::FeatureDisabled)
        }
    }

    async fn record_incompatible(
        &self,
        product_user_id: ProductUserId,
        resolution: &ScreenResolution,
        error: NegotiateScreenDocumentError,
    ) -> Result<ResolveOnboardingScreenOutcome, ResolveOnboardingScreenError> {
        let recorded = self
            .record_compatibility_failure
            .record(RecordCompatibilityFailureCommand::new(
                product_user_id,
                resolution.operation_id(),
                resolution.document_id(),
                error.compatibility_failure(),
            ))
            .await
            .map_err(map_compatibility_error)?;
        Ok(ResolveOnboardingScreenOutcome::CompatibilityUnavailable(
            CompatibilityUnavailable::record(
                DomainScreenDocumentId::from_bytes(recorded.document_id().as_bytes()),
                DomainOnboardingSessionId::from_bytes(recorded.onboarding_session_id().as_bytes()),
                DomainCorrelationId::from_bytes(recorded.correlation_id().as_bytes()),
            ),
        ))
    }

    async fn read_current_profile(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<Option<ActiveLanguageProfile>, ResolveOnboardingScreenError> {
        match self.read_language_profile.read(product_user_id).await {
            Ok(profile) => Ok(Some(profile)),
            Err(ReadLanguageProfileError::ResourceNotFound) => Ok(None),
            Err(error) => Err(map_profile_error(error)),
        }
    }

    async fn evaluate_experiment_delivery(
        &self,
        command: &ResolveOnboardingScreenCommand,
        resolution: &ScreenResolution,
        has_existing_profile: bool,
    ) -> Result<PreparedDelivery, ResolveOnboardingScreenError> {
        if has_existing_profile {
            return Ok(PreparedDelivery::Guided {
                reason: GuidedWithoutAssignmentReason::ExistingProfile,
            });
        }
        let configuration = match self
            .experiment_configuration
            .load_language_profile_onboarding_experiment()
            .await
        {
            Ok(Some(configuration)) => configuration,
            Ok(None) => {
                return self
                    .guided_without_assignment(
                        command,
                        resolution,
                        OnboardingGuidedFallbackReason::ExperimentInactive,
                        GuidedWithoutAssignmentReason::ExperimentInactive,
                    )
                    .await;
            }
            Err(ExperimentConfigurationRepositoryError::CorruptStoredState) => {
                return self
                    .guided_without_assignment(
                        command,
                        resolution,
                        OnboardingGuidedFallbackReason::ExcludedByPolicy,
                        GuidedWithoutAssignmentReason::ExcludedByPolicy,
                    )
                    .await;
            }
            Err(ExperimentConfigurationRepositoryError::Unavailable) => {
                return self
                    .guided_without_assignment(
                        command,
                        resolution,
                        OnboardingGuidedFallbackReason::ExperimentInactive,
                        GuidedWithoutAssignmentReason::ExperimentInactive,
                    )
                    .await;
            }
        };
        match configuration.lifecycle {
            ExperimentLifecycle::Active { .. } => {
                self.assign_active_experiment(command, resolution).await
            }
            ExperimentLifecycle::Draft
            | ExperimentLifecycle::Stopped { .. }
            | ExperimentLifecycle::Ended { .. } => {
                self.guided_without_assignment(
                    command,
                    resolution,
                    OnboardingGuidedFallbackReason::ExperimentInactive,
                    GuidedWithoutAssignmentReason::ExperimentInactive,
                )
                .await
            }
        }
    }

    async fn assign_active_experiment(
        &self,
        command: &ResolveOnboardingScreenCommand,
        resolution: &ScreenResolution,
    ) -> Result<PreparedDelivery, ResolveOnboardingScreenError> {
        let outcome = self
            .assign_experiment
            .assign(AssignExperimentCommand::new(
                command.product_user_id,
                command.adult_eligibility,
                Some(OnboardingAuditDocumentId::from_bytes(
                    resolution.document_id().as_bytes(),
                )),
                Some(OnboardingAuditCorrelationId::from_bytes(
                    resolution.correlation_id().as_bytes(),
                )),
            ))
            .await
            .map_err(map_assign_error)?;
        match outcome {
            AssignExperimentOutcome::Assigned(assignment) => {
                Ok(PreparedDelivery::Assigned(assignment))
            }
            AssignExperimentOutcome::GuidedWithoutAssignment { reason } => {
                Ok(PreparedDelivery::Guided {
                    reason: map_guided_reason(reason),
                })
            }
        }
    }

    async fn guided_without_assignment(
        &self,
        command: &ResolveOnboardingScreenCommand,
        resolution: &ScreenResolution,
        audit_reason: OnboardingGuidedFallbackReason,
        delivery_reason: GuidedWithoutAssignmentReason,
    ) -> Result<PreparedDelivery, ResolveOnboardingScreenError> {
        self.audit_policy
            .record_guided_fallback(
                command.product_user_id,
                Some(OnboardingAuditDocumentId::from_bytes(
                    resolution.document_id().as_bytes(),
                )),
                Some(OnboardingAuditCorrelationId::from_bytes(
                    resolution.correlation_id().as_bytes(),
                )),
                audit_reason,
            )
            .await
            .map_err(map_audit_error)?;
        Ok(PreparedDelivery::Guided {
            reason: delivery_reason,
        })
    }

    async fn issue_document(
        &self,
        product_user_id: ProductUserId,
        resolution: &ScreenResolution,
        plan: &NegotiatedScreenDocument,
        locale: LanguageTag,
        delivery: PreparedDelivery,
        current_profile: Option<ActiveLanguageProfile>,
    ) -> Result<ResolveOnboardingScreenOutcome, ResolveOnboardingScreenError> {
        let catalogue = self
            .read_catalogue
            .read()
            .await
            .map_err(map_catalogue_error)?;

        let authorized = self
            .authorize_profile_operation
            .authorize(AuthorizeProfileOperationCommand::new(
                product_user_id,
                ProfileOperationId::from_bytes(resolution.operation_id().as_bytes()),
                ProfileOnboardingSessionId::from_bytes(
                    resolution.onboarding_session_id().as_bytes(),
                ),
                ProfileScreenDocumentId::from_bytes(resolution.document_id().as_bytes()),
                ProfileCorrelationId::from_bytes(resolution.correlation_id().as_bytes()),
            ))
            .await
            .map_err(map_authorize_error)?;
        let account_binding_id = authorized.account_binding_id();
        let (current_profile_binding, wire_profile) = match current_profile {
            Some(profile) if profile.account_binding_id() == account_binding_id => (
                Some(CurrentProfileBinding::new(account_binding_id)),
                Some(profile),
            ),
            Some(_) => return Err(ResolveOnboardingScreenError::AccountAccessUnavailable),
            None => (None, None),
        };

        let snapshot_id = CatalogSnapshotId::new(catalogue.digest().to_hex())
            .map_err(|_| ResolveOnboardingScreenError::Unavailable)?;
        let catalog_version = u32::try_from(catalogue.catalogue_version().get())
            .map_err(|_| ResolveOnboardingScreenError::Unavailable)?;
        let catalog = CatalogSnapshotRef::new(snapshot_id.clone(), catalog_version)
            .map_err(|_| ResolveOnboardingScreenError::Unavailable)?;
        let required_sections = assemble_required_sections(plan, &snapshot_id)?;
        let allowlists = guided_baseline_allowlists()?;
        let (issued_at, expires_at, cache_until) =
            document_time_window(authorized.operation_expires_at())?;
        // Every supported interface locale is written left to right. The direction of
        // catalogue options is a separate field and does not depend on it.
        let direction = TextDirection::Ltr;
        let manifest = required_component_manifest(plan.required_sections());
        let schema_version = SchemaVersion::new(plan.schema_version().as_str())
            .map_err(|_| ResolveOnboardingScreenError::Unavailable)?;
        let document_id = DomainScreenDocumentId::from_bytes(resolution.document_id().as_bytes());
        let session_id =
            DomainOnboardingSessionId::from_bytes(resolution.onboarding_session_id().as_bytes());
        let correlation_id =
            DomainCorrelationId::from_bytes(resolution.correlation_id().as_bytes());

        let mut assignment_binding = None;
        let (experiment_delivery, timing_anchor) = match delivery {
            PreparedDelivery::Guided { reason } => {
                (ExperimentDelivery::GuidedWithoutAssignment { reason }, None)
            }
            PreparedDelivery::Assigned(assignment) => {
                let variant = map_assigned_variant(assignment.variant);
                let issued_anchor = self
                    .timing_anchors
                    .issue(&IssueTimingAnchorCommand::new(
                        document_id,
                        account_binding_id,
                        session_id,
                        correlation_id,
                        assignment.assignment_id,
                        assignment.variant,
                        assignment.experiment_id,
                        assignment.experiment_version,
                        issued_at,
                        expires_at,
                        schema_version.clone(),
                        allowlists.version(),
                    ))
                    .map_err(|_| ResolveOnboardingScreenError::Unavailable)?;
                assignment_binding = Some(
                    IssuedDocumentAssignmentBinding::new(
                        assignment.assignment_id.as_bytes(),
                        assignment.experiment_version.as_i32(),
                        assignment.variant.as_str(),
                        issued_anchor.anchor_id(),
                        issued_anchor.key_id(),
                        issued_anchor.anchored_at(),
                    )
                    .map_err(map_finalize_error)?,
                );
                (
                    ExperimentDelivery::Assigned {
                        assignment_id: AssignmentId::from_bytes(
                            assignment.assignment_id.as_bytes(),
                        ),
                        variant,
                        assigned_at: assignment.assigned_at,
                    },
                    Some(issued_anchor),
                )
            }
        };

        let document = ScreenDocument::assemble(ScreenDocumentAssembly {
            document_version: u32::try_from(GUIDED_BASELINE_DOCUMENT_VERSION)
                .map_err(|_| ResolveOnboardingScreenError::Unavailable)?,
            schema_version,
            screen_document_id: document_id,
            operation_id: DomainOperationId::from_bytes(resolution.operation_id().as_bytes()),
            onboarding_session_id: session_id,
            correlation_id,
            account_binding_id,
            issued_at,
            expires_at,
            operation_expires_at: authorized.operation_expires_at(),
            cache_until,
            locale: locale.clone(),
            direction,
            allowlists,
            catalog,
            current_profile: current_profile_binding,
            experiment_delivery,
            required_sections,
        })
        .map_err(map_assembly_error)?;
        let document_digest = issued_document_digest(&document);

        let mut finalize_command = FinalizeScreenResolutionCommand::new(
            product_user_id,
            resolution.operation_id(),
            resolution.document_id(),
            account_binding_id,
            plan.schema_version().as_str(),
            GUIDED_BASELINE_DOCUMENT_VERSION,
            catalogue.catalogue_version().as_i64(),
            locale.as_str(),
            direction.as_str(),
            manifest.clone(),
            document_digest,
        )
        .map_err(map_finalize_error)?;
        if let Some(binding) = assignment_binding {
            finalize_command = finalize_command.with_assignment_binding(binding);
        }
        let issued = self
            .finalize
            .finalize(finalize_command)
            .await
            .map_err(map_finalize_error)?;
        if issued.account_binding_id() != account_binding_id {
            return Err(ResolveOnboardingScreenError::AccountAccessUnavailable);
        }
        let recovered = issued.issued_document();
        if recovered.schema_version() != plan.schema_version().as_str()
            || recovered.document_version() != GUIDED_BASELINE_DOCUMENT_VERSION
            || recovered.catalogue_version() != catalogue.catalogue_version().as_i64()
            || recovered.presentation_locale() != locale.as_str()
            || recovered.direction() != direction.as_str()
            || recovered.document_digest() != &document_digest
            || !issued_manifest_matches(recovered.required_component_manifest(), &manifest)
        {
            return Err(ResolveOnboardingScreenError::Conflict);
        }
        Ok(ResolveOnboardingScreenOutcome::Issued(Box::new(
            IssuedOnboardingScreen {
                document: Box::new(document),
                catalogue,
                current_profile: wire_profile,
                timing_anchor,
            },
        )))
    }
}

enum PreparedDelivery {
    Guided {
        reason: GuidedWithoutAssignmentReason,
    },
    Assigned(ExperimentAssignment),
}

impl PreparedDelivery {
    fn assigned_variant(&self) -> Option<ExperimentAssignmentVariant> {
        match self {
            Self::Assigned(assignment) => Some(assignment.variant),
            Self::Guided { .. } => None,
        }
    }
}

const GUIDED_BASELINE_OPTIONAL_SECTIONS: &[OfferedOptionalSection] = &[
    OfferedOptionalSection::ProgressIndicator,
    OfferedOptionalSection::ValidationSummary,
];

const COMPACT_EXPERIMENT_REQUIRED_SECTIONS: &[RequiredSectionKind] = &[
    RequiredSectionKind::CompactLanguageProfileSelection,
    RequiredSectionKind::LanguageProfileConfirmation,
    RequiredSectionKind::LanguageProfileSubmission,
];

fn required_sections_for(
    assigned_variant: Option<ExperimentAssignmentVariant>,
) -> &'static [RequiredSectionKind] {
    match assigned_variant {
        Some(ExperimentAssignmentVariant::Compact) => COMPACT_EXPERIMENT_REQUIRED_SECTIONS,
        None | Some(ExperimentAssignmentVariant::Guided) => GUIDED_BASELINE_REQUIRED_SECTIONS,
    }
}

fn map_assigned_variant(variant: ExperimentAssignmentVariant) -> AssignedExperimentVariant {
    match variant {
        ExperimentAssignmentVariant::Guided => AssignedExperimentVariant::Guided,
        ExperimentAssignmentVariant::Compact => AssignedExperimentVariant::Compact,
    }
}

fn map_guided_reason(reason: OnboardingGuidedFallbackReason) -> GuidedWithoutAssignmentReason {
    match reason {
        OnboardingGuidedFallbackReason::NotEligible => GuidedWithoutAssignmentReason::NotEligible,
        OnboardingGuidedFallbackReason::EligibilityUnknown => {
            GuidedWithoutAssignmentReason::EligibilityUnknown
        }
        OnboardingGuidedFallbackReason::EligibilityUnavailable => {
            GuidedWithoutAssignmentReason::EligibilityUnavailable
        }
        OnboardingGuidedFallbackReason::ClientIncompatible => {
            GuidedWithoutAssignmentReason::ClientIncompatible
        }
        OnboardingGuidedFallbackReason::ExistingProfile => {
            GuidedWithoutAssignmentReason::ExistingProfile
        }
        OnboardingGuidedFallbackReason::ExcludedByPolicy => {
            GuidedWithoutAssignmentReason::ExcludedByPolicy
        }
        OnboardingGuidedFallbackReason::ExperimentInactive => {
            GuidedWithoutAssignmentReason::ExperimentInactive
        }
    }
}

fn map_assign_error(_error: AssignExperimentError) -> ResolveOnboardingScreenError {
    ResolveOnboardingScreenError::Unavailable
}

fn map_audit_error(error: OnboardingAuditError) -> ResolveOnboardingScreenError {
    match error {
        OnboardingAuditError::InvalidRecord | OnboardingAuditError::Unavailable => {
            ResolveOnboardingScreenError::Unavailable
        }
    }
}

fn map_feature_error(error: FeatureConfigurationRepositoryError) -> ResolveOnboardingScreenError {
    match error {
        FeatureConfigurationRepositoryError::Unavailable => {
            ResolveOnboardingScreenError::FeatureConfigurationUnavailable
        }
        FeatureConfigurationRepositoryError::CorruptStoredState => {
            ResolveOnboardingScreenError::FeatureConfigurationInvalid
        }
    }
}

fn map_capabilities_error(_error: ClientCapabilitiesError) -> ResolveOnboardingScreenError {
    ResolveOnboardingScreenError::InvalidCapabilities
}

fn map_create_error(error: CreateOrResumeScreenResolutionError) -> ResolveOnboardingScreenError {
    match error {
        CreateOrResumeScreenResolutionError::Unavailable => {
            ResolveOnboardingScreenError::Unavailable
        }
        CreateOrResumeScreenResolutionError::ResourceNotFound => {
            ResolveOnboardingScreenError::ResourceNotFound
        }
        CreateOrResumeScreenResolutionError::OperationIdentifierReused => {
            ResolveOnboardingScreenError::OperationIdentifierReused
        }
        CreateOrResumeScreenResolutionError::InvalidCapabilitiesEvidence => {
            ResolveOnboardingScreenError::InvalidCapabilities
        }
    }
}

fn map_compatibility_error(error: RecordCompatibilityFailureError) -> ResolveOnboardingScreenError {
    match error {
        RecordCompatibilityFailureError::Unavailable => ResolveOnboardingScreenError::Unavailable,
        RecordCompatibilityFailureError::ResourceNotFound => {
            ResolveOnboardingScreenError::ResourceNotFound
        }
        RecordCompatibilityFailureError::Conflict => ResolveOnboardingScreenError::Conflict,
    }
}

fn map_catalogue_error(error: ReadCatalogueError) -> ResolveOnboardingScreenError {
    match error {
        ReadCatalogueError::Unavailable | ReadCatalogueError::CorruptStoredCatalogue => {
            ResolveOnboardingScreenError::CatalogueUnavailable
        }
    }
}

fn map_profile_error(error: ReadLanguageProfileError) -> ResolveOnboardingScreenError {
    match error {
        ReadLanguageProfileError::ResourceNotFound => {
            ResolveOnboardingScreenError::ProfileUnavailable
        }
        ReadLanguageProfileError::Unavailable
        | ReadLanguageProfileError::CatalogueUnavailable
        | ReadLanguageProfileError::CorruptStoredState => {
            ResolveOnboardingScreenError::ProfileUnavailable
        }
    }
}

fn map_authorize_error(error: AuthorizeProfileOperationError) -> ResolveOnboardingScreenError {
    match error {
        AuthorizeProfileOperationError::Unavailable
        | AuthorizeProfileOperationError::AuditPersistenceUnavailable => {
            ResolveOnboardingScreenError::AuthorizationUnavailable
        }
        AuthorizeProfileOperationError::ResourceNotFound => {
            ResolveOnboardingScreenError::ResourceNotFound
        }
        AuthorizeProfileOperationError::OperationIdentifierReused => {
            ResolveOnboardingScreenError::AuthorizationOperationReused
        }
        AuthorizeProfileOperationError::AccountAccessUnavailable => {
            ResolveOnboardingScreenError::AccountAccessUnavailable
        }
    }
}

fn map_finalize_error(error: FinalizeScreenResolutionError) -> ResolveOnboardingScreenError {
    match error {
        FinalizeScreenResolutionError::Unavailable
        | FinalizeScreenResolutionError::InvalidIssuedEvidence => {
            ResolveOnboardingScreenError::Unavailable
        }
        FinalizeScreenResolutionError::ResourceNotFound => {
            ResolveOnboardingScreenError::ResourceNotFound
        }
        FinalizeScreenResolutionError::Conflict => ResolveOnboardingScreenError::Conflict,
    }
}

fn map_assembly_error(_error: ScreenDocumentAssemblyError) -> ResolveOnboardingScreenError {
    ResolveOnboardingScreenError::Unavailable
}

fn capabilities_digest(input: &ClientCapabilitiesInput) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(CAPABILITIES_DIGEST_DOMAIN);
    hasher.update(input.contract_major.to_be_bytes());
    hasher.update([platform_token(input.platform)]);
    write_len_prefixed(&mut hasher, input.application_version.as_bytes());
    write_len_prefixed(&mut hasher, input.requested_presentation_locale.as_bytes());
    hasher.update((input.document_schema_versions.len() as u32).to_be_bytes());
    for version in &input.document_schema_versions {
        write_len_prefixed(&mut hasher, version.as_bytes());
    }
    hasher.update((input.supported_components.len() as u32).to_be_bytes());
    for component in &input.supported_components {
        write_len_prefixed(&mut hasher, component.as_str().as_bytes());
    }
    hasher.update((input.supported_actions.len() as u32).to_be_bytes());
    for action in &input.supported_actions {
        write_len_prefixed(&mut hasher, action.as_str().as_bytes());
    }
    hasher.update((input.supported_variants.len() as u32).to_be_bytes());
    for variant in &input.supported_variants {
        write_len_prefixed(&mut hasher, variant.as_str().as_bytes());
    }
    hasher.update((input.supported_extensions.len() as u32).to_be_bytes());
    for extension in &input.supported_extensions {
        write_len_prefixed(&mut hasher, extension.component_type.as_bytes());
        hasher.update((extension.versions.len() as u32).to_be_bytes());
        for version in &extension.versions {
            hasher.update(version.to_be_bytes());
        }
        hasher.update((extension.variants.len() as u32).to_be_bytes());
        for variant in &extension.variants {
            write_len_prefixed(&mut hasher, variant.as_bytes());
        }
    }
    hasher.update((input.supported_locales.len() as u32).to_be_bytes());
    for locale in &input.supported_locales {
        write_len_prefixed(&mut hasher, locale.as_bytes());
    }
    hasher.finalize().into()
}

fn platform_token(platform: ClientPlatform) -> u8 {
    match platform {
        ClientPlatform::Web => 1,
        ClientPlatform::Android => 2,
        ClientPlatform::Ios => 3,
    }
}

fn write_len_prefixed(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u32).to_be_bytes());
    hasher.update(bytes);
}

fn document_time_window(
    operation_expires_at: ServerInstant,
) -> Result<(ServerInstant, ServerInstant, ServerInstant), ResolveOnboardingScreenError> {
    let issued_micros = operation_expires_at
        .as_unix_micros()
        .checked_sub(OPERATION_LIFETIME_MICROS)
        .ok_or(ResolveOnboardingScreenError::Unavailable)?;
    let cache_micros = issued_micros
        .checked_add(SCREEN_CACHE_LIFETIME_MICROS)
        .ok_or(ResolveOnboardingScreenError::Unavailable)?;
    Ok((
        ServerInstant::from_unix_micros(issued_micros),
        ServerInstant::from_unix_micros(cache_micros),
        ServerInstant::from_unix_micros(cache_micros),
    ))
}

/// Former right-to-left interface languages. They are no longer interface locales.
const RETIRED_INTERFACE_LANGUAGES: &[&str] = &["ar", "he"];
const FALLBACK_INTERFACE_LOCALE: &str = "en";

/// Screen locale for the issued document.
///
/// When the client requests, or negotiation selects, a retired interface language and the
/// client supports `en`, the screen is in `en`, even if the client also lists the retired
/// language. Otherwise the negotiated locale is kept.
fn screen_locale(
    plan: &NegotiatedScreenDocument,
    supported_locales: &[String],
) -> Result<LanguageTag, ResolveOnboardingScreenError> {
    let retired = |tag: &LanguageTag| {
        let language = tag.as_str().split('-').next().unwrap_or_default();
        RETIRED_INTERFACE_LANGUAGES
            .iter()
            .any(|retired| language.eq_ignore_ascii_case(retired))
    };
    let supports_fallback = supported_locales
        .iter()
        .any(|locale| locale.eq_ignore_ascii_case(FALLBACK_INTERFACE_LOCALE));
    if supports_fallback
        && (retired(plan.requested_presentation_locale()) || retired(plan.selected_locale()))
    {
        LanguageTag::new(FALLBACK_INTERFACE_LOCALE)
            .map_err(|_| ResolveOnboardingScreenError::Unavailable)
    } else {
        Ok(plan.selected_locale().clone())
    }
}

fn guided_baseline_allowlists() -> Result<ScreenAllowlists, ResolveOnboardingScreenError> {
    ScreenAllowlists::try_new(
        GUIDED_BASELINE_ALLOWLIST_VERSION,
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
            ScreenComponentType::ProgressIndicator,
            ScreenComponentType::ValidationSummary,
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
    .map_err(|_| ResolveOnboardingScreenError::Unavailable)
}

fn assemble_required_sections(
    plan: &NegotiatedScreenDocument,
    snapshot_id: &CatalogSnapshotId,
) -> Result<Vec<RequiredScreenSection>, ResolveOnboardingScreenError> {
    plan.required_sections()
        .iter()
        .map(|section| assemble_required_section(section, snapshot_id))
        .collect()
}

fn assemble_required_section(
    section: &NegotiatedRequiredSection,
    snapshot_id: &CatalogSnapshotId,
) -> Result<RequiredScreenSection, ResolveOnboardingScreenError> {
    match section.kind() {
        RequiredSectionKind::RoleExplanation => Ok(RequiredScreenSection::RoleExplanation {
            section_id: semantic("role_explanation")?,
            primary: RoleExplanationComponent::new(
                semantic("role_explanation_primary")?,
                copy("onboarding.role_explanation.heading", "Language roles")?,
                copy(
                    "onboarding.role_explanation.body",
                    "Choose native, learning, and target languages.",
                )?,
                action("role_explanation_advance", ScreenActionType::Advance)?,
            )
            .map_err(map_assembly_error)?,
            fallback: TextNoticeFallbackComponent::new(
                semantic("role_explanation_fallback")?,
                copy("onboarding.role_explanation.fallback.heading", "Continue")?,
                copy(
                    "onboarding.role_explanation.fallback.body",
                    "Continue with a text explanation of language roles.",
                )?,
                action(
                    "role_explanation_fallback_advance",
                    ScreenActionType::Advance,
                )?,
            )
            .map_err(map_assembly_error)?,
        }),
        RequiredSectionKind::NativeLanguageSelection => {
            Ok(RequiredScreenSection::NativeLanguageSelection {
                section_id: semantic("native_language_selection")?,
                primary: role_selector("native", LanguageRole::Native, snapshot_id)?,
                fallback: NativeLanguageSelectorFallbackComponent::new(
                    semantic("native_language_fallback")?,
                    copy(
                        "onboarding.native_language.fallback.prompt",
                        "Select your native language.",
                    )?,
                    snapshot_id.clone(),
                    action(
                        "native_language_fallback_confirm",
                        ScreenActionType::ConfirmRole,
                    )?,
                )
                .map_err(map_assembly_error)?,
            })
        }
        RequiredSectionKind::LearningLanguageSelection => {
            Ok(RequiredScreenSection::LearningLanguageSelection {
                section_id: semantic("learning_language_selection")?,
                primary: role_selector("learning", LanguageRole::Learning, snapshot_id)?,
                fallback: LearningLanguageSelectorFallbackComponent::new(
                    semantic("learning_language_fallback")?,
                    copy(
                        "onboarding.learning_language.fallback.prompt",
                        "Select the language you are learning.",
                    )?,
                    snapshot_id.clone(),
                    action(
                        "learning_language_fallback_confirm",
                        ScreenActionType::ConfirmRole,
                    )?,
                )
                .map_err(map_assembly_error)?,
            })
        }
        RequiredSectionKind::TargetLanguagesSelection => {
            Ok(RequiredScreenSection::TargetLanguagesSelection {
                section_id: semantic("target_languages_selection")?,
                primary: role_selector("target", LanguageRole::Target, snapshot_id)?,
                fallback: TargetLanguageSelectorFallbackComponent::new(
                    semantic("target_languages_fallback")?,
                    copy(
                        "onboarding.target_languages.fallback.prompt",
                        "Select up to five target languages.",
                    )?,
                    snapshot_id.clone(),
                    action(
                        "target_languages_fallback_confirm",
                        ScreenActionType::ConfirmRole,
                    )?,
                )
                .map_err(map_assembly_error)?,
            })
        }
        RequiredSectionKind::CompactLanguageProfileSelection => {
            Ok(RequiredScreenSection::CompactLanguageProfileSelection {
                section_id: semantic("compact_language_profile_selection")?,
                primary: CompactLanguageProfileSelectorComponent::new(
                    semantic("compact_language_profile_primary")?,
                    copy(
                        "onboarding.compact_language_profile.heading",
                        "Select your languages",
                    )?,
                    snapshot_id.clone(),
                    action(
                        "compact_language_profile_advance",
                        ScreenActionType::Advance,
                    )?,
                )
                .map_err(map_assembly_error)?,
                fallback: Box::new(GuidedLanguageProfileSelectionFallbackComponent::new(
                    semantic("compact_language_profile_fallback")?,
                    NativeLanguageSelectorFallbackComponent::new(
                        semantic("compact_native_fallback")?,
                        copy(
                            "onboarding.native_language.fallback.prompt",
                            "Select your native language.",
                        )?,
                        snapshot_id.clone(),
                        action("compact_native_confirm", ScreenActionType::ConfirmRole)?,
                    )
                    .map_err(map_assembly_error)?,
                    LearningLanguageSelectorFallbackComponent::new(
                        semantic("compact_learning_fallback")?,
                        copy(
                            "onboarding.learning_language.fallback.prompt",
                            "Select the language you are learning.",
                        )?,
                        snapshot_id.clone(),
                        action("compact_learning_confirm", ScreenActionType::ConfirmRole)?,
                    )
                    .map_err(map_assembly_error)?,
                    TargetLanguageSelectorFallbackComponent::new(
                        semantic("compact_target_fallback")?,
                        copy(
                            "onboarding.target_languages.fallback.prompt",
                            "Select up to five target languages.",
                        )?,
                        snapshot_id.clone(),
                        action("compact_target_confirm", ScreenActionType::ConfirmRole)?,
                    )
                    .map_err(map_assembly_error)?,
                )),
            })
        }
        RequiredSectionKind::LanguageProfileConfirmation => {
            Ok(RequiredScreenSection::LanguageProfileConfirmation {
                section_id: semantic("language_profile_confirmation")?,
                primary: LanguageProfileConfirmationComponent::new(
                    semantic("language_profile_confirmation_primary")?,
                    copy(
                        "onboarding.language_profile_confirmation.heading",
                        "Confirm your language profile",
                    )?,
                    action(
                        "language_profile_confirmation_advance",
                        ScreenActionType::Advance,
                    )?,
                    action(
                        "language_profile_confirmation_back",
                        ScreenActionType::GoBack,
                    )?,
                )
                .map_err(map_assembly_error)?,
                fallback: ProfileSummaryFallbackComponent::new(
                    semantic("language_profile_confirmation_fallback")?,
                    copy(
                        "onboarding.language_profile_confirmation.fallback.heading",
                        "Review your language profile",
                    )?,
                    action(
                        "language_profile_confirmation_fallback_advance",
                        ScreenActionType::Advance,
                    )?,
                    action(
                        "language_profile_confirmation_fallback_back",
                        ScreenActionType::GoBack,
                    )?,
                )
                .map_err(map_assembly_error)?,
            })
        }
        RequiredSectionKind::LanguageProfileSubmission => {
            Ok(RequiredScreenSection::LanguageProfileSubmission {
                section_id: semantic("language_profile_submission")?,
                primary: LanguageProfileSubmissionComponent::new(
                    semantic("language_profile_submission_primary")?,
                    copy(
                        "onboarding.language_profile_submission.heading",
                        "Save your language profile",
                    )?,
                    copy(
                        "onboarding.language_profile_submission.body",
                        "Submit these language roles to continue.",
                    )?,
                    action(
                        "language_profile_submission_submit",
                        ScreenActionType::SubmitLanguageProfile,
                    )?,
                    action(
                        "language_profile_submission_exit",
                        ScreenActionType::ExitOnboarding,
                    )?,
                )
                .map_err(map_assembly_error)?,
                fallback: SubmissionFallbackComponent::new(
                    semantic("language_profile_submission_fallback")?,
                    copy(
                        "onboarding.language_profile_submission.fallback.body",
                        "Save your language profile or exit onboarding.",
                    )?,
                    action(
                        "language_profile_submission_fallback_submit",
                        ScreenActionType::SubmitLanguageProfile,
                    )?,
                    action(
                        "language_profile_submission_fallback_exit",
                        ScreenActionType::ExitOnboarding,
                    )?,
                )
                .map_err(map_assembly_error)?,
            })
        }
    }
}

fn role_selector(
    role_token: &str,
    role: LanguageRole,
    snapshot_id: &CatalogSnapshotId,
) -> Result<LanguageRoleSelectorComponent, ResolveOnboardingScreenError> {
    LanguageRoleSelectorComponent::new(
        semantic(&format!("{role_token}_language_primary"))?,
        role,
        copy(
            &format!("onboarding.{role_token}_language.prompt"),
            &format!("Select your {role_token} language."),
        )?,
        snapshot_id.clone(),
        action(
            &format!("{role_token}_language_confirm"),
            ScreenActionType::ConfirmRole,
        )?,
    )
    .map_err(map_assembly_error)
}

fn semantic(id: &str) -> Result<SemanticId, ResolveOnboardingScreenError> {
    SemanticId::new(id).map_err(|_| ResolveOnboardingScreenError::Unavailable)
}

fn copy(message_id: &str, fallback: &str) -> Result<LocalizedCopy, ResolveOnboardingScreenError> {
    LocalizedCopy::new(message_id, fallback).map_err(|_| ResolveOnboardingScreenError::Unavailable)
}

fn action(
    id: &str,
    action_type: ScreenActionType,
) -> Result<ScreenAction, ResolveOnboardingScreenError> {
    Ok(ScreenAction::new(
        semantic(id)?,
        action_type,
        copy(&format!("{id}.label"), action_label(action_type))?,
        action_emphasis(action_type),
    ))
}

fn action_label(action_type: ScreenActionType) -> &'static str {
    match action_type {
        ScreenActionType::Advance => "Continue",
        ScreenActionType::GoBack => "Back",
        ScreenActionType::ConfirmRole => "Confirm",
        ScreenActionType::SubmitLanguageProfile => "Save language profile",
        ScreenActionType::ExitOnboarding => "Exit",
    }
}

fn action_emphasis(action_type: ScreenActionType) -> ActionEmphasis {
    match action_type {
        ScreenActionType::Advance
        | ScreenActionType::ConfirmRole
        | ScreenActionType::SubmitLanguageProfile => ActionEmphasis::Primary,
        ScreenActionType::GoBack => ActionEmphasis::Secondary,
        ScreenActionType::ExitOnboarding => ActionEmphasis::Quiet,
    }
}

fn required_component_manifest(sections: &[NegotiatedRequiredSection]) -> String {
    let mut manifest = String::from("[");
    for (index, section) in sections.iter().enumerate() {
        if index > 0 {
            manifest.push(',');
        }
        manifest.push_str("{\"kind\":\"");
        manifest.push_str(section_kind_token(section.kind()));
        manifest.push_str("\",\"primary\":\"");
        manifest.push_str(section.primary().component().as_str());
        manifest.push_str("\",\"fallback\":\"");
        manifest.push_str(section.fallback().component().as_str());
        manifest.push_str("\"}");
    }
    manifest.push(']');
    manifest
}

fn section_kind_token(kind: RequiredSectionKind) -> &'static str {
    match kind {
        RequiredSectionKind::RoleExplanation => "role_explanation",
        RequiredSectionKind::NativeLanguageSelection => "native_language_selection",
        RequiredSectionKind::LearningLanguageSelection => "learning_language_selection",
        RequiredSectionKind::TargetLanguagesSelection => "target_languages_selection",
        RequiredSectionKind::CompactLanguageProfileSelection => {
            "compact_language_profile_selection"
        }
        RequiredSectionKind::LanguageProfileConfirmation => "language_profile_confirmation",
        RequiredSectionKind::LanguageProfileSubmission => "language_profile_submission",
    }
}

fn issued_manifest_matches(stored: &str, assembled: &str) -> bool {
    if stored == assembled {
        return true;
    }
    match (
        serde_json::from_str::<serde_json::Value>(stored),
        serde_json::from_str::<serde_json::Value>(assembled),
    ) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn issued_document_digest(document: &ScreenDocument) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(ISSUED_DOCUMENT_DIGEST_DOMAIN);
    hasher.update(document.canonical_logical_bytes());
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use language_profile::application::ports::catalogue_repository::{
        CataloguePublicationResult, CatalogueRepository, CatalogueRepositoryError,
    };
    use language_profile::application::ports::profile_audit::{
        AppendProfileAuditRecord, ProfileAudit, ProfileAuditAppended, ProfileAuditError,
    };
    use language_profile::application::{
        LanguageProfileReadRepository, LanguageProfileReadRepositoryError, LanguageSetId,
        PersistedProfileOperationAuthorization, ProfileAuditPolicy, ProfileHeadBinding,
        ProfileHeadRepository, ProfileHeadRepositoryError, ProfileOperationAuthorizationRepository,
        ProfileOperationAuthorizationRepositoryError, ProfileOperationAuthorizationStatus,
        StoredActiveLanguageProfile, StoredImmutableLanguageSet,
    };
    use language_profile::domain::catalogue::{
        CatalogueInput, CatalogueVersion, LanguageOptionId, LanguageOptionInput, RoleSupport,
        ValidatedCatalogue,
    };
    use language_profile::domain::language_set::LanguageSetVersion;
    use onboarding::application::OnboardingAuditPolicy;
    use onboarding::application::create_or_resume_screen_resolution::{
        NewDraftScreenResolution, OnboardingSessionId, ScreenCorrelationId, ScreenDocumentId,
        ScreenResolutionRepository, ScreenResolutionRepositoryError, StoredIssuedDocument,
        StoredScreenResolution,
    };
    use onboarding::application::finalize_screen_resolution::{
        FinalizeScreenResolutionRepository, IssuedScreenResolutionFinalization,
    };
    use onboarding::application::ports::assignment_repository::{
        EligibilityPolicyVersion, ExperimentAssignment, ExperimentAssignmentBucket,
        ExperimentAssignmentId, ExperimentAssignmentRepository,
        ExperimentAssignmentRepositoryError, PersistExperimentAssignment,
        PersistExperimentAssignmentOutcome,
    };
    use onboarding::application::ports::experiment_configuration_repository::{
        AssignmentRuleVersion, ExperimentConfiguration, ExperimentOutcomeWindow,
        ExperimentReviewWindow, ExperimentStopReason, ExperimentVariantWeights,
        LanguageProfileOnboardingExperimentId, LanguageProfileOnboardingExperimentVersion,
        OUTCOME_WINDOW, REVIEW_WINDOW,
    };
    use onboarding::application::ports::onboarding_audit::{
        AppendOnboardingAuditRecord, OnboardingAudit, OnboardingAuditAppended, OnboardingAuditError,
    };
    use onboarding::application::ports::{
        FeatureConfiguration, FeatureConfigurationVersion, FeatureDefaultBehavior,
        IssueTimingAnchorCommand, IssueTimingAnchorError, IssuedScreenTimingAnchor,
        LanguageProfileOnboardingFeatureKey, TimingAnchorIssuer,
    };
    use onboarding::application::record_compatibility_failure::{
        CompatibilityUnavailableFinalization, RecordCompatibilityFailureRepository,
    };
    use onboarding::domain::screen_document::CONTRACT_MAJOR;
    use shared_kernel::AccountBindingId;

    const NOW_MICROS: i64 = 1_700_000_000_000_000;
    const NATIVE_ID: &str = "10000000-0000-4000-8000-000000000001";
    const LEARNING_ID: &str = "20000000-0000-4000-8000-000000000002";
    const TARGET_ID: &str = "30000000-0000-4000-8000-000000000003";

    struct MemoryResolutions {
        rows: Mutex<HashMap<[u8; 16], StoredScreenResolution>>,
        create_calls: Mutex<u32>,
        finalize_calls: Mutex<u32>,
        record_calls: Mutex<u32>,
        shared_audit: Mutex<Option<Arc<RecordingOnboardingAudit>>>,
    }

    impl MemoryResolutions {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                rows: Mutex::new(HashMap::new()),
                create_calls: Mutex::new(0),
                finalize_calls: Mutex::new(0),
                record_calls: Mutex::new(0),
                shared_audit: Mutex::new(None),
            })
        }
    }

    #[async_trait]
    impl ScreenResolutionRepository for MemoryResolutions {
        async fn load_by_operation_id(
            &self,
            operation_id: ScreenOperationId,
        ) -> Result<Option<StoredScreenResolution>, ScreenResolutionRepositoryError> {
            Ok(self
                .rows
                .lock()
                .expect("rows")
                .get(&operation_id.as_bytes())
                .cloned())
        }

        async fn create_draft(
            &self,
            draft: &NewDraftScreenResolution,
        ) -> Result<StoredScreenResolution, ScreenResolutionRepositoryError> {
            *self.create_calls.lock().expect("create calls") += 1;
            let mut rows = self.rows.lock().expect("rows");
            if rows.contains_key(&draft.operation_id().as_bytes()) {
                return Err(ScreenResolutionRepositoryError::Conflict);
            }
            let stored = StoredScreenResolution::new(
                ScreenDocumentId::from_bytes(uuid_bytes(0x41)),
                OnboardingSessionId::from_bytes(uuid_bytes(0x31)),
                draft.product_user_id(),
                draft.operation_id(),
                ScreenCorrelationId::from_bytes(uuid_bytes(0x51)),
                *draft.capabilities_digest(),
                draft.capability_rule_version().clone(),
                ScreenResolutionState::Draft,
                None,
            );
            rows.insert(draft.operation_id().as_bytes(), stored.clone());
            Ok(stored)
        }
    }

    #[async_trait]
    impl FinalizeScreenResolutionRepository for MemoryResolutions {
        async fn finalize_issued(
            &self,
            issued: &IssuedScreenResolutionFinalization,
        ) -> Result<StoredScreenResolution, ScreenResolutionRepositoryError> {
            *self.finalize_calls.lock().expect("finalize calls") += 1;
            let mut rows = self.rows.lock().expect("rows");
            let Some((operation_bytes, stored)) = rows
                .iter()
                .find(|(_, stored)| stored.document_id() == issued.document_id())
                .map(|(key, stored)| (*key, stored.clone()))
            else {
                return Err(ScreenResolutionRepositoryError::Conflict);
            };
            if stored.resolution_state() != ScreenResolutionState::Draft
                || stored.account_binding_id().is_some()
            {
                return Err(ScreenResolutionRepositoryError::Conflict);
            }
            let updated = StoredScreenResolution::new(
                stored.document_id(),
                stored.onboarding_session_id(),
                stored.product_user_id(),
                stored.operation_id(),
                stored.correlation_id(),
                *stored.capabilities_digest(),
                stored.capability_rule_version().clone(),
                ScreenResolutionState::Issued,
                Some(issued.account_binding_id()),
            )
            .with_issued_document(
                StoredIssuedDocument::try_new(
                    issued.schema_version(),
                    issued.document_version(),
                    issued.catalogue_version(),
                    issued.presentation_locale(),
                    issued.direction(),
                    issued.required_component_manifest(),
                    *issued.document_digest(),
                )
                .expect("issued evidence"),
            )
            .expect("issued row");
            rows.insert(operation_bytes, updated.clone());
            Ok(updated)
        }
    }

    #[async_trait]
    impl RecordCompatibilityFailureRepository for MemoryResolutions {
        async fn record_compatibility_unavailable(
            &self,
            failure: &CompatibilityUnavailableFinalization,
            audit: AppendOnboardingAuditRecord,
        ) -> Result<StoredScreenResolution, ScreenResolutionRepositoryError> {
            *self.record_calls.lock().expect("record calls") += 1;
            let mut rows = self.rows.lock().expect("rows");
            let Some((operation_bytes, stored)) = rows
                .iter()
                .find(|(_, stored)| stored.document_id() == failure.document_id())
                .map(|(key, stored)| (*key, stored.clone()))
            else {
                return Err(ScreenResolutionRepositoryError::Conflict);
            };
            if stored.resolution_state() != ScreenResolutionState::Draft
                || stored.account_binding_id().is_some()
            {
                return Err(ScreenResolutionRepositoryError::Conflict);
            }
            let updated = StoredScreenResolution::new(
                stored.document_id(),
                stored.onboarding_session_id(),
                stored.product_user_id(),
                stored.operation_id(),
                stored.correlation_id(),
                *stored.capabilities_digest(),
                stored.capability_rule_version().clone(),
                ScreenResolutionState::CompatibilityUnavailable,
                None,
            );
            rows.insert(operation_bytes, updated.clone());
            drop(rows);
            if let Some(audit_port) = self.shared_audit.lock().expect("shared audit").clone() {
                audit_port.records.lock().expect("records").push(audit);
            }
            Ok(updated)
        }
    }

    struct RecordingOnboardingAudit {
        records: Mutex<Vec<AppendOnboardingAuditRecord>>,
    }

    impl RecordingOnboardingAudit {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                records: Mutex::new(Vec::new()),
            })
        }
    }

    #[async_trait]
    impl OnboardingAudit for RecordingOnboardingAudit {
        async fn append(
            &self,
            record: AppendOnboardingAuditRecord,
        ) -> Result<OnboardingAuditAppended, OnboardingAuditError> {
            self.records.lock().expect("records").push(record);
            Ok(OnboardingAuditAppended)
        }
    }

    struct RecordingProfileAudit;

    #[async_trait]
    impl ProfileAudit for RecordingProfileAudit {
        async fn append(
            &self,
            _record: AppendProfileAuditRecord,
        ) -> Result<ProfileAuditAppended, ProfileAuditError> {
            Ok(ProfileAuditAppended)
        }
    }

    struct FakeFeatures {
        result: Mutex<Result<Option<FeatureConfiguration>, FeatureConfigurationRepositoryError>>,
        calls: Mutex<u32>,
    }

    impl FakeFeatures {
        fn new(
            result: Result<Option<FeatureConfiguration>, FeatureConfigurationRepositoryError>,
        ) -> Arc<Self> {
            Arc::new(Self {
                result: Mutex::new(result),
                calls: Mutex::new(0),
            })
        }
    }

    #[async_trait]
    impl FeatureConfigurationRepository for FakeFeatures {
        async fn load_language_profile_onboarding_feature(
            &self,
        ) -> Result<Option<FeatureConfiguration>, FeatureConfigurationRepositoryError> {
            *self.calls.lock().expect("feature calls") += 1;
            self.result.lock().expect("feature result").clone()
        }
    }

    struct FakeProfiles {
        result:
            Mutex<Result<Option<StoredActiveLanguageProfile>, LanguageProfileReadRepositoryError>>,
        calls: Mutex<u32>,
    }

    impl FakeProfiles {
        fn set_result(
            &self,
            result: Result<Option<StoredActiveLanguageProfile>, LanguageProfileReadRepositoryError>,
        ) {
            *self.result.lock().expect("profile result") = result;
        }
    }

    #[async_trait]
    impl LanguageProfileReadRepository for FakeProfiles {
        async fn load_active_language_profile(
            &self,
            _product_user_id: ProductUserId,
        ) -> Result<Option<StoredActiveLanguageProfile>, LanguageProfileReadRepositoryError>
        {
            *self.calls.lock().expect("profile calls") += 1;
            self.result.lock().expect("profile result").clone()
        }
    }

    struct FakeCatalogues {
        active: Mutex<Result<Option<ValidatedCatalogue>, CatalogueRepositoryError>>,
    }

    impl FakeCatalogues {
        fn set_active(&self, catalogue: ValidatedCatalogue) {
            *self.active.lock().expect("catalogue") = Ok(Some(catalogue));
        }
    }

    #[async_trait]
    impl CatalogueRepository for FakeCatalogues {
        async fn load_active_published_catalogue(
            &self,
        ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
            self.active.lock().expect("catalogue").clone()
        }

        async fn load_published_version(
            &self,
            _catalogue_version: CatalogueVersion,
        ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
            self.active.lock().expect("catalogue").clone()
        }

        async fn load_current_option_support(
            &self,
            language_option_id: LanguageOptionId,
        ) -> Result<Option<RoleSupport>, CatalogueRepositoryError> {
            Ok(self
                .active
                .lock()
                .expect("catalogue")
                .as_ref()
                .ok()
                .and_then(|catalogue| {
                    catalogue.as_ref().and_then(|catalogue| {
                        catalogue
                            .options()
                            .iter()
                            .find(|option| option.language_option_id() == language_option_id)
                            .map(|option| option.role_support())
                    })
                }))
        }

        async fn publish(
            &self,
            _catalogue: &ValidatedCatalogue,
        ) -> Result<CataloguePublicationResult, CatalogueRepositoryError> {
            Err(CatalogueRepositoryError::Unavailable)
        }
    }

    struct FakeHeads {
        binding: AccountBindingId,
        calls: Mutex<u32>,
    }

    #[async_trait]
    impl ProfileHeadRepository for FakeHeads {
        async fn create_or_read_binding(
            &self,
            _product_user_id: ProductUserId,
        ) -> Result<ProfileHeadBinding, ProfileHeadRepositoryError> {
            *self.calls.lock().expect("head calls") += 1;
            Ok(ProfileHeadBinding::new(self.binding))
        }
    }

    struct FakeOperations {
        binding: AccountBindingId,
        calls: Mutex<u32>,
    }

    #[async_trait]
    impl ProfileOperationAuthorizationRepository for FakeOperations {
        async fn authorize_operation(
            &self,
            _command: &AuthorizeProfileOperationCommand,
        ) -> Result<
            PersistedProfileOperationAuthorization,
            ProfileOperationAuthorizationRepositoryError,
        > {
            *self.calls.lock().expect("authorize calls") += 1;
            Ok(PersistedProfileOperationAuthorization::new(
                ProfileOperationAuthorizationStatus::Created,
                self.binding,
                ServerInstant::from_unix_micros(NOW_MICROS + OPERATION_LIFETIME_MICROS),
            ))
        }
    }

    struct FakeExperiments {
        result:
            Mutex<Result<Option<ExperimentConfiguration>, ExperimentConfigurationRepositoryError>>,
        next_result: Mutex<
            Option<Result<Option<ExperimentConfiguration>, ExperimentConfigurationRepositoryError>>,
        >,
        calls: Mutex<u32>,
    }

    impl FakeExperiments {
        fn new(
            result: Result<Option<ExperimentConfiguration>, ExperimentConfigurationRepositoryError>,
        ) -> Arc<Self> {
            Arc::new(Self {
                result: Mutex::new(result),
                next_result: Mutex::new(None),
                calls: Mutex::new(0),
            })
        }

        fn transition_after_next_load(
            &self,
            next: Result<Option<ExperimentConfiguration>, ExperimentConfigurationRepositoryError>,
        ) {
            *self.next_result.lock().expect("next experiment") = Some(next);
        }

        fn snapshot(
            &self,
        ) -> Result<Option<ExperimentConfiguration>, ExperimentConfigurationRepositoryError>
        {
            self.result.lock().expect("experiment result").clone()
        }

        fn replace(
            &self,
            next: Result<Option<ExperimentConfiguration>, ExperimentConfigurationRepositoryError>,
        ) {
            *self.result.lock().expect("experiment result") = next;
        }
    }

    #[async_trait]
    impl ExperimentConfigurationRepository for FakeExperiments {
        async fn load_language_profile_onboarding_experiment(
            &self,
        ) -> Result<Option<ExperimentConfiguration>, ExperimentConfigurationRepositoryError>
        {
            *self.calls.lock().expect("experiment calls") += 1;
            let mut current = self.result.lock().expect("experiment result");
            let outgoing = current.clone();
            if let Some(next) = self.next_result.lock().expect("next experiment").take() {
                *current = next;
            }
            outgoing
        }
    }

    struct MemoryAssignments {
        rows: Mutex<HashMap<[u8; 16], ExperimentAssignment>>,
        persist_calls: Mutex<u32>,
        next_id: Mutex<u8>,
        experiments: Arc<FakeExperiments>,
        before_persist: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    }

    impl MemoryAssignments {
        fn new(experiments: Arc<FakeExperiments>) -> Arc<Self> {
            Arc::new(Self {
                rows: Mutex::new(HashMap::new()),
                persist_calls: Mutex::new(0),
                next_id: Mutex::new(0x30),
                experiments,
                before_persist: Mutex::new(None),
            })
        }

        fn insert(&self, assignment: ExperimentAssignment) {
            self.rows
                .lock()
                .expect("rows")
                .insert(*assignment.product_user_id.as_bytes(), assignment);
        }

        fn before_persist(&self, hook: impl Fn() + Send + Sync + 'static) {
            *self.before_persist.lock().expect("before persist") = Some(Arc::new(hook));
        }
    }

    #[async_trait]
    impl ExperimentAssignmentRepository for MemoryAssignments {
        async fn load_language_profile_onboarding_assignment(
            &self,
            product_user_id: ProductUserId,
        ) -> Result<Option<ExperimentAssignment>, ExperimentAssignmentRepositoryError> {
            Ok(self
                .rows
                .lock()
                .expect("rows")
                .get(product_user_id.as_bytes())
                .cloned())
        }

        async fn persist_language_profile_onboarding_assignment(
            &self,
            command: PersistExperimentAssignment,
        ) -> Result<PersistExperimentAssignmentOutcome, ExperimentAssignmentRepositoryError>
        {
            *self.persist_calls.lock().expect("persist calls") += 1;
            if let Some(hook) = self.before_persist.lock().expect("before persist").clone() {
                hook();
            }
            let active = matches!(
                self.experiments.snapshot(),
                Ok(Some(configuration)) if configuration.lifecycle.is_active()
            );
            if !active {
                return Ok(PersistExperimentAssignmentOutcome::ExperimentInactive);
            }
            let mut rows = self.rows.lock().expect("rows");
            if let Some(existing) = rows.get(command.product_user_id.as_bytes()).cloned() {
                return Ok(PersistExperimentAssignmentOutcome::AlreadyPresent(existing));
            }
            let mut next_id = self.next_id.lock().expect("next id");
            let assignment = ExperimentAssignment::new(
                ExperimentAssignmentId::from_bytes(uuid_bytes(*next_id)),
                command.product_user_id,
                command.experiment_id,
                command.experiment_version,
                command.variant,
                command.bucket,
                command.assignment_rule_version.clone(),
                command.eligibility_policy_version.clone(),
                ServerInstant::from_unix_micros(NOW_MICROS),
            );
            *next_id = next_id.saturating_add(1);
            rows.insert(*command.product_user_id.as_bytes(), assignment.clone());
            Ok(PersistExperimentAssignmentOutcome::Inserted(assignment))
        }
    }

    struct RecordingTimingAnchors {
        issue_calls: Mutex<u32>,
    }

    impl RecordingTimingAnchors {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                issue_calls: Mutex::new(0),
            })
        }
    }

    impl TimingAnchorIssuer for RecordingTimingAnchors {
        fn issue(
            &self,
            command: &IssueTimingAnchorCommand,
        ) -> Result<IssuedScreenTimingAnchor, IssueTimingAnchorError> {
            *self.issue_calls.lock().expect("issue calls") += 1;
            Ok(IssuedScreenTimingAnchor::new(
                "test.timing.anchor",
                uuid_bytes(0x91),
                command.document_issued_at(),
                command.document_expires_at(),
                "test-timing-anchor-key-id",
            ))
        }
    }

    struct Harness {
        workflow: ResolveOnboardingScreen,
        resolutions: Arc<MemoryResolutions>,
        features: Arc<FakeFeatures>,
        experiments: Arc<FakeExperiments>,
        assignments: Arc<MemoryAssignments>,
        timing: Arc<RecordingTimingAnchors>,
        heads: Arc<FakeHeads>,
        operations: Arc<FakeOperations>,
        profiles: Arc<FakeProfiles>,
        catalogues: Arc<FakeCatalogues>,
        audit: Arc<RecordingOnboardingAudit>,
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn owner() -> ProductUserId {
        ProductUserId::from_bytes(uuid_bytes(0x11))
    }

    fn operation() -> ScreenOperationId {
        ScreenOperationId::from_bytes(uuid_bytes(0x21))
    }

    fn binding(seed: u8) -> AccountBindingId {
        AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(seed)).expect("v4 binding")
    }

    fn option(
        id: &str,
        tag: &str,
        native_supported: bool,
        learning_supported: bool,
        target_supported: bool,
    ) -> LanguageOptionInput {
        LanguageOptionInput {
            language_option_id: id.to_owned(),
            language_subtag: tag.to_owned(),
            script_subtag: None,
            region_subtag: None,
            bcp47_tag: tag.to_owned(),
            direction: "ltr".to_owned(),
            native_supported,
            learning_supported,
            target_supported,
            requires_script_selection: false,
            localized_name_key: format!("language.{tag}.name"),
            autonym_nfc: tag.to_owned(),
        }
    }

    fn catalogue() -> ValidatedCatalogue {
        let input = CatalogueInput {
            schema_version: 1,
            catalogue_version: 1,
            content_digest: String::new(),
            options: vec![
                option(NATIVE_ID, "en", true, false, false),
                option(LEARNING_ID, "es", false, true, false),
                option(TARGET_ID, "de", false, false, true),
            ],
        }
        .with_recomputed_digest()
        .expect("digest");
        ValidatedCatalogue::try_from_input(input).expect("catalogue")
    }

    fn catalogue_v2() -> ValidatedCatalogue {
        let input = CatalogueInput {
            schema_version: 1,
            catalogue_version: 2,
            content_digest: String::new(),
            options: vec![
                option(NATIVE_ID, "en", true, false, false),
                option(LEARNING_ID, "es", false, true, false),
                option(TARGET_ID, "fr", false, false, true),
            ],
        }
        .with_recomputed_digest()
        .expect("digest");
        ValidatedCatalogue::try_from_input(input).expect("catalogue v2")
    }

    fn catalogue_same_version_different_snapshot() -> ValidatedCatalogue {
        let input = CatalogueInput {
            schema_version: 1,
            catalogue_version: 1,
            content_digest: String::new(),
            options: vec![
                option(NATIVE_ID, "en", true, false, false),
                option(LEARNING_ID, "es", false, true, false),
                option(TARGET_ID, "ja", false, false, true),
            ],
        }
        .with_recomputed_digest()
        .expect("digest");
        ValidatedCatalogue::try_from_input(input).expect("same-version snapshot")
    }

    fn stored_profile(account_binding_id: AccountBindingId) -> StoredActiveLanguageProfile {
        StoredActiveLanguageProfile::new(
            account_binding_id,
            StoredImmutableLanguageSet::new(
                LanguageSetId::from_bytes(uuid_bytes(0xbb)),
                LanguageSetVersion::FIRST,
                CatalogueVersion::new(1).expect("version"),
                LanguageOptionId::parse(NATIVE_ID).expect("native"),
                LanguageOptionId::parse(LEARNING_ID).expect("learning"),
                vec![LanguageOptionId::parse(TARGET_ID).expect("target")],
            ),
            ServerInstant::from_unix_micros(NOW_MICROS),
        )
    }

    fn enabled_feature() -> FeatureConfiguration {
        FeatureConfiguration::new(
            LanguageProfileOnboardingFeatureKey,
            true,
            FeatureDefaultBehavior::Guided,
            FeatureConfigurationVersion::try_from_stored("feature-v1").expect("version"),
            ServerInstant::from_unix_micros(NOW_MICROS),
        )
    }

    fn disabled_feature() -> FeatureConfiguration {
        FeatureConfiguration::new(
            LanguageProfileOnboardingFeatureKey,
            false,
            FeatureDefaultBehavior::Guided,
            FeatureConfigurationVersion::try_from_stored("feature-v1").expect("version"),
            ServerInstant::from_unix_micros(NOW_MICROS),
        )
    }

    fn all_actions() -> Vec<ScreenActionType> {
        vec![
            ScreenActionType::Advance,
            ScreenActionType::GoBack,
            ScreenActionType::ConfirmRole,
            ScreenActionType::SubmitLanguageProfile,
            ScreenActionType::ExitOnboarding,
        ]
    }

    fn compatible_capabilities() -> ClientCapabilitiesInput {
        ClientCapabilitiesInput {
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
            supported_extensions: Vec::new(),
            supported_locales: vec!["en".to_owned()],
        }
    }

    fn incompatible_capabilities() -> ClientCapabilitiesInput {
        let mut input = compatible_capabilities();
        input.document_schema_versions = vec!["2".to_owned()];
        input
    }

    fn harness(
        feature: Result<Option<FeatureConfiguration>, FeatureConfigurationRepositoryError>,
        profile: Option<StoredActiveLanguageProfile>,
        authorize_binding: AccountBindingId,
    ) -> Harness {
        harness_with_experiment(feature, Ok(None), profile, authorize_binding)
    }

    fn harness_with_experiment(
        feature: Result<Option<FeatureConfiguration>, FeatureConfigurationRepositoryError>,
        experiment: Result<Option<ExperimentConfiguration>, ExperimentConfigurationRepositoryError>,
        profile: Option<StoredActiveLanguageProfile>,
        authorize_binding: AccountBindingId,
    ) -> Harness {
        let resolutions = MemoryResolutions::new();
        let onboarding_audit = RecordingOnboardingAudit::new();
        *resolutions.shared_audit.lock().expect("shared audit") = Some(onboarding_audit.clone());
        let features = FakeFeatures::new(feature);
        let experiments = FakeExperiments::new(experiment);
        let assignments = MemoryAssignments::new(experiments.clone());
        let timing = RecordingTimingAnchors::new();
        let catalogues = Arc::new(FakeCatalogues {
            active: Mutex::new(Ok(Some(catalogue()))),
        });
        let profiles = Arc::new(FakeProfiles {
            result: Mutex::new(Ok(profile)),
            calls: Mutex::new(0),
        });
        let heads = Arc::new(FakeHeads {
            binding: authorize_binding,
            calls: Mutex::new(0),
        });
        let operations = Arc::new(FakeOperations {
            binding: authorize_binding,
            calls: Mutex::new(0),
        });
        let audit_policy =
            OnboardingAuditPolicy::new(onboarding_audit.clone(), "onboarding-audit-v1")
                .expect("policy");
        let workflow = ResolveOnboardingScreen::new(
            features.clone(),
            experiments.clone(),
            CreateOrResumeScreenResolution::new(resolutions.clone()),
            FinalizeScreenResolution::new(resolutions.clone()),
            RecordCompatibilityFailure::new(resolutions.clone(), audit_policy.clone()),
            AssignExperiment::new(
                assignments.clone(),
                experiments.clone(),
                audit_policy.clone(),
            ),
            timing.clone(),
            audit_policy,
            ReadLanguageProfile::new(profiles.clone(), catalogues.clone()),
            ReadCatalogue::new(catalogues.clone()),
            AuthorizeProfileOperation::new(
                heads.clone(),
                operations.clone(),
                ProfileAuditPolicy::new(Arc::new(RecordingProfileAudit), "profile-audit-v1")
                    .expect("profile audit"),
            ),
        );
        Harness {
            workflow,
            resolutions,
            features,
            experiments,
            assignments,
            timing,
            heads,
            operations,
            profiles,
            catalogues,
            audit: onboarding_audit,
        }
    }

    fn command(capabilities: ClientCapabilitiesInput) -> ResolveOnboardingScreenCommand {
        command_with_eligibility(AdultExperimentEligibility::Unknown, capabilities)
    }

    fn command_with_eligibility(
        adult_eligibility: AdultExperimentEligibility,
        capabilities: ClientCapabilitiesInput,
    ) -> ResolveOnboardingScreenCommand {
        ResolveOnboardingScreenCommand::new(owner(), adult_eligibility, operation(), capabilities)
    }

    fn rule_version() -> AssignmentRuleVersion {
        AssignmentRuleVersion::try_from_stored("layout-v1").expect("rule")
    }

    fn experiment_configuration(lifecycle: ExperimentLifecycle) -> ExperimentConfiguration {
        ExperimentConfiguration::new(
            LanguageProfileOnboardingExperimentId,
            LanguageProfileOnboardingExperimentVersion,
            lifecycle,
            ExperimentVariantWeights::REVIEWED_FIFTY_FIFTY,
            rule_version(),
            ExperimentOutcomeWindow::try_from_stored(OUTCOME_WINDOW).unwrap(),
            ExperimentReviewWindow::try_from_stored(REVIEW_WINDOW).unwrap(),
            ServerInstant::from_unix_micros(NOW_MICROS),
        )
    }

    fn stored_assignment(variant: ExperimentAssignmentVariant) -> ExperimentAssignment {
        ExperimentAssignment::new(
            ExperimentAssignmentId::from_bytes(uuid_bytes(0x81)),
            owner(),
            LanguageProfileOnboardingExperimentId,
            LanguageProfileOnboardingExperimentVersion,
            variant,
            ExperimentAssignmentBucket::try_from_stored(0).expect("bucket"),
            rule_version(),
            EligibilityPolicyVersion::try_from_stored("adult-confirmed-v1").expect("eligibility"),
            ServerInstant::from_unix_micros(NOW_MICROS),
        )
    }

    fn compact_capabilities() -> ClientCapabilitiesInput {
        let mut input = compatible_capabilities();
        input
            .supported_components
            .push(ScreenComponentType::CompactLanguageProfileSelector);
        input
            .supported_components
            .push(ScreenComponentType::GuidedLanguageProfileSelectionFallback);
        input.supported_variants.push(ScreenVariant::Compact);
        input
    }

    #[tokio::test]
    async fn feature_disabled_does_not_create_a_resolution_or_authorize() {
        let harness = harness(Ok(Some(disabled_feature())), None, binding(0x61));
        let error = harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
            .expect_err("disabled");
        assert_eq!(error, ResolveOnboardingScreenError::FeatureDisabled);
        assert_eq!(*harness.features.calls.lock().expect("feature calls"), 1);
        assert_eq!(*harness.experiments.calls.lock().expect("experiment"), 0);
        assert_eq!(*harness.resolutions.create_calls.lock().expect("create"), 0);
        assert_eq!(*harness.operations.calls.lock().expect("authorize"), 0);
    }

    #[tokio::test]
    async fn missing_feature_configuration_fails_closed_without_draft() {
        let harness = harness(Ok(None), None, binding(0x61));
        let error = harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
            .expect_err("missing");
        assert_eq!(
            error,
            ResolveOnboardingScreenError::FeatureConfigurationUnavailable
        );
        assert_eq!(*harness.resolutions.create_calls.lock().expect("create"), 0);
    }

    #[tokio::test]
    async fn malformed_feature_configuration_fails_closed_without_draft() {
        let harness = harness(
            Err(FeatureConfigurationRepositoryError::CorruptStoredState),
            None,
            binding(0x61),
        );
        let error = harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
            .expect_err("malformed");
        assert_eq!(
            error,
            ResolveOnboardingScreenError::FeatureConfigurationInvalid
        );
        assert_eq!(*harness.resolutions.create_calls.lock().expect("create"), 0);
    }

    #[tokio::test]
    async fn compatible_issue_uses_authorization_binding_without_assignment_or_timing() {
        let account_binding = binding(0x61);
        let harness = harness(Ok(Some(enabled_feature())), None, account_binding);
        let outcome = harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
            .expect("issued");
        let document = outcome.issued_document().expect("document");
        assert_eq!(document.account_binding_id(), account_binding);
        assert_eq!(document.current_profile(), None);
        assert_eq!(
            document.experiment_delivery(),
            ExperimentDelivery::GuidedWithoutAssignment {
                reason: GuidedWithoutAssignmentReason::ExperimentInactive,
            }
        );
        assert_eq!(
            document.required_sections().len(),
            GUIDED_BASELINE_REQUIRED_SECTIONS.len()
        );
        assert_eq!(*harness.operations.calls.lock().expect("authorize"), 1);
        assert_eq!(
            *harness.resolutions.finalize_calls.lock().expect("finalize"),
            1
        );
        assert_eq!(*harness.resolutions.record_calls.lock().expect("record"), 0);
        assert_eq!(*harness.timing.issue_calls.lock().expect("timing"), 0);
        assert_eq!(
            *harness.assignments.persist_calls.lock().expect("persist"),
            0
        );
        let stored = harness
            .resolutions
            .rows
            .lock()
            .expect("rows")
            .get(&operation().as_bytes())
            .cloned()
            .expect("stored");
        assert_eq!(stored.resolution_state(), ScreenResolutionState::Issued);
        assert_eq!(stored.account_binding_id(), Some(account_binding));
        let rendered = format!("{outcome:?}");
        assert!(!rendered.contains(&account_binding.to_canonical_uuid_text()));
        assert!(!rendered.to_ascii_lowercase().contains("timing"));
        assert!(!rendered.to_ascii_lowercase().contains("assignment_id"));
        assert!(!rendered.to_ascii_lowercase().contains("exposure"));
    }

    #[tokio::test]
    async fn requested_ar_or_he_with_en_support_issues_an_english_left_to_right_screen() {
        let cases: &[(&str, &[&str])] = &[
            ("ar", &["en"]),
            ("he", &["en"]),
            ("ar", &["en", "ar"]),
            ("he", &["en", "he"]),
            ("ar", &["ar", "en"]),
            ("he-IL", &["he-IL", "en"]),
            ("ar", &["ru", "en"]),
        ];
        for (requested, supported) in cases {
            let harness = harness(Ok(Some(enabled_feature())), None, binding(0x61));
            let mut capabilities = compatible_capabilities();
            capabilities.requested_presentation_locale = (*requested).to_owned();
            capabilities.supported_locales = supported.iter().map(|&l| l.to_owned()).collect();
            let outcome = harness
                .workflow
                .resolve(command(capabilities))
                .await
                .expect("issued");
            let document = outcome.issued_document().expect("document");
            assert_eq!(
                document.locale().as_str(),
                "en",
                "{requested} {supported:?}"
            );
            assert_eq!(
                document.direction(),
                TextDirection::Ltr,
                "{requested} {supported:?}"
            );
        }
    }

    #[tokio::test]
    async fn supported_requested_interface_locale_is_kept() {
        let harness = harness(Ok(Some(enabled_feature())), None, binding(0x61));
        let mut capabilities = compatible_capabilities();
        capabilities.requested_presentation_locale = "sr".to_owned();
        capabilities.supported_locales = vec!["en".to_owned(), "sr".to_owned()];
        let outcome = harness
            .workflow
            .resolve(command(capabilities))
            .await
            .expect("issued");
        let document = outcome.issued_document().expect("document");
        assert_eq!(document.locale().as_str(), "sr");
        assert_eq!(document.direction(), TextDirection::Ltr);
    }

    #[tokio::test]
    async fn matching_current_profile_binding_is_compared_not_copied_blindly() {
        let account_binding = binding(0x61);
        let harness = harness(
            Ok(Some(enabled_feature())),
            Some(stored_profile(account_binding)),
            account_binding,
        );
        let outcome = harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
            .expect("issued");
        let document = outcome.issued_document().expect("document");
        assert_eq!(document.account_binding_id(), account_binding);
        assert_eq!(
            document.current_profile(),
            Some(CurrentProfileBinding::new(account_binding))
        );
        assert_eq!(
            document.experiment_delivery(),
            ExperimentDelivery::GuidedWithoutAssignment {
                reason: GuidedWithoutAssignmentReason::ExistingProfile,
            }
        );
        assert_eq!(*harness.profiles.calls.lock().expect("profile calls"), 1);
        assert_eq!(*harness.heads.calls.lock().expect("head calls"), 1);
    }

    #[tokio::test]
    async fn mismatched_current_profile_binding_fails_closed_without_issuing() {
        let harness = harness(
            Ok(Some(enabled_feature())),
            Some(stored_profile(binding(0x71))),
            binding(0x61),
        );
        let error = harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
            .expect_err("mismatch");
        assert_eq!(
            error,
            ResolveOnboardingScreenError::AccountAccessUnavailable
        );
        assert_eq!(
            *harness.resolutions.finalize_calls.lock().expect("finalize"),
            0
        );
        let stored = harness
            .resolutions
            .rows
            .lock()
            .expect("rows")
            .get(&operation().as_bytes())
            .cloned()
            .expect("draft retained");
        assert_eq!(stored.resolution_state(), ScreenResolutionState::Draft);
        assert_eq!(stored.account_binding_id(), None);
    }

    #[tokio::test]
    async fn compatibility_failure_records_ids_without_binding_or_authorization() {
        let harness = harness(Ok(Some(enabled_feature())), None, binding(0x61));
        let outcome = harness
            .workflow
            .resolve(command(incompatible_capabilities()))
            .await
            .expect("unavailable");
        let unavailable = outcome.compatibility_unavailable().expect("ids");
        assert_eq!(
            unavailable.screen_document_id(),
            DomainScreenDocumentId::from_bytes(uuid_bytes(0x41))
        );
        assert_eq!(
            unavailable.onboarding_session_id(),
            DomainOnboardingSessionId::from_bytes(uuid_bytes(0x31))
        );
        assert_eq!(
            unavailable.correlation_id(),
            DomainCorrelationId::from_bytes(uuid_bytes(0x51))
        );
        assert!(outcome.issued_document().is_none());
        assert_eq!(*harness.operations.calls.lock().expect("authorize"), 0);
        assert_eq!(
            *harness.resolutions.finalize_calls.lock().expect("finalize"),
            0
        );
        assert_eq!(*harness.resolutions.record_calls.lock().expect("record"), 1);
        let stored = harness
            .resolutions
            .rows
            .lock()
            .expect("rows")
            .get(&operation().as_bytes())
            .cloned()
            .expect("stored");
        assert_eq!(
            stored.resolution_state(),
            ScreenResolutionState::CompatibilityUnavailable
        );
        assert_eq!(stored.account_binding_id(), None);
        let rendered = format!("{outcome:?}");
        assert!(!rendered.contains("AccountBindingId"));
        assert!(!rendered.to_ascii_lowercase().contains("binding"));
    }

    #[tokio::test]
    async fn exact_compatible_retry_resumes_issued_document() {
        let account_binding = binding(0x61);
        let harness = harness(Ok(Some(enabled_feature())), None, account_binding);
        let first = harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
            .expect("first");
        let second = harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
            .expect("retry");
        let first_document = first.issued_document().expect("first");
        let second_document = second.issued_document().expect("second");
        assert_eq!(first_document, second_document);
        assert_eq!(second_document.account_binding_id(), account_binding);
        assert_eq!(first_document.catalog(), second_document.catalog());
        assert_eq!(first_document.locale(), second_document.locale());
        assert_eq!(
            first_document.required_sections(),
            second_document.required_sections()
        );
        assert_eq!(*harness.resolutions.create_calls.lock().expect("create"), 1);
    }

    #[tokio::test]
    async fn issued_retry_after_catalogue_revision_keeps_stored_logical_document_or_fails_closed() {
        let account_binding = binding(0x61);
        let harness = harness(Ok(Some(enabled_feature())), None, account_binding);
        let first = harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
            .expect("first");
        let first_document = first.issued_document().expect("first").clone();
        harness.catalogues.set_active(catalogue_v2());
        match harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
        {
            Ok(retry) => {
                let retried = retry.issued_document().expect("stored document");
                assert_eq!(retried.catalog(), first_document.catalog());
                assert_eq!(retried.locale(), first_document.locale());
                assert_eq!(
                    retried.required_sections(),
                    first_document.required_sections()
                );
                assert_eq!(retried.current_profile(), first_document.current_profile());
                assert_ne!(
                    retried.catalog().version(),
                    u32::try_from(catalogue_v2().catalogue_version().get()).expect("v2")
                );
            }
            Err(error) => {
                assert_eq!(error, ResolveOnboardingScreenError::Conflict);
                let stored = harness
                    .resolutions
                    .rows
                    .lock()
                    .expect("rows")
                    .get(&operation().as_bytes())
                    .cloned()
                    .expect("stored");
                assert_eq!(stored.resolution_state(), ScreenResolutionState::Issued);
                assert_eq!(stored.account_binding_id(), Some(account_binding));
                let issued = stored.issued_document().expect("issued evidence");
                assert_eq!(issued.catalogue_version(), 1);
            }
        }
    }

    #[tokio::test]
    async fn issued_retry_after_same_version_catalogue_snapshot_change_fails_closed() {
        let account_binding = binding(0x61);
        let harness = harness(Ok(Some(enabled_feature())), None, account_binding);
        let first = harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
            .expect("first");
        let first_document = first.issued_document().expect("first");
        let original_snapshot = first_document.catalog().snapshot_id().as_str().to_owned();
        let original_version = first_document.catalog().version();
        let mutated = catalogue_same_version_different_snapshot();
        assert_eq!(
            mutated.catalogue_version().get(),
            u64::from(original_version)
        );
        assert_ne!(mutated.digest().to_hex(), original_snapshot);
        harness.catalogues.set_active(mutated);
        let error = harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
            .expect_err("changed snapshot at same catalogue version");
        assert_eq!(error, ResolveOnboardingScreenError::Conflict);
        let stored = harness
            .resolutions
            .rows
            .lock()
            .expect("rows")
            .get(&operation().as_bytes())
            .cloned()
            .expect("stored");
        assert_eq!(stored.resolution_state(), ScreenResolutionState::Issued);
        assert_eq!(stored.account_binding_id(), Some(account_binding));
        let issued = stored.issued_document().expect("issued evidence");
        assert_eq!(issued.catalogue_version(), i64::from(original_version));
    }

    #[tokio::test]
    async fn issued_retry_after_profile_status_change_keeps_stored_logical_document_or_fails_closed()
     {
        let account_binding = binding(0x61);
        let harness = harness(Ok(Some(enabled_feature())), None, account_binding);
        let first = harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
            .expect("first");
        let first_document = first.issued_document().expect("first").clone();
        assert_eq!(first_document.current_profile(), None);
        harness
            .profiles
            .set_result(Ok(Some(stored_profile(account_binding))));
        match harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
        {
            Ok(retry) => {
                let retried = retry.issued_document().expect("stored document");
                assert_eq!(retried.current_profile(), first_document.current_profile());
                assert_eq!(
                    retried.experiment_delivery(),
                    first_document.experiment_delivery()
                );
                assert_eq!(retried.catalog(), first_document.catalog());
            }
            Err(error) => {
                assert_eq!(error, ResolveOnboardingScreenError::Conflict);
                let stored = harness
                    .resolutions
                    .rows
                    .lock()
                    .expect("rows")
                    .get(&operation().as_bytes())
                    .cloned()
                    .expect("stored");
                assert_eq!(stored.resolution_state(), ScreenResolutionState::Issued);
                assert_eq!(stored.account_binding_id(), Some(account_binding));
            }
        }
    }

    #[tokio::test]
    async fn changed_capabilities_are_operation_identifier_reused() {
        let harness = harness(Ok(Some(enabled_feature())), None, binding(0x61));
        harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
            .expect("first");
        let error = harness
            .workflow
            .resolve(command(incompatible_capabilities()))
            .await
            .expect_err("changed");
        assert_eq!(
            error,
            ResolveOnboardingScreenError::OperationIdentifierReused
        );
    }

    #[tokio::test]
    async fn command_debug_does_not_mention_account_binding() {
        let command = command(compatible_capabilities());
        let rendered = format!("{command:?}");
        assert!(!rendered.contains("AccountBindingId"));
        assert!(!rendered.to_ascii_lowercase().contains("binding"));
    }

    #[tokio::test]
    async fn missing_experiment_configuration_fail_safes_to_guided_with_audit() {
        let harness = harness(Ok(Some(enabled_feature())), None, binding(0x61));
        let outcome = harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
            .expect("guided");
        let document = outcome.issued_document().expect("document");
        assert_eq!(
            document.experiment_delivery(),
            ExperimentDelivery::GuidedWithoutAssignment {
                reason: GuidedWithoutAssignmentReason::ExperimentInactive,
            }
        );
        assert!(outcome.issued().expect("issued").timing_anchor().is_none());
        assert_eq!(*harness.timing.issue_calls.lock().expect("timing"), 0);
        assert!(!harness.audit.records.lock().expect("audit").is_empty());
    }

    #[tokio::test]
    async fn malformed_experiment_configuration_fail_safes_to_guided_with_audit() {
        let harness = harness_with_experiment(
            Ok(Some(enabled_feature())),
            Err(ExperimentConfigurationRepositoryError::CorruptStoredState),
            None,
            binding(0x61),
        );
        let outcome = harness
            .workflow
            .resolve(command(compatible_capabilities()))
            .await
            .expect("guided");
        let document = outcome.issued_document().expect("document");
        assert_eq!(
            document.experiment_delivery(),
            ExperimentDelivery::GuidedWithoutAssignment {
                reason: GuidedWithoutAssignmentReason::ExcludedByPolicy,
            }
        );
        assert_eq!(
            *harness.assignments.persist_calls.lock().expect("persist"),
            0
        );
        assert!(!harness.audit.records.lock().expect("audit").is_empty());
    }

    #[tokio::test]
    async fn active_to_stopped_between_evaluation_and_assignment_creation_forces_guided() {
        let harness = harness_with_experiment(
            Ok(Some(enabled_feature())),
            Ok(Some(experiment_configuration(
                ExperimentLifecycle::Active {
                    started_at: ServerInstant::from_unix_micros(NOW_MICROS - 1),
                },
            ))),
            None,
            binding(0x61),
        );
        harness
            .experiments
            .transition_after_next_load(Ok(Some(experiment_configuration(
                ExperimentLifecycle::Stopped {
                    started_at: ServerInstant::from_unix_micros(NOW_MICROS - 2),
                    stopped_at: ServerInstant::from_unix_micros(NOW_MICROS - 1),
                    stop_reason: ExperimentStopReason::try_from_stored("protection_regression")
                        .expect("stop"),
                },
            ))));
        let outcome = harness
            .workflow
            .resolve(command_with_eligibility(
                AdultExperimentEligibility::Confirmed,
                compatible_capabilities(),
            ))
            .await
            .expect("guided after stop");
        let document = outcome.issued_document().expect("document");
        assert_eq!(
            document.experiment_delivery(),
            ExperimentDelivery::GuidedWithoutAssignment {
                reason: GuidedWithoutAssignmentReason::ExperimentInactive,
            }
        );
        assert_eq!(*harness.experiments.calls.lock().expect("experiment"), 2);
        assert_eq!(
            *harness.assignments.persist_calls.lock().expect("persist"),
            0
        );
        assert!(harness.assignments.rows.lock().expect("rows").is_empty());
        assert_eq!(*harness.timing.issue_calls.lock().expect("timing"), 0);
        assert!(outcome.issued().expect("issued").timing_anchor().is_none());
    }

    #[tokio::test]
    async fn active_to_stopped_between_assignment_lifecycle_read_and_persist_forces_guided() {
        let harness = harness_with_experiment(
            Ok(Some(enabled_feature())),
            Ok(Some(experiment_configuration(
                ExperimentLifecycle::Active {
                    started_at: ServerInstant::from_unix_micros(NOW_MICROS - 1),
                },
            ))),
            None,
            binding(0x61),
        );
        harness.assignments.before_persist({
            let experiments = harness.experiments.clone();
            move || {
                experiments.replace(Ok(Some(experiment_configuration(
                    ExperimentLifecycle::Stopped {
                        started_at: ServerInstant::from_unix_micros(NOW_MICROS - 2),
                        stopped_at: ServerInstant::from_unix_micros(NOW_MICROS - 1),
                        stop_reason: ExperimentStopReason::try_from_stored("protection_regression")
                            .expect("stop"),
                    },
                ))));
            }
        });
        let outcome = harness
            .workflow
            .resolve(command_with_eligibility(
                AdultExperimentEligibility::Confirmed,
                compatible_capabilities(),
            ))
            .await
            .expect("guided after stop");
        let document = outcome.issued_document().expect("document");
        assert_eq!(
            document.experiment_delivery(),
            ExperimentDelivery::GuidedWithoutAssignment {
                reason: GuidedWithoutAssignmentReason::ExperimentInactive,
            }
        );
        assert_eq!(*harness.experiments.calls.lock().expect("experiment"), 2);
        assert_eq!(
            *harness.assignments.persist_calls.lock().expect("persist"),
            1
        );
        assert!(harness.assignments.rows.lock().expect("rows").is_empty());
        assert_eq!(*harness.timing.issue_calls.lock().expect("timing"), 0);
        assert!(outcome.issued().expect("issued").timing_anchor().is_none());
    }

    #[tokio::test]
    async fn stopped_experiment_forces_guided_without_new_assignment() {
        let harness = harness_with_experiment(
            Ok(Some(enabled_feature())),
            Ok(Some(experiment_configuration(
                ExperimentLifecycle::Stopped {
                    started_at: ServerInstant::from_unix_micros(NOW_MICROS - 2),
                    stopped_at: ServerInstant::from_unix_micros(NOW_MICROS - 1),
                    stop_reason: ExperimentStopReason::try_from_stored("protection_regression")
                        .expect("stop"),
                },
            ))),
            None,
            binding(0x61),
        );
        harness
            .assignments
            .insert(stored_assignment(ExperimentAssignmentVariant::Compact));
        let outcome = harness
            .workflow
            .resolve(command_with_eligibility(
                AdultExperimentEligibility::Confirmed,
                compact_capabilities(),
            ))
            .await
            .expect("guided");
        let document = outcome.issued_document().expect("document");
        assert_eq!(
            document.experiment_delivery(),
            ExperimentDelivery::GuidedWithoutAssignment {
                reason: GuidedWithoutAssignmentReason::ExperimentInactive,
            }
        );
        assert_eq!(
            *harness.assignments.persist_calls.lock().expect("persist"),
            0
        );
        assert_eq!(*harness.timing.issue_calls.lock().expect("timing"), 0);
    }

    #[tokio::test]
    async fn active_experiment_issues_assigned_variant_and_timing_anchor() {
        let account_binding = binding(0x61);
        let harness = harness_with_experiment(
            Ok(Some(enabled_feature())),
            Ok(Some(experiment_configuration(
                ExperimentLifecycle::Active {
                    started_at: ServerInstant::from_unix_micros(NOW_MICROS - 1),
                },
            ))),
            None,
            account_binding,
        );
        harness
            .assignments
            .insert(stored_assignment(ExperimentAssignmentVariant::Compact));
        let outcome = harness
            .workflow
            .resolve(command_with_eligibility(
                AdultExperimentEligibility::Confirmed,
                compact_capabilities(),
            ))
            .await
            .expect("assigned");
        let issued = outcome.issued().expect("issued");
        let document = issued.document();
        assert_eq!(
            document.experiment_delivery(),
            ExperimentDelivery::Assigned {
                assignment_id: AssignmentId::from_bytes(uuid_bytes(0x81)),
                variant: AssignedExperimentVariant::Compact,
                assigned_at: ServerInstant::from_unix_micros(NOW_MICROS),
            }
        );
        let anchor = issued.timing_anchor().expect("anchor");
        assert_eq!(anchor.token(), "test.timing.anchor");
        assert_eq!(*harness.timing.issue_calls.lock().expect("timing"), 1);
        assert_eq!(
            document.required_sections().len(),
            COMPACT_EXPERIMENT_REQUIRED_SECTIONS.len()
        );
        assert_eq!(
            *harness.assignments.persist_calls.lock().expect("persist"),
            1
        );
    }

    #[tokio::test]
    async fn assigned_exact_retry_preserves_logical_document() {
        let account_binding = binding(0x61);
        let harness = harness_with_experiment(
            Ok(Some(enabled_feature())),
            Ok(Some(experiment_configuration(
                ExperimentLifecycle::Active {
                    started_at: ServerInstant::from_unix_micros(NOW_MICROS - 1),
                },
            ))),
            None,
            account_binding,
        );
        harness
            .assignments
            .insert(stored_assignment(ExperimentAssignmentVariant::Guided));
        let first = harness
            .workflow
            .resolve(command_with_eligibility(
                AdultExperimentEligibility::Confirmed,
                compatible_capabilities(),
            ))
            .await
            .expect("first");
        let second = harness
            .workflow
            .resolve(command_with_eligibility(
                AdultExperimentEligibility::Confirmed,
                compatible_capabilities(),
            ))
            .await
            .expect("retry");
        assert_eq!(
            first.issued_document().expect("first"),
            second.issued_document().expect("second")
        );
        assert_eq!(*harness.resolutions.create_calls.lock().expect("create"), 1);
        assert_eq!(*harness.timing.issue_calls.lock().expect("timing"), 2);
    }

    #[tokio::test]
    async fn existing_profile_skips_assignment_when_experiment_is_active() {
        let account_binding = binding(0x61);
        let harness = harness_with_experiment(
            Ok(Some(enabled_feature())),
            Ok(Some(experiment_configuration(
                ExperimentLifecycle::Active {
                    started_at: ServerInstant::from_unix_micros(NOW_MICROS - 1),
                },
            ))),
            Some(stored_profile(account_binding)),
            account_binding,
        );
        let outcome = harness
            .workflow
            .resolve(command_with_eligibility(
                AdultExperimentEligibility::Confirmed,
                compatible_capabilities(),
            ))
            .await
            .expect("guided");
        assert_eq!(
            outcome
                .issued_document()
                .expect("document")
                .experiment_delivery(),
            ExperimentDelivery::GuidedWithoutAssignment {
                reason: GuidedWithoutAssignmentReason::ExistingProfile,
            }
        );
        assert_eq!(*harness.experiments.calls.lock().expect("experiment"), 0);
        assert_eq!(*harness.timing.issue_calls.lock().expect("timing"), 0);
    }
}
