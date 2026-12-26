//! Guided ScreenDocument HTTP adapter (T134, T137).
//!
//! Exposes TypeSpec `POST /api/v1/onboarding/screen-documents:resolve` by calling
//! [`ResolveOnboardingScreen`]. Compatibility failures return HTTP 406 with the
//! server-issued document, session, and correlation identifiers and no mutation
//! authorization. Conflict unions are HTTP 409 `account_access_unavailable` |
//! `operation_identifier_reused`. Route registration on the process facade is T135.
//! Serialized ScreenDocument responses are capped at 256 KiB (FR-SEC-002). Guided
//! routes reject JWT/bearer Authorization fields over 16 KiB before handlers run.
//! Rate limits are applied later.

use std::fmt;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::http::header::{self, HeaderValue};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use identity_access::application::ResolveProductUser;
use identity_access::application::ports::{
    AdultEligibilityDecision, IdentityAuditCorrelationId, IdentityResolutionApplicationError,
    VerifiedExternalPrincipal,
};
use language_profile::application::{
    ActiveLanguageProfile, CurrentSupportStatus, SelectedLanguageOption,
};
use language_profile::domain::catalogue::{RoleSupport, ValidatedCatalogue};
use language_profile::domain::language_set::MAX_TARGET_LANGUAGES;
use onboarding::application::ports::{
    LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID, LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION,
};
use onboarding::application::{
    AdultExperimentEligibility, ClientCapabilitiesInput, ClientPlatform, ExtensionCapabilityInput,
    ScreenOperationId,
};
use onboarding::domain::screen_document::{
    AssignedExperimentVariant, CompactLanguageProfileSelectorComponent, CompatibilityUnavailable,
    ExperimentDelivery, GuidedLanguageProfileSelectionFallbackComponent,
    LanguageProfileConfirmationComponent, LanguageProfileSubmissionComponent,
    LanguageRoleSelectorComponent, LearningLanguageSelectorFallbackComponent, LocalizedCopy,
    NativeLanguageSelectorFallbackComponent, ProfileSummaryFallbackComponent,
    RequiredScreenSection, RoleExplanationComponent, ScreenAction, ScreenActionType,
    ScreenComponentType, ScreenDocument, ScreenVariant, SubmissionFallbackComponent,
    TargetLanguageSelectorFallbackComponent, TextNoticeFallbackComponent,
};
use serde::{Deserialize, Serialize};
use shared_kernel::ServerInstant;

use crate::composition::resolve_onboarding_screen::{
    IssuedOnboardingScreen, ResolveOnboardingScreen, ResolveOnboardingScreenCommand,
    ResolveOnboardingScreenError, ResolveOnboardingScreenOutcome,
};
use crate::config::settings::DEFAULT_SCREEN_DOCUMENT_MAX_BYTES;
use crate::http::auth_middleware::reject_oversized_bearer;
use crate::http::error_envelope::{
    CorrelationIdProvider, RequestCorrelationId, api_error_response,
};
use crate::http::error_map::{
    account_access_unavailable_error_response, resolve_product_user_error_response,
};
use crate::observability::ObservabilitySignals;

/// FR-SEC-002: ScreenDocument values MUST be at most 256 KiB.
const SCREEN_DOCUMENT_MAX_BYTES: usize = DEFAULT_SCREEN_DOCUMENT_MAX_BYTES as usize;

/// Wired guided screen-resolve route plus owner resolution for one process.
#[derive(Clone)]
pub struct OnboardingScreenRouteState {
    resolve_product_user: ResolveProductUser,
    resolve_onboarding_screen: ResolveOnboardingScreen,
    correlation_ids: Arc<dyn CorrelationIdProvider>,
}

impl OnboardingScreenRouteState {
    #[must_use]
    pub fn new(
        resolve_product_user: ResolveProductUser,
        resolve_onboarding_screen: ResolveOnboardingScreen,
        correlation_ids: Arc<dyn CorrelationIdProvider>,
    ) -> Self {
        Self {
            resolve_product_user,
            resolve_onboarding_screen,
            correlation_ids,
        }
    }
}

impl fmt::Debug for OnboardingScreenRouteState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OnboardingScreenRouteState")
            .field("resolve_product_user", &"ResolveProductUser(REDACTED)")
            .field("resolve_onboarding_screen", &"ResolveOnboardingScreen")
            .field("correlation_ids", &self.correlation_ids)
            .finish()
    }
}

/// TypeSpec `resolveOnboardingScreenDocument` route. Not registered on the facade here.
pub fn onboarding_screen_routes(state: OnboardingScreenRouteState) -> Router {
    Router::new()
        .route(
            "/api/v1/onboarding/screen-documents:resolve",
            post(resolve_onboarding_screen_document),
        )
        .with_state(state)
        .layer(middleware::from_fn(reject_oversized_bearer))
}

async fn resolve_onboarding_screen_document(
    State(state): State<OnboardingScreenRouteState>,
    principal: Option<Extension<VerifiedExternalPrincipal>>,
    correlation: Option<Extension<RequestCorrelationId>>,
    body: Result<Json<serde_json::Value>, JsonRejection>,
) -> Response {
    let correlation_id = request_correlation_id(correlation, &state);
    let Some(Extension(principal)) = principal else {
        return authentication_required(&correlation_id);
    };
    let Json(value) = match body {
        Ok(value) => value,
        Err(_) => return ResolveRequestError::SchemaRejected.into_response_for(&correlation_id),
    };
    let parsed = match parse_resolve_request(value) {
        Ok(parsed) => parsed,
        Err(error) => return error.into_response_for(&correlation_id),
    };
    let owner = match resolve_owner(&state, &principal, &correlation_id).await {
        Ok(owner) => owner,
        Err(error) => return resolve_product_user_error_response(error, &correlation_id),
    };
    dispatch_resolve(
        &state.resolve_onboarding_screen,
        owner.product_user().id(),
        map_adult_eligibility(owner.adult_eligibility()),
        parsed,
        &correlation_id,
    )
    .await
}

async fn resolve_owner(
    state: &OnboardingScreenRouteState,
    principal: &VerifiedExternalPrincipal,
    correlation_id: &RequestCorrelationId,
) -> Result<identity_access::application::ResolvedProductUser, IdentityResolutionApplicationError> {
    state
        .resolve_product_user
        .resolve(
            principal.external_identity(),
            identity_audit_correlation(correlation_id),
        )
        .await
}

async fn dispatch_resolve(
    workflow: &ResolveOnboardingScreen,
    product_user_id: shared_kernel::ProductUserId,
    adult_eligibility: AdultExperimentEligibility,
    request: ParsedResolveRequest,
    correlation_id: &RequestCorrelationId,
) -> Response {
    let operation_id_text = request.operation_id_text.clone();
    let command = ResolveOnboardingScreenCommand::new(
        product_user_id,
        adult_eligibility,
        request.operation_id,
        request.capabilities,
    );
    match workflow.resolve(command).await {
        Ok(ResolveOnboardingScreenOutcome::Issued(issued)) => {
            ObservabilitySignals::process().record_screen_issued(
                issued.document().experiment_delivery(),
                correlation_id.as_str(),
            );
            screen_document_response(&issued, correlation_id)
        }
        Ok(ResolveOnboardingScreenOutcome::CompatibilityUnavailable(unavailable)) => {
            ObservabilitySignals::process().record_screen_compatibility(correlation_id.as_str());
            compatibility_unavailable_response(unavailable)
        }
        Err(error) => map_resolve_error(error, correlation_id, &operation_id_text),
    }
}

fn request_correlation_id(
    correlation: Option<Extension<RequestCorrelationId>>,
    state: &OnboardingScreenRouteState,
) -> RequestCorrelationId {
    correlation
        .map(|Extension(value)| value)
        .unwrap_or_else(|| state.correlation_ids.next_correlation_id())
}

fn identity_audit_correlation(
    correlation_id: &RequestCorrelationId,
) -> Option<IdentityAuditCorrelationId> {
    parse_uuid_bytes(correlation_id.as_str()).map(IdentityAuditCorrelationId)
}

fn authentication_required(correlation_id: &RequestCorrelationId) -> Response {
    ObservabilitySignals::process()
        .record_authentication("authentication_required", correlation_id.as_str());
    api_error_response(
        StatusCode::UNAUTHORIZED,
        "authentication_required",
        "error.authentication_required",
        correlation_id,
    )
}

fn infrastructure_unavailable(correlation_id: &RequestCorrelationId) -> Response {
    api_error_response(
        StatusCode::SERVICE_UNAVAILABLE,
        "identity_unavailable",
        "error.identity_unavailable",
        correlation_id,
    )
}

fn screen_document_response(
    issued: &IssuedOnboardingScreen,
    correlation_id: &RequestCorrelationId,
) -> Response {
    match serialize_issued_screen_document(issued) {
        Ok(bytes) => (
            StatusCode::OK,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )],
            bytes,
        )
            .into_response(),
        Err(ScreenDocumentLimitError::Oversized) => screen_document_limit_exceeded(correlation_id),
        Err(ScreenDocumentLimitError::Unavailable) => infrastructure_unavailable(correlation_id),
    }
}

fn serialize_issued_screen_document(
    issued: &IssuedOnboardingScreen,
) -> Result<Vec<u8>, ScreenDocumentLimitError> {
    let body = screen_document_body(issued).map_err(|()| ScreenDocumentLimitError::Unavailable)?;
    let bytes = serde_json::to_vec(&body).map_err(|_| ScreenDocumentLimitError::Unavailable)?;
    bounded_screen_document_bytes(bytes)
}

/// True when serialized ScreenDocument bytes exceed FR-SEC-002 (256 KiB).
///
/// The resolve adapter uses this ceiling before issuing a document (FM-SEC-001).
#[must_use]
pub fn screen_document_bytes_exceed_limit(len: usize) -> bool {
    len > SCREEN_DOCUMENT_MAX_BYTES
}

fn bounded_screen_document_bytes(bytes: Vec<u8>) -> Result<Vec<u8>, ScreenDocumentLimitError> {
    if screen_document_bytes_exceed_limit(bytes.len()) {
        Err(ScreenDocumentLimitError::Oversized)
    } else {
        Ok(bytes)
    }
}

fn screen_document_limit_exceeded(correlation_id: &RequestCorrelationId) -> Response {
    contextual_error(
        StatusCode::PAYLOAD_TOO_LARGE,
        "input_limit_exceeded",
        correlation_id,
        ApiErrorContextBody {
            max_allowed: Some(DEFAULT_SCREEN_DOCUMENT_MAX_BYTES),
            retryable: Some(false),
            ..ApiErrorContextBody::default()
        },
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScreenDocumentLimitError {
    Oversized,
    Unavailable,
}

fn map_resolve_error(
    error: ResolveOnboardingScreenError,
    correlation_id: &RequestCorrelationId,
    operation_id: &str,
) -> Response {
    ObservabilitySignals::process().record_screen_error(&error, correlation_id.as_str());
    match error {
        ResolveOnboardingScreenError::AccountAccessUnavailable => {
            account_access_unavailable_error_response(correlation_id)
        }
        ResolveOnboardingScreenError::OperationIdentifierReused
        | ResolveOnboardingScreenError::AuthorizationOperationReused
        | ResolveOnboardingScreenError::Conflict => contextual_error(
            StatusCode::CONFLICT,
            "operation_identifier_reused",
            correlation_id,
            ApiErrorContextBody {
                operation_id: Some(operation_id.to_owned()),
                ..ApiErrorContextBody::default()
            },
        ),
        ResolveOnboardingScreenError::ResourceNotFound
        | ResolveOnboardingScreenError::FeatureDisabled
        | ResolveOnboardingScreenError::InvalidCapabilities => api_error_response(
            StatusCode::NOT_FOUND,
            "resource_not_found",
            "error.resource_not_found",
            correlation_id,
        ),
        ResolveOnboardingScreenError::FeatureConfigurationUnavailable
        | ResolveOnboardingScreenError::FeatureConfigurationInvalid
        | ResolveOnboardingScreenError::Unavailable
        | ResolveOnboardingScreenError::CatalogueUnavailable
        | ResolveOnboardingScreenError::ProfileUnavailable
        | ResolveOnboardingScreenError::AuthorizationUnavailable => {
            infrastructure_unavailable(correlation_id)
        }
    }
}

fn compatibility_unavailable_response(unavailable: CompatibilityUnavailable) -> Response {
    let correlation_id = format_uuid_bytes(&unavailable.correlation_id().as_bytes());
    (
        StatusCode::NOT_ACCEPTABLE,
        Json(ScreenCompatibilityUnavailableBody {
            code: "screen_compatibility_unavailable",
            message_id: "error.screen_compatibility_unavailable",
            correlation_id,
            screen_document_id: format_uuid_bytes(&unavailable.screen_document_id().as_bytes()),
            onboarding_session_id: format_uuid_bytes(
                &unavailable.onboarding_session_id().as_bytes(),
            ),
            context: NonRetryableContext { retryable: false },
        }),
    )
        .into_response()
}

fn contextual_error(
    status: StatusCode,
    code: &'static str,
    correlation_id: &RequestCorrelationId,
    context: ApiErrorContextBody,
) -> Response {
    (
        status,
        Json(ApiErrorBody {
            code,
            message_id: error_message_id(code),
            correlation_id: correlation_id.as_str(),
            context: Some(context),
        }),
    )
        .into_response()
}

fn error_message_id(code: &'static str) -> &'static str {
    match code {
        "operation_identifier_reused" => "error.operation_identifier_reused",
        "resource_not_found" => "error.resource_not_found",
        "input_limit_exceeded" => "error.input_limit_exceeded",
        _ => "error.identity_unavailable",
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ResolveScreenDocumentRequestBody {
    operation_id: String,
    capabilities: ClientCapabilitiesBody,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ClientCapabilitiesBody {
    contract_major: u16,
    platform: String,
    application_version: String,
    requested_presentation_locale: String,
    document_schema_versions: Vec<String>,
    supported_components: Vec<String>,
    supported_actions: Vec<String>,
    supported_variants: Vec<String>,
    #[serde(default)]
    supported_extensions: Vec<ExtensionCapabilityBody>,
    supported_locales: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExtensionCapabilityBody {
    component_type: String,
    versions: Vec<u16>,
    variants: Vec<String>,
}

struct ParsedResolveRequest {
    operation_id: ScreenOperationId,
    operation_id_text: String,
    capabilities: ClientCapabilitiesInput,
}

fn parse_resolve_request(
    value: serde_json::Value,
) -> Result<ParsedResolveRequest, ResolveRequestError> {
    let body: ResolveScreenDocumentRequestBody =
        serde_json::from_value(value).map_err(|_| ResolveRequestError::SchemaRejected)?;
    let operation_id = parse_uuid_bytes(&body.operation_id)
        .map(ScreenOperationId::from_bytes)
        .ok_or(ResolveRequestError::ResourceNotFound)?;
    let capabilities = capabilities_input(body.capabilities)?;
    Ok(ParsedResolveRequest {
        operation_id,
        operation_id_text: body.operation_id,
        capabilities,
    })
}

fn capabilities_input(
    body: ClientCapabilitiesBody,
) -> Result<ClientCapabilitiesInput, ResolveRequestError> {
    let platform =
        ClientPlatform::parse(&body.platform).ok_or(ResolveRequestError::SchemaRejected)?;
    let supported_components = body
        .supported_components
        .iter()
        .map(|value| ScreenComponentType::parse(value).ok_or(ResolveRequestError::SchemaRejected))
        .collect::<Result<Vec<_>, _>>()?;
    let supported_actions = body
        .supported_actions
        .iter()
        .map(|value| ScreenActionType::parse(value).ok_or(ResolveRequestError::SchemaRejected))
        .collect::<Result<Vec<_>, _>>()?;
    let supported_variants = body
        .supported_variants
        .iter()
        .map(|value| ScreenVariant::parse(value).ok_or(ResolveRequestError::SchemaRejected))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ClientCapabilitiesInput {
        contract_major: body.contract_major,
        platform,
        application_version: body.application_version,
        requested_presentation_locale: body.requested_presentation_locale,
        document_schema_versions: body.document_schema_versions,
        supported_components,
        supported_actions,
        supported_variants,
        supported_extensions: body
            .supported_extensions
            .into_iter()
            .map(|extension| ExtensionCapabilityInput {
                component_type: extension.component_type,
                versions: extension.versions,
                variants: extension.variants,
            })
            .collect(),
        supported_locales: body.supported_locales,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResolveRequestError {
    ResourceNotFound,
    SchemaRejected,
}

impl ResolveRequestError {
    fn into_response_for(self, correlation_id: &RequestCorrelationId) -> Response {
        match self {
            Self::ResourceNotFound | Self::SchemaRejected => api_error_response(
                StatusCode::NOT_FOUND,
                "resource_not_found",
                "error.resource_not_found",
                correlation_id,
            ),
        }
    }
}

fn screen_document_body(issued: &IssuedOnboardingScreen) -> Result<ScreenDocumentBody, ()> {
    let document = issued.document();
    let current_profile = match (document.current_profile(), issued.current_profile()) {
        (Some(binding), Some(profile))
            if profile.account_binding_id() == binding.account_binding_id()
                && binding.account_binding_id() == document.account_binding_id() =>
        {
            Some(language_profile_view(profile)?)
        }
        (None, None) => None,
        _ => return Err(()),
    };
    Ok(ScreenDocumentBody {
        contract_major: document.contract_major(),
        document_version: document.document_version(),
        schema_version: document.schema_version().as_str().to_owned(),
        screen_document_id: format_uuid_bytes(&document.screen_document_id().as_bytes()),
        operation_id: format_uuid_bytes(&document.operation_id().as_bytes()),
        onboarding_session_id: format_uuid_bytes(&document.onboarding_session_id().as_bytes()),
        correlation_id: format_uuid_bytes(&document.correlation_id().as_bytes()),
        account_binding_id: document.account_binding_id().to_canonical_uuid_text(),
        issued_at: format_rfc3339_utc(document.issued_at())?,
        expires_at: format_rfc3339_utc(document.expires_at())?,
        operation_expires_at: format_rfc3339_utc(document.operation_expires_at())?,
        cache_until: format_rfc3339_utc(document.cache_until())?,
        locale: document.locale().as_str().to_owned(),
        direction: document.direction().as_str().to_owned(),
        allowlists: AllowlistsBody {
            version: document.allowlists().version(),
            components: document
                .allowlists()
                .components()
                .iter()
                .map(|component| component.as_str().to_owned())
                .collect(),
            variants: document
                .allowlists()
                .variants()
                .iter()
                .map(|variant| variant.as_str().to_owned())
                .collect(),
            actions: document
                .allowlists()
                .actions()
                .iter()
                .map(|action| action.as_str().to_owned())
                .collect(),
        },
        catalog: catalog_snapshot(issued.catalogue(), document)?,
        current_profile,
        experiment_delivery: experiment_delivery_body(document.experiment_delivery())?,
        timing_anchor: timing_anchor_body(issued.timing_anchor())?,
        required_sections: document
            .required_sections()
            .iter()
            .map(required_section_body)
            .collect::<Result<Vec<_>, _>>()?,
    })
}

fn catalog_snapshot(
    catalogue: &ValidatedCatalogue,
    document: &ScreenDocument,
) -> Result<CatalogSnapshotBody, ()> {
    if catalogue.digest().to_hex() != document.catalog().snapshot_id().as_str() {
        return Err(());
    }
    let version = u32::try_from(catalogue.catalogue_version().get()).map_err(|_| ())?;
    if version != document.catalog().version() {
        return Err(());
    }
    let languages = catalogue
        .options()
        .iter()
        .map(catalogue_language_option)
        .collect::<Result<Vec<_>, _>>()?;
    if languages.is_empty() {
        return Err(());
    }
    Ok(CatalogSnapshotBody {
        snapshot_id: document.catalog().snapshot_id().as_str().to_owned(),
        version,
        generated_at: format_rfc3339_utc(document.issued_at())?,
        languages,
    })
}

fn catalogue_language_option(
    option: &language_profile::domain::catalogue::LanguageOptionRevision,
) -> Result<CatalogLanguageOptionBody, ()> {
    let roles = supported_roles(option.role_support());
    if roles.is_empty() {
        return Err(());
    }
    let native_name = option.autonym_nfc();
    Ok(CatalogLanguageOptionBody {
        option_id: option.language_option_id().canonical(),
        tag: option.bcp47_tag().as_str().to_owned(),
        base_language: option.language_subtag().as_str().to_owned(),
        script: option
            .script_subtag()
            .map(|value| value.as_str().to_owned()),
        region: option
            .region_subtag()
            .map(|value| value.as_str().to_owned()),
        direction: option.direction().as_str().to_owned(),
        supported_roles: roles,
        support_status: if option.role_support().any() {
            "supported"
        } else {
            "unsupported_for_new_selection"
        }
        .to_owned(),
        requires_explicit_script: option.requires_script_selection(),
        display_name: LocalizedCopyBody {
            message_id: option.localized_name_key().to_owned(),
            fallback_text: native_name.to_owned(),
        },
        native_name: (!native_name.is_empty()).then(|| native_name.to_owned()),
    })
}

fn supported_roles(support: RoleSupport) -> Vec<String> {
    let mut roles = Vec::new();
    if support.native() {
        roles.push("native".to_owned());
    }
    if support.learning() {
        roles.push("learning".to_owned());
    }
    if support.target() {
        roles.push("target".to_owned());
    }
    roles
}

fn language_profile_view(profile: &ActiveLanguageProfile) -> Result<LanguageProfileViewBody, ()> {
    Ok(LanguageProfileViewBody {
        account_binding_id: profile.account_binding_id().to_canonical_uuid_text(),
        language_set_id: format_uuid_bytes(&profile.language_set_id().as_bytes()),
        version: u32::try_from(profile.version().get()).map_err(|_| ())?,
        accepted_catalog_version: u32::try_from(profile.accepted_catalogue_version().get())
            .map_err(|_| ())?,
        native_language: selected_option_view(profile.native_language()),
        learning_language: selected_option_view(profile.learning_language()),
        target_languages: profile
            .target_languages()
            .iter()
            .map(selected_option_view)
            .collect(),
        updated_at: format_rfc3339_utc(profile.updated_at())?,
    })
}

fn selected_option_view(option: &SelectedLanguageOption) -> SelectedLanguageOptionViewBody {
    let native_name = option.autonym_nfc();
    SelectedLanguageOptionViewBody {
        option_id: option.option_id().canonical(),
        tag: option.bcp47_tag().to_owned(),
        script: option.script_subtag().map(str::to_owned),
        region: option.region_subtag().map(str::to_owned),
        direction: option.direction().as_str().to_owned(),
        support_status: match option.support_status() {
            CurrentSupportStatus::Supported => "supported",
            CurrentSupportStatus::UnsupportedForNewSelection => "unsupported_for_new_selection",
        }
        .to_owned(),
        display_name: LocalizedCopyBody {
            message_id: option.localized_name_key().to_owned(),
            fallback_text: native_name.to_owned(),
        },
        native_name: (!native_name.is_empty()).then(|| native_name.to_owned()),
    }
}

fn experiment_delivery_body(delivery: ExperimentDelivery) -> Result<ExperimentDeliveryBody, ()> {
    match delivery {
        ExperimentDelivery::GuidedWithoutAssignment { reason } => {
            Ok(ExperimentDeliveryBody::GuidedWithoutAssignment {
                variant: "guided",
                reason: reason.as_str(),
            })
        }
        ExperimentDelivery::Assigned {
            assignment_id,
            variant,
            assigned_at,
        } => Ok(ExperimentDeliveryBody::Assigned {
            experiment_key: LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_ID,
            experiment_version: LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION.to_string(),
            assignment_id: format_uuid_bytes(&assignment_id.as_bytes()),
            variant: assigned_variant_token(variant),
            assigned_at: format_rfc3339_utc(assigned_at)?,
        }),
    }
}

fn assigned_variant_token(variant: AssignedExperimentVariant) -> &'static str {
    match variant {
        AssignedExperimentVariant::Guided => "guided",
        AssignedExperimentVariant::Compact => "compact",
    }
}

fn timing_anchor_body(
    anchor: Option<&onboarding::application::IssuedScreenTimingAnchor>,
) -> Result<Option<TimingAnchorBody>, ()> {
    let Some(anchor) = anchor else {
        return Ok(None);
    };
    Ok(Some(TimingAnchorBody {
        anchor_id: format_uuid_bytes(&anchor.anchor_id()),
        anchored_at: format_rfc3339_utc(anchor.anchored_at())?,
        expires_at: format_rfc3339_utc(anchor.expires_at())?,
        token: anchor.token().to_owned(),
    }))
}

fn map_adult_eligibility(decision: AdultEligibilityDecision) -> AdultExperimentEligibility {
    match decision {
        AdultEligibilityDecision::Confirmed => AdultExperimentEligibility::Confirmed,
        AdultEligibilityDecision::Ineligible => AdultExperimentEligibility::Ineligible,
        AdultEligibilityDecision::Unknown => AdultExperimentEligibility::Unknown,
        AdultEligibilityDecision::Unavailable => AdultExperimentEligibility::Unavailable,
    }
}

fn required_section_body(section: &RequiredScreenSection) -> Result<RequiredSectionBody, ()> {
    Ok(match section {
        RequiredScreenSection::RoleExplanation {
            section_id,
            primary,
            fallback,
        } => RequiredSectionBody::RoleExplanation {
            section_id: section_id.as_str().to_owned(),
            primary: role_explanation_body(primary)?,
            fallback: text_notice_fallback_body(fallback)?,
        },
        RequiredScreenSection::NativeLanguageSelection {
            section_id,
            primary,
            fallback,
        } => RequiredSectionBody::NativeLanguageSelection {
            section_id: section_id.as_str().to_owned(),
            primary: language_role_selector_body(primary)?,
            fallback: native_fallback_body(fallback)?,
        },
        RequiredScreenSection::LearningLanguageSelection {
            section_id,
            primary,
            fallback,
        } => RequiredSectionBody::LearningLanguageSelection {
            section_id: section_id.as_str().to_owned(),
            primary: language_role_selector_body(primary)?,
            fallback: learning_fallback_body(fallback)?,
        },
        RequiredScreenSection::TargetLanguagesSelection {
            section_id,
            primary,
            fallback,
        } => RequiredSectionBody::TargetLanguagesSelection {
            section_id: section_id.as_str().to_owned(),
            primary: language_role_selector_body(primary)?,
            fallback: target_fallback_body(fallback)?,
        },
        RequiredScreenSection::CompactLanguageProfileSelection {
            section_id,
            primary,
            fallback,
        } => RequiredSectionBody::CompactLanguageProfileSelection {
            section_id: section_id.as_str().to_owned(),
            primary: compact_selector_body(primary)?,
            fallback: Box::new(guided_fallback_body(fallback)?),
        },
        RequiredScreenSection::LanguageProfileConfirmation {
            section_id,
            primary,
            fallback,
        } => RequiredSectionBody::LanguageProfileConfirmation {
            section_id: section_id.as_str().to_owned(),
            primary: confirmation_body(primary)?,
            fallback: profile_summary_body(fallback)?,
        },
        RequiredScreenSection::LanguageProfileSubmission {
            section_id,
            primary,
            fallback,
        } => RequiredSectionBody::LanguageProfileSubmission {
            section_id: section_id.as_str().to_owned(),
            primary: submission_body(primary)?,
            fallback: submission_fallback_body(fallback)?,
        },
    })
}

fn role_explanation_body(
    component: &RoleExplanationComponent,
) -> Result<RoleExplanationComponentBody, ()> {
    Ok(RoleExplanationComponentBody {
        component_type: "role_explanation",
        variant: "guided",
        component_id: component.component_id().as_str().to_owned(),
        heading: localized_copy_body(component.heading()),
        body: localized_copy_body(component.body()),
        advance_action: screen_action_body(component.advance_action())?,
    })
}

fn text_notice_fallback_body(
    component: &TextNoticeFallbackComponent,
) -> Result<TextNoticeFallbackComponentBody, ()> {
    Ok(TextNoticeFallbackComponentBody {
        component_type: "text_notice_fallback",
        variant: "default",
        component_id: component.component_id().as_str().to_owned(),
        heading: localized_copy_body(component.heading()),
        body: localized_copy_body(component.body()),
        advance_action: screen_action_body(component.advance_action())?,
    })
}

fn language_role_selector_body(
    component: &LanguageRoleSelectorComponent,
) -> Result<LanguageRoleSelectorComponentBody, ()> {
    Ok(LanguageRoleSelectorComponentBody {
        component_type: "language_role_selector",
        variant: "guided",
        component_id: component.component_id().as_str().to_owned(),
        role: component.role().as_str(),
        prompt: localized_copy_body(component.prompt()),
        catalog_snapshot_id: component.catalog_snapshot_id().as_str().to_owned(),
        selection_mode: match component.role() {
            onboarding::domain::screen_document::LanguageRole::Target => "multiple_up_to_five",
            _ => "single",
        },
        confirm_action: screen_action_body(component.confirm_action())?,
    })
}

fn native_fallback_body(
    component: &NativeLanguageSelectorFallbackComponent,
) -> Result<NativeFallbackComponentBody, ()> {
    Ok(NativeFallbackComponentBody {
        component_type: "native_language_selector_fallback",
        variant: "default",
        component_id: component.component_id().as_str().to_owned(),
        prompt: localized_copy_body(component.prompt()),
        catalog_snapshot_id: component.catalog_snapshot_id().as_str().to_owned(),
        confirm_action: screen_action_body(component.confirm_action())?,
    })
}

fn learning_fallback_body(
    component: &LearningLanguageSelectorFallbackComponent,
) -> Result<LearningFallbackComponentBody, ()> {
    Ok(LearningFallbackComponentBody {
        component_type: "learning_language_selector_fallback",
        variant: "default",
        component_id: component.component_id().as_str().to_owned(),
        role: "learning",
        prompt: localized_copy_body(component.prompt()),
        catalog_snapshot_id: component.catalog_snapshot_id().as_str().to_owned(),
        confirm_action: screen_action_body(component.confirm_action())?,
    })
}

fn target_fallback_body(
    component: &TargetLanguageSelectorFallbackComponent,
) -> Result<TargetFallbackComponentBody, ()> {
    Ok(TargetFallbackComponentBody {
        component_type: "target_language_selector_fallback",
        variant: "default",
        component_id: component.component_id().as_str().to_owned(),
        prompt: localized_copy_body(component.prompt()),
        catalog_snapshot_id: component.catalog_snapshot_id().as_str().to_owned(),
        max_target_languages: u32::try_from(MAX_TARGET_LANGUAGES).map_err(|_| ())?,
        confirm_action: screen_action_body(component.confirm_action())?,
    })
}

fn compact_selector_body(
    component: &CompactLanguageProfileSelectorComponent,
) -> Result<CompactSelectorComponentBody, ()> {
    Ok(CompactSelectorComponentBody {
        component_type: "compact_language_profile_selector",
        variant: "compact",
        component_id: component.component_id().as_str().to_owned(),
        heading: localized_copy_body(component.heading()),
        native_language_prompt: LocalizedCopyBody {
            message_id: "onboarding.native_language.fallback.prompt".to_owned(),
            fallback_text: "Select your native language.".to_owned(),
        },
        learning_language_prompt: LocalizedCopyBody {
            message_id: "onboarding.learning_language.fallback.prompt".to_owned(),
            fallback_text: "Select the language you are learning.".to_owned(),
        },
        target_languages_prompt: LocalizedCopyBody {
            message_id: "onboarding.target_languages.fallback.prompt".to_owned(),
            fallback_text: "Select up to five target languages.".to_owned(),
        },
        catalog_snapshot_id: component.catalog_snapshot_id().as_str().to_owned(),
        max_target_languages: u32::try_from(MAX_TARGET_LANGUAGES).map_err(|_| ())?,
        advance_action: screen_action_body(component.advance_action())?,
    })
}

fn guided_fallback_body(
    component: &GuidedLanguageProfileSelectionFallbackComponent,
) -> Result<GuidedFallbackComponentBody, ()> {
    Ok(GuidedFallbackComponentBody {
        component_type: "guided_language_profile_selection_fallback",
        variant: "guided",
        component_id: component.component_id().as_str().to_owned(),
        native_language_selector: native_fallback_body(component.native_language_selector())?,
        learning_language_selector: learning_fallback_body(component.learning_language_selector())?,
        target_languages_selector: target_fallback_body(component.target_languages_selector())?,
    })
}

fn confirmation_body(
    component: &LanguageProfileConfirmationComponent,
) -> Result<ConfirmationComponentBody, ()> {
    Ok(ConfirmationComponentBody {
        component_type: "language_profile_confirmation",
        variant: "default",
        component_id: component.component_id().as_str().to_owned(),
        heading: localized_copy_body(component.heading()),
        native_language_label: LocalizedCopyBody {
            message_id: "onboarding.language_profile_confirmation.native".to_owned(),
            fallback_text: "Native language".to_owned(),
        },
        learning_language_label: LocalizedCopyBody {
            message_id: "onboarding.language_profile_confirmation.learning".to_owned(),
            fallback_text: "Learning language".to_owned(),
        },
        target_languages_label: LocalizedCopyBody {
            message_id: "onboarding.language_profile_confirmation.targets".to_owned(),
            fallback_text: "Target languages".to_owned(),
        },
        confirm_action: screen_action_body(component.confirm_action())?,
        back_action: screen_action_body(component.back_action())?,
    })
}

fn profile_summary_body(
    component: &ProfileSummaryFallbackComponent,
) -> Result<ProfileSummaryComponentBody, ()> {
    Ok(ProfileSummaryComponentBody {
        component_type: "profile_summary_fallback",
        variant: "default",
        component_id: component.component_id().as_str().to_owned(),
        heading: localized_copy_body(component.heading()),
        confirm_action: screen_action_body(component.confirm_action())?,
        back_action: screen_action_body(component.back_action())?,
    })
}

fn submission_body(
    component: &LanguageProfileSubmissionComponent,
) -> Result<SubmissionComponentBody, ()> {
    Ok(SubmissionComponentBody {
        component_type: "language_profile_submission",
        variant: "default",
        component_id: component.component_id().as_str().to_owned(),
        heading: localized_copy_body(component.heading()),
        body: localized_copy_body(component.body()),
        submit_action: screen_action_body(component.submit_action())?,
        exit_action: screen_action_body(component.exit_action())?,
    })
}

fn submission_fallback_body(
    component: &SubmissionFallbackComponent,
) -> Result<SubmissionFallbackComponentBody, ()> {
    Ok(SubmissionFallbackComponentBody {
        component_type: "submission_fallback",
        variant: "default",
        component_id: component.component_id().as_str().to_owned(),
        body: localized_copy_body(component.body()),
        submit_action: screen_action_body(component.submit_action())?,
        exit_action: screen_action_body(component.exit_action())?,
    })
}

fn localized_copy_body(copy: &LocalizedCopy) -> LocalizedCopyBody {
    LocalizedCopyBody {
        message_id: copy.message_id().to_owned(),
        fallback_text: copy.fallback_text().to_owned(),
    }
}

fn screen_action_body(action: &ScreenAction) -> Result<ScreenActionBody, ()> {
    Ok(ScreenActionBody {
        action_id: action.action_id().as_str().to_owned(),
        action_type: action.action_type().as_str(),
        label: localized_copy_body(action.label()),
        emphasis: action.emphasis().as_str(),
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScreenDocumentBody {
    contract_major: u16,
    document_version: u32,
    schema_version: String,
    screen_document_id: String,
    operation_id: String,
    onboarding_session_id: String,
    correlation_id: String,
    account_binding_id: String,
    issued_at: String,
    expires_at: String,
    operation_expires_at: String,
    cache_until: String,
    locale: String,
    direction: String,
    allowlists: AllowlistsBody,
    catalog: CatalogSnapshotBody,
    #[serde(skip_serializing_if = "Option::is_none")]
    current_profile: Option<LanguageProfileViewBody>,
    experiment_delivery: ExperimentDeliveryBody,
    #[serde(skip_serializing_if = "Option::is_none")]
    timing_anchor: Option<TimingAnchorBody>,
    required_sections: Vec<RequiredSectionBody>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AllowlistsBody {
    version: u32,
    components: Vec<String>,
    variants: Vec<String>,
    actions: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CatalogSnapshotBody {
    snapshot_id: String,
    version: u32,
    generated_at: String,
    languages: Vec<CatalogLanguageOptionBody>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CatalogLanguageOptionBody {
    option_id: String,
    tag: String,
    base_language: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    script: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    region: Option<String>,
    direction: String,
    supported_roles: Vec<String>,
    support_status: String,
    requires_explicit_script: bool,
    display_name: LocalizedCopyBody,
    #[serde(skip_serializing_if = "Option::is_none")]
    native_name: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LanguageProfileViewBody {
    account_binding_id: String,
    language_set_id: String,
    version: u32,
    accepted_catalog_version: u32,
    native_language: SelectedLanguageOptionViewBody,
    learning_language: SelectedLanguageOptionViewBody,
    target_languages: Vec<SelectedLanguageOptionViewBody>,
    updated_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SelectedLanguageOptionViewBody {
    option_id: String,
    tag: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    script: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    region: Option<String>,
    direction: String,
    support_status: String,
    display_name: LocalizedCopyBody,
    #[serde(skip_serializing_if = "Option::is_none")]
    native_name: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LocalizedCopyBody {
    message_id: String,
    fallback_text: String,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind")]
enum ExperimentDeliveryBody {
    #[serde(rename = "guided_without_assignment", rename_all = "camelCase")]
    GuidedWithoutAssignment {
        variant: &'static str,
        reason: &'static str,
    },
    #[serde(rename = "assigned", rename_all = "camelCase")]
    Assigned {
        experiment_key: &'static str,
        experiment_version: String,
        assignment_id: String,
        variant: &'static str,
        assigned_at: String,
    },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TimingAnchorBody {
    anchor_id: String,
    anchored_at: String,
    expires_at: String,
    token: String,
}

#[derive(Debug, Serialize)]
#[serde(tag = "sectionType")]
enum RequiredSectionBody {
    #[serde(rename = "role_explanation", rename_all = "camelCase")]
    RoleExplanation {
        section_id: String,
        primary: RoleExplanationComponentBody,
        fallback: TextNoticeFallbackComponentBody,
    },
    #[serde(rename = "native_language_selection", rename_all = "camelCase")]
    NativeLanguageSelection {
        section_id: String,
        primary: LanguageRoleSelectorComponentBody,
        fallback: NativeFallbackComponentBody,
    },
    #[serde(rename = "learning_language_selection", rename_all = "camelCase")]
    LearningLanguageSelection {
        section_id: String,
        primary: LanguageRoleSelectorComponentBody,
        fallback: LearningFallbackComponentBody,
    },
    #[serde(rename = "target_languages_selection", rename_all = "camelCase")]
    TargetLanguagesSelection {
        section_id: String,
        primary: LanguageRoleSelectorComponentBody,
        fallback: TargetFallbackComponentBody,
    },
    #[serde(
        rename = "compact_language_profile_selection",
        rename_all = "camelCase"
    )]
    CompactLanguageProfileSelection {
        section_id: String,
        primary: CompactSelectorComponentBody,
        fallback: Box<GuidedFallbackComponentBody>,
    },
    #[serde(rename = "language_profile_confirmation", rename_all = "camelCase")]
    LanguageProfileConfirmation {
        section_id: String,
        primary: ConfirmationComponentBody,
        fallback: ProfileSummaryComponentBody,
    },
    #[serde(rename = "language_profile_submission", rename_all = "camelCase")]
    LanguageProfileSubmission {
        section_id: String,
        primary: SubmissionComponentBody,
        fallback: SubmissionFallbackComponentBody,
    },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RoleExplanationComponentBody {
    component_type: &'static str,
    variant: &'static str,
    component_id: String,
    heading: LocalizedCopyBody,
    body: LocalizedCopyBody,
    advance_action: ScreenActionBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TextNoticeFallbackComponentBody {
    component_type: &'static str,
    variant: &'static str,
    component_id: String,
    heading: LocalizedCopyBody,
    body: LocalizedCopyBody,
    advance_action: ScreenActionBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LanguageRoleSelectorComponentBody {
    component_type: &'static str,
    variant: &'static str,
    component_id: String,
    role: &'static str,
    prompt: LocalizedCopyBody,
    catalog_snapshot_id: String,
    selection_mode: &'static str,
    confirm_action: ScreenActionBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct NativeFallbackComponentBody {
    component_type: &'static str,
    variant: &'static str,
    component_id: String,
    prompt: LocalizedCopyBody,
    catalog_snapshot_id: String,
    confirm_action: ScreenActionBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LearningFallbackComponentBody {
    component_type: &'static str,
    variant: &'static str,
    component_id: String,
    role: &'static str,
    prompt: LocalizedCopyBody,
    catalog_snapshot_id: String,
    confirm_action: ScreenActionBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TargetFallbackComponentBody {
    component_type: &'static str,
    variant: &'static str,
    component_id: String,
    prompt: LocalizedCopyBody,
    catalog_snapshot_id: String,
    max_target_languages: u32,
    confirm_action: ScreenActionBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CompactSelectorComponentBody {
    component_type: &'static str,
    variant: &'static str,
    component_id: String,
    heading: LocalizedCopyBody,
    native_language_prompt: LocalizedCopyBody,
    learning_language_prompt: LocalizedCopyBody,
    target_languages_prompt: LocalizedCopyBody,
    catalog_snapshot_id: String,
    max_target_languages: u32,
    advance_action: ScreenActionBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GuidedFallbackComponentBody {
    component_type: &'static str,
    variant: &'static str,
    component_id: String,
    native_language_selector: NativeFallbackComponentBody,
    learning_language_selector: LearningFallbackComponentBody,
    target_languages_selector: TargetFallbackComponentBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfirmationComponentBody {
    component_type: &'static str,
    variant: &'static str,
    component_id: String,
    heading: LocalizedCopyBody,
    native_language_label: LocalizedCopyBody,
    learning_language_label: LocalizedCopyBody,
    target_languages_label: LocalizedCopyBody,
    confirm_action: ScreenActionBody,
    back_action: ScreenActionBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileSummaryComponentBody {
    component_type: &'static str,
    variant: &'static str,
    component_id: String,
    heading: LocalizedCopyBody,
    confirm_action: ScreenActionBody,
    back_action: ScreenActionBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SubmissionComponentBody {
    component_type: &'static str,
    variant: &'static str,
    component_id: String,
    heading: LocalizedCopyBody,
    body: LocalizedCopyBody,
    submit_action: ScreenActionBody,
    exit_action: ScreenActionBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SubmissionFallbackComponentBody {
    component_type: &'static str,
    variant: &'static str,
    component_id: String,
    body: LocalizedCopyBody,
    submit_action: ScreenActionBody,
    exit_action: ScreenActionBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScreenActionBody {
    action_id: String,
    action_type: &'static str,
    label: LocalizedCopyBody,
    emphasis: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScreenCompatibilityUnavailableBody {
    code: &'static str,
    message_id: &'static str,
    correlation_id: String,
    screen_document_id: String,
    onboarding_session_id: String,
    context: NonRetryableContext,
}

#[derive(Debug, Serialize)]
struct NonRetryableContext {
    retryable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiErrorBody<'a> {
    code: &'a str,
    message_id: &'a str,
    correlation_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    context: Option<ApiErrorContextBody>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiErrorContextBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    max_allowed: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    operation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retryable: Option<bool>,
}

fn parse_uuid_bytes(value: &str) -> Option<[u8; 16]> {
    let bytes = value.as_bytes();
    if bytes.len() != 36
        || bytes[8] != b'-'
        || bytes[13] != b'-'
        || bytes[18] != b'-'
        || bytes[23] != b'-'
    {
        return None;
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
            b'A'..=b'F' => byte - b'A' + 10,
            _ => return None,
        };
        if let Some(first) = high.take() {
            decoded[output] = (first << 4) | nibble;
            output += 1;
        } else {
            high = Some(nibble);
        }
    }
    if output != decoded.len() || high.is_some() {
        return None;
    }
    Some(decoded)
}

fn format_uuid_bytes(bytes: &[u8; 16]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-\
         {:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

fn format_rfc3339_utc(instant: ServerInstant) -> Result<String, ()> {
    let micros = instant.as_unix_micros();
    if micros < 0 {
        return Err(());
    }
    let seconds = micros / 1_000_000;
    let subsec_micros = u32::try_from(micros % 1_000_000).map_err(|_| ())?;
    let days = seconds / 86_400;
    let tod = u32::try_from(seconds % 86_400).map_err(|_| ())?;
    let (year, month, day) = civil_from_unix_days(days)?;
    let hour = tod / 3_600;
    let minute = (tod % 3_600) / 60;
    let second = tod % 60;
    if subsec_micros == 0 {
        Ok(format!(
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
        ))
    } else {
        Ok(format!(
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{subsec_micros:06}Z"
        ))
    }
}

fn civil_from_unix_days(days: i64) -> Result<(i32, u32, u32), ()> {
    let z = days.checked_add(719_468).ok_or(())?;
    let era = if z >= 0 {
        z
    } else {
        z.checked_sub(146_096).ok_or(())?
    } / 146_097;
    let doe = u32::try_from(z - era * 146_097).map_err(|_| ())?;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = i32::try_from(i64::from(yoe) + era * 400).map_err(|_| ())?;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year.checked_add(i32::from(month <= 2)).ok_or(())?;
    Ok((year, month, day))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use http_body_util::BodyExt;
    use language_profile::application::ports::catalogue_repository::{
        CataloguePublicationResult, CatalogueRepository, CatalogueRepositoryError,
    };
    use language_profile::application::ports::profile_audit::{
        AppendProfileAuditRecord, ProfileAudit, ProfileAuditAppended, ProfileAuditError,
    };
    use language_profile::application::{
        AuthorizeProfileOperation, LanguageProfileReadRepository,
        LanguageProfileReadRepositoryError, LanguageSetId, PersistedProfileOperationAuthorization,
        ProfileAuditPolicy, ProfileHeadBinding, ProfileHeadRepository, ProfileHeadRepositoryError,
        ProfileOperationAuthorizationRepository, ProfileOperationAuthorizationRepositoryError,
        ProfileOperationAuthorizationStatus, ReadCatalogue, ReadLanguageProfile,
        StoredActiveLanguageProfile, StoredImmutableLanguageSet,
    };
    use language_profile::domain::catalogue::{
        CatalogueInput, CatalogueVersion, LanguageOptionId, LanguageOptionInput, RoleSupport,
        ValidatedCatalogue,
    };
    use language_profile::domain::language_set::LanguageSetVersion;
    use onboarding::application::OnboardingAuditPolicy;
    use onboarding::application::create_or_resume_screen_resolution::{
        CreateOrResumeScreenResolution, NewDraftScreenResolution, OnboardingSessionId,
        ScreenCorrelationId, ScreenDocumentId, ScreenResolutionRepository,
        ScreenResolutionRepositoryError, ScreenResolutionState, StoredIssuedDocument,
        StoredScreenResolution,
    };
    use onboarding::application::finalize_screen_resolution::{
        FinalizeScreenResolution, FinalizeScreenResolutionRepository,
        IssuedScreenResolutionFinalization,
    };
    use onboarding::application::ports::onboarding_audit::{
        AppendOnboardingAuditRecord, OnboardingAudit, OnboardingAuditAppended, OnboardingAuditError,
    };
    use onboarding::application::ports::{
        ExperimentAssignment, ExperimentAssignmentRepository, ExperimentAssignmentRepositoryError,
        ExperimentConfiguration, ExperimentConfigurationRepository,
        ExperimentConfigurationRepositoryError, FeatureConfiguration,
        FeatureConfigurationRepository, FeatureConfigurationRepositoryError,
        FeatureConfigurationVersion, FeatureDefaultBehavior, LanguageProfileOnboardingFeatureKey,
        PersistExperimentAssignment, PersistExperimentAssignmentOutcome,
    };
    use onboarding::application::record_compatibility_failure::{
        CompatibilityUnavailableFinalization, RecordCompatibilityFailure,
        RecordCompatibilityFailureRepository,
    };
    use onboarding::application::{AssignExperiment, RejectingTimingAnchorIssuer};
    use onboarding::domain::screen_document::{
        CONTRACT_MAJOR, ScreenDocumentId as DomainScreenDocumentId,
    };
    use shared_kernel::{AccountBindingId, ProductUserId};

    const CORRELATION: &str = "00000000-0000-4000-8000-000000000001";
    const OPERATION: &str = "00000000-0000-4000-8000-000000000003";
    const NATIVE_ID: &str = "10000000-0000-4000-8000-000000000001";
    const LEARNING_ID: &str = "20000000-0000-4000-8000-000000000002";
    const TARGET_ID: &str = "30000000-0000-4000-8000-000000000003";
    const NOW_MICROS: i64 = 1_700_000_000_000_000;
    const OPERATION_LIFETIME_MICROS: i64 = 7 * 24 * 60 * 60 * 1_000_000;

    fn correlation() -> RequestCorrelationId {
        RequestCorrelationId::new(CORRELATION.to_owned()).expect("correlation")
    }

    async fn body_json(response: Response) -> (StatusCode, serde_json::Value) {
        let status = response.status();
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        (status, serde_json::from_slice(&bytes).expect("json"))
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

    fn binding(seed: u8) -> AccountBindingId {
        AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(seed)).expect("v4 binding")
    }

    fn valid_resolve_json() -> serde_json::Value {
        serde_json::json!({
            "operationId": OPERATION,
            "capabilities": {
                "contractMajor": 1,
                "platform": "web",
                "applicationVersion": "0.0.0-fixture",
                "requestedPresentationLocale": "en",
                "documentSchemaVersions": ["1"],
                "supportedComponents": [
                    "role_explanation",
                    "text_notice_fallback",
                    "language_role_selector",
                    "native_language_selector_fallback",
                    "learning_language_selector_fallback",
                    "target_language_selector_fallback",
                    "language_profile_confirmation",
                    "profile_summary_fallback",
                    "language_profile_submission",
                    "submission_fallback"
                ],
                "supportedActions": [
                    "advance",
                    "go_back",
                    "confirm_role",
                    "submit_language_profile",
                    "exit_onboarding"
                ],
                "supportedVariants": ["default", "guided"],
                "supportedLocales": ["en"]
            }
        })
    }

    struct MemoryResolutions {
        rows: Mutex<HashMap<[u8; 16], StoredScreenResolution>>,
        shared_audit: Mutex<Option<Arc<RecordingOnboardingAudit>>>,
    }

    impl MemoryResolutions {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                rows: Mutex::new(HashMap::new()),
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
            let mut rows = self.rows.lock().expect("rows");
            let Some((operation_bytes, stored)) = rows
                .iter()
                .find(|(_, stored)| stored.document_id() == issued.document_id())
                .map(|(key, stored)| (*key, stored.clone()))
            else {
                return Err(ScreenResolutionRepositoryError::Conflict);
            };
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
            let mut rows = self.rows.lock().expect("rows");
            let Some((operation_bytes, stored)) = rows
                .iter()
                .find(|(_, stored)| stored.document_id() == failure.document_id())
                .map(|(key, stored)| (*key, stored.clone()))
            else {
                return Err(ScreenResolutionRepositoryError::Conflict);
            };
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
    }

    impl FakeFeatures {
        fn new(
            result: Result<Option<FeatureConfiguration>, FeatureConfigurationRepositoryError>,
        ) -> Arc<Self> {
            Arc::new(Self {
                result: Mutex::new(result),
            })
        }
    }

    #[async_trait]
    impl FeatureConfigurationRepository for FakeFeatures {
        async fn load_language_profile_onboarding_feature(
            &self,
        ) -> Result<Option<FeatureConfiguration>, FeatureConfigurationRepositoryError> {
            self.result.lock().expect("feature result").clone()
        }
    }

    struct FakeExperiments;

    #[async_trait]
    impl ExperimentConfigurationRepository for FakeExperiments {
        async fn load_language_profile_onboarding_experiment(
            &self,
        ) -> Result<Option<ExperimentConfiguration>, ExperimentConfigurationRepositoryError>
        {
            Ok(None)
        }
    }

    struct EmptyAssignments;

    #[async_trait]
    impl ExperimentAssignmentRepository for EmptyAssignments {
        async fn load_language_profile_onboarding_assignment(
            &self,
            _product_user_id: ProductUserId,
        ) -> Result<Option<ExperimentAssignment>, ExperimentAssignmentRepositoryError> {
            Ok(None)
        }

        async fn persist_language_profile_onboarding_assignment(
            &self,
            _command: PersistExperimentAssignment,
        ) -> Result<PersistExperimentAssignmentOutcome, ExperimentAssignmentRepositoryError>
        {
            Err(ExperimentAssignmentRepositoryError::Unavailable)
        }
    }

    struct FakeProfiles {
        result:
            Mutex<Result<Option<StoredActiveLanguageProfile>, LanguageProfileReadRepositoryError>>,
    }

    #[async_trait]
    impl LanguageProfileReadRepository for FakeProfiles {
        async fn load_active_language_profile(
            &self,
            _product_user_id: ProductUserId,
        ) -> Result<Option<StoredActiveLanguageProfile>, LanguageProfileReadRepositoryError>
        {
            self.result.lock().expect("profile result").clone()
        }
    }

    struct FakeCatalogues {
        active: Mutex<Result<Option<ValidatedCatalogue>, CatalogueRepositoryError>>,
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
    }

    #[async_trait]
    impl ProfileHeadRepository for FakeHeads {
        async fn create_or_read_binding(
            &self,
            _product_user_id: ProductUserId,
        ) -> Result<ProfileHeadBinding, ProfileHeadRepositoryError> {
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
            _command: &language_profile::application::AuthorizeProfileOperationCommand,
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

    struct Harness {
        workflow: ResolveOnboardingScreen,
        operations: Arc<FakeOperations>,
    }

    fn harness(
        feature: Result<Option<FeatureConfiguration>, FeatureConfigurationRepositoryError>,
        profile: Option<StoredActiveLanguageProfile>,
        authorize_binding: AccountBindingId,
    ) -> Harness {
        harness_with_catalogue(feature, profile, authorize_binding, catalogue())
    }

    fn harness_with_catalogue(
        feature: Result<Option<FeatureConfiguration>, FeatureConfigurationRepositoryError>,
        profile: Option<StoredActiveLanguageProfile>,
        authorize_binding: AccountBindingId,
        active_catalogue: ValidatedCatalogue,
    ) -> Harness {
        let resolutions = MemoryResolutions::new();
        let onboarding_audit = RecordingOnboardingAudit::new();
        *resolutions.shared_audit.lock().expect("shared audit") = Some(onboarding_audit.clone());
        let features = FakeFeatures::new(feature);
        let catalogues = Arc::new(FakeCatalogues {
            active: Mutex::new(Ok(Some(active_catalogue))),
        });
        let profiles = Arc::new(FakeProfiles {
            result: Mutex::new(Ok(profile)),
        });
        let heads = Arc::new(FakeHeads {
            binding: authorize_binding,
        });
        let operations = Arc::new(FakeOperations {
            binding: authorize_binding,
            calls: Mutex::new(0),
        });
        let experiments = Arc::new(FakeExperiments);
        let audit_policy =
            OnboardingAuditPolicy::new(onboarding_audit, "onboarding-audit-v1").expect("policy");
        let workflow = ResolveOnboardingScreen::new(
            features,
            experiments.clone(),
            CreateOrResumeScreenResolution::new(resolutions.clone()),
            FinalizeScreenResolution::new(resolutions.clone()),
            RecordCompatibilityFailure::new(resolutions, audit_policy.clone()),
            AssignExperiment::new(
                Arc::new(EmptyAssignments),
                experiments,
                audit_policy.clone(),
            ),
            Arc::new(RejectingTimingAnchorIssuer),
            audit_policy,
            ReadLanguageProfile::new(profiles, catalogues.clone()),
            ReadCatalogue::new(catalogues),
            AuthorizeProfileOperation::new(
                heads,
                operations.clone(),
                ProfileAuditPolicy::new(Arc::new(RecordingProfileAudit), "profile-audit-v1")
                    .expect("profile audit"),
            ),
        );
        Harness {
            workflow,
            operations,
        }
    }

    #[test]
    fn resolve_route_is_exposed_on_the_module() {
        let _: fn(OnboardingScreenRouteState) -> Router = onboarding_screen_routes;
    }

    #[test]
    fn request_rejects_client_supplied_account_binding_id() {
        let mut json = valid_resolve_json();
        json["accountBindingId"] = serde_json::json!("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
        assert!(matches!(
            parse_resolve_request(json),
            Err(ResolveRequestError::SchemaRejected)
        ));
    }

    #[test]
    fn request_rejects_undeclared_properties() {
        let mut json = valid_resolve_json();
        json["notInContract"] = serde_json::json!(true);
        assert!(matches!(
            parse_resolve_request(json),
            Err(ResolveRequestError::SchemaRejected)
        ));
    }

    #[tokio::test]
    async fn missing_principal_fails_closed() {
        let (status, body) = body_json(authentication_required(&correlation())).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["code"], "authentication_required");
    }

    #[tokio::test]
    async fn conflict_union_is_account_access_unavailable_or_operation_identifier_reused() {
        let (status, body) = body_json(map_resolve_error(
            ResolveOnboardingScreenError::AccountAccessUnavailable,
            &correlation(),
            OPERATION,
        ))
        .await;
        let (shared_status, shared_body) =
            body_json(account_access_unavailable_error_response(&correlation())).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(status, shared_status);
        assert_eq!(body, shared_body);
        assert_eq!(body["code"], "account_access_unavailable");
        assert_eq!(body["context"]["retryable"], false);

        let (status, body) = body_json(map_resolve_error(
            ResolveOnboardingScreenError::OperationIdentifierReused,
            &correlation(),
            OPERATION,
        ))
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code"], "operation_identifier_reused");
        assert_eq!(body["context"]["operationId"], OPERATION);
        assert!(body.get("productUserId").is_none());
    }

    #[tokio::test]
    async fn compatibility_unavailable_returns_406_ids_without_binding() {
        let unavailable = CompatibilityUnavailable::record(
            DomainScreenDocumentId::from_bytes(uuid_bytes(0x41)),
            onboarding::domain::screen_document::OnboardingSessionId::from_bytes(uuid_bytes(0x31)),
            onboarding::domain::screen_document::CorrelationId::from_bytes(uuid_bytes(0x51)),
        );
        let (status, body) = body_json(compatibility_unavailable_response(unavailable)).await;
        assert_eq!(status, StatusCode::NOT_ACCEPTABLE);
        assert_eq!(body["code"], "screen_compatibility_unavailable");
        assert_eq!(body["messageId"], "error.screen_compatibility_unavailable");
        assert_eq!(
            body["screenDocumentId"],
            format_uuid_bytes(&uuid_bytes(0x41))
        );
        assert_eq!(
            body["onboardingSessionId"],
            format_uuid_bytes(&uuid_bytes(0x31))
        );
        assert_eq!(body["correlationId"], format_uuid_bytes(&uuid_bytes(0x51)));
        assert_eq!(body["context"]["retryable"], false);
        let serialized = body.to_string().to_lowercase();
        assert!(!serialized.contains("accountbindingid"));
        assert!(!serialized.contains("productuserid"));
        assert!(!serialized.contains("binding"));
    }

    #[tokio::test]
    async fn compatible_resolve_returns_typespec_semantic_screen_without_owner() {
        let account_binding = binding(0x61);
        let harness = harness(Ok(Some(enabled_feature())), None, account_binding);
        let request = parse_resolve_request(valid_resolve_json()).expect("request");
        let (status, body) = body_json(
            dispatch_resolve(
                &harness.workflow,
                owner(),
                AdultExperimentEligibility::Unknown,
                request,
                &correlation(),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["contractMajor"], CONTRACT_MAJOR);
        assert_eq!(
            body["accountBindingId"],
            account_binding.to_canonical_uuid_text()
        );
        assert!(body.get("currentProfile").is_none());
        assert_eq!(
            body["experimentDelivery"]["kind"],
            "guided_without_assignment"
        );
        assert_eq!(body["experimentDelivery"]["reason"], "experiment_inactive");
        assert!(
            body["catalog"]["languages"]
                .as_array()
                .expect("languages")
                .len()
                >= 3
        );
        assert_eq!(
            body["requiredSections"][0]["sectionType"],
            "role_explanation"
        );
        assert!(body.get("productUserId").is_none());
        assert!(body.get("timingAnchor").is_none());
        let serialized = body.to_string();
        assert!(!serialized.contains("productUserId"));
        assert!(!serialized.contains("11111111"));
        assert!(serde_json::to_vec(&body).expect("serialize").len() <= SCREEN_DOCUMENT_MAX_BYTES);
        assert_eq!(*harness.operations.calls.lock().expect("authorize"), 1);
    }

    #[tokio::test]
    async fn embedded_catalogue_snapshot_lists_the_three_language_tags_all_supported() {
        use language_profile::interface::catalogue_source::{
            approved_source_bytes, parse_source_bytes,
        };
        let embedded = ValidatedCatalogue::try_from_input(
            parse_source_bytes(approved_source_bytes()).expect("embedded source"),
        )
        .expect("embedded catalogue");
        let account_binding = binding(0x61);
        let harness =
            harness_with_catalogue(Ok(Some(enabled_feature())), None, account_binding, embedded);
        let request = parse_resolve_request(valid_resolve_json()).expect("request");
        let (status, body) = body_json(
            dispatch_resolve(
                &harness.workflow,
                owner(),
                AdultExperimentEligibility::Unknown,
                request,
                &correlation(),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let languages = body["catalog"]["languages"].as_array().expect("languages");
        let mut tags: Vec<&str> = languages
            .iter()
            .map(|language| language["tag"].as_str().expect("tag"))
            .collect();
        tags.sort_unstable();
        assert_eq!(tags, ["en", "ru", "sr", "sr-Cyrl", "sr-Latn"]);
        for language in languages {
            assert_eq!(language["supportStatus"], "supported", "{language}");
        }
    }

    #[tokio::test]
    async fn matching_profile_is_embedded_when_bindings_equal() {
        let account_binding = binding(0x61);
        let harness = harness(
            Ok(Some(enabled_feature())),
            Some(stored_profile(account_binding)),
            account_binding,
        );
        let request = parse_resolve_request(valid_resolve_json()).expect("request");
        let (status, body) = body_json(
            dispatch_resolve(
                &harness.workflow,
                owner(),
                AdultExperimentEligibility::Unknown,
                request,
                &correlation(),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body["currentProfile"]["accountBindingId"],
            account_binding.to_canonical_uuid_text()
        );
        assert_eq!(
            body["accountBindingId"],
            body["currentProfile"]["accountBindingId"]
        );
        assert_eq!(body["experimentDelivery"]["reason"], "existing_profile");
    }

    #[tokio::test]
    async fn incompatible_capabilities_return_406_without_authorization() {
        let harness = harness(Ok(Some(enabled_feature())), None, binding(0x61));
        let mut json = valid_resolve_json();
        json["capabilities"]["documentSchemaVersions"] = serde_json::json!(["2"]);
        let request = parse_resolve_request(json).expect("request");
        let (status, body) = body_json(
            dispatch_resolve(
                &harness.workflow,
                owner(),
                AdultExperimentEligibility::Unknown,
                request,
                &correlation(),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_ACCEPTABLE);
        assert_eq!(body["code"], "screen_compatibility_unavailable");
        assert_eq!(
            body["screenDocumentId"],
            format_uuid_bytes(&uuid_bytes(0x41))
        );
        assert_eq!(
            body["onboardingSessionId"],
            format_uuid_bytes(&uuid_bytes(0x31))
        );
        assert_eq!(*harness.operations.calls.lock().expect("authorize"), 0);
        let serialized = body.to_string().to_lowercase();
        assert!(!serialized.contains("accountbindingid"));
    }

    #[tokio::test]
    async fn changed_capabilities_are_409_operation_identifier_reused() {
        let harness = harness(Ok(Some(enabled_feature())), None, binding(0x61));
        let first = parse_resolve_request(valid_resolve_json()).expect("first");
        dispatch_resolve(
            &harness.workflow,
            owner(),
            AdultExperimentEligibility::Unknown,
            first,
            &correlation(),
        )
        .await;
        let mut json = valid_resolve_json();
        json["capabilities"]["documentSchemaVersions"] = serde_json::json!(["2"]);
        let second = parse_resolve_request(json).expect("second");
        let (status, body) = body_json(
            dispatch_resolve(
                &harness.workflow,
                owner(),
                AdultExperimentEligibility::Unknown,
                second,
                &correlation(),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code"], "operation_identifier_reused");
        assert_eq!(body["context"]["operationId"], OPERATION);
    }

    #[tokio::test]
    async fn feature_disabled_is_non_enumerating_not_found() {
        let harness = harness(Ok(Some(disabled_feature())), None, binding(0x61));
        let request = parse_resolve_request(valid_resolve_json()).expect("request");
        let (status, body) = body_json(
            dispatch_resolve(
                &harness.workflow,
                owner(),
                AdultExperimentEligibility::Unknown,
                request,
                &correlation(),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["code"], "resource_not_found");
        assert_eq!(*harness.operations.calls.lock().expect("authorize"), 0);
    }

    #[tokio::test]
    async fn mismatched_profile_binding_uses_shared_409() {
        let harness = harness(
            Ok(Some(enabled_feature())),
            Some(stored_profile(binding(0x71))),
            binding(0x61),
        );
        let request = parse_resolve_request(valid_resolve_json()).expect("request");
        let (status, body) = body_json(
            dispatch_resolve(
                &harness.workflow,
                owner(),
                AdultExperimentEligibility::Unknown,
                request,
                &correlation(),
            )
            .await,
        )
        .await;
        let (shared_status, shared_body) =
            body_json(account_access_unavailable_error_response(&correlation())).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(status, shared_status);
        assert_eq!(body, shared_body);
    }

    #[test]
    fn architecture_semantic_screen_bytes_at_256_kib_are_issued() {
        assert!(bounded_screen_document_bytes(vec![b'x'; SCREEN_DOCUMENT_MAX_BYTES]).is_ok());
    }

    #[test]
    fn architecture_semantic_screen_bytes_over_256_kib_are_rejected() {
        assert!(matches!(
            bounded_screen_document_bytes(vec![b'x'; SCREEN_DOCUMENT_MAX_BYTES + 1]),
            Err(ScreenDocumentLimitError::Oversized)
        ));
    }

    #[tokio::test]
    async fn architecture_oversized_semantic_screen_is_typespec_413_without_document_body() {
        let error = bounded_screen_document_bytes(vec![b'x'; SCREEN_DOCUMENT_MAX_BYTES + 1])
            .expect_err("rejected");
        assert_eq!(error, ScreenDocumentLimitError::Oversized);
        let (status, body) = body_json(screen_document_limit_exceeded(&correlation())).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(body["code"], "input_limit_exceeded");
        assert_eq!(body["messageId"], "error.input_limit_exceeded");
        assert_eq!(body["correlationId"], CORRELATION);
        assert_eq!(body["context"]["maxAllowed"], 256 * 1024);
        assert_eq!(body["context"]["retryable"], false);
        assert!(body.get("accountBindingId").is_none());
        assert!(body.get("requiredSections").is_none());
        assert!(!body.to_string().contains("accountBindingId"));
    }
}
