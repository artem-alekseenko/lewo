//! Language-profile HTTP adapter (T108, T136, T137).
//!
//! Exposes TypeSpec `GET /api/v1/language-profile` and
//! `POST /api/v1/language-profile/mutations`. Profile work goes only through
//! [`ReadLanguageProfile`] and [`MutateLanguageProfile`]. Ownership is derived from
//! the authenticated principal via [`ResolveProductUser`] (FR-AUTH-010). Mutation
//! bodies are capped at 64 KiB before JSON deserialization (FR-SEC-002). Guided
//! routes reject JWT/bearer Authorization fields over 16 KiB before handlers run.

use std::fmt;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::DefaultBodyLimit;
use axum::extract::rejection::{BytesRejection, FailedToBufferBody};
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::http::header::{self, HeaderMap};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use identity_access::application::ResolveProductUser;
use identity_access::application::ports::{
    IdentityAuditCorrelationId, IdentityResolutionApplicationError, VerifiedExternalPrincipal,
};
use language_profile::application::{
    ActiveLanguageProfile, CurrentSupportStatus, MutateLanguageProfile,
    MutateLanguageProfileCommand, MutateLanguageProfileError, MutateLanguageProfileResult,
    OnboardingSessionId, ProfileCorrelationId, ProfileMutationRejection, ProfileOperationId,
    ReadLanguageProfile, ReadLanguageProfileError, ScreenDocumentId, SelectedLanguageOption,
};
use language_profile::domain::catalogue::LanguageOptionId;
use language_profile::domain::language_set::MAX_TARGET_LANGUAGES;
use serde::{Deserialize, Serialize};
use shared_kernel::{ProductUserId, ServerInstant};

use crate::config::settings::DEFAULT_PROFILE_MUTATION_MAX_BYTES;
use crate::http::auth_middleware::reject_oversized_bearer;
use crate::http::error_envelope::{
    CorrelationIdProvider, RequestCorrelationId, api_error_response,
};
use crate::http::error_map::{
    account_access_unavailable_error_response, resolve_product_user_error_response,
};
use crate::observability::{ObservabilitySignals, instrument_http};

/// FR-SEC-002: profile mutation bodies MUST be at most 64 KiB.
const PROFILE_MUTATION_MAX_BYTES: usize = DEFAULT_PROFILE_MUTATION_MAX_BYTES as usize;

/// Wired profile routes plus owner resolution for one process.
#[derive(Clone)]
pub struct LanguageProfileRouteState {
    resolve_product_user: ResolveProductUser,
    read_language_profile: ReadLanguageProfile,
    mutate_language_profile: MutateLanguageProfile,
    correlation_ids: Arc<dyn CorrelationIdProvider>,
}

impl LanguageProfileRouteState {
    #[must_use]
    pub fn new(
        resolve_product_user: ResolveProductUser,
        read_language_profile: ReadLanguageProfile,
        mutate_language_profile: MutateLanguageProfile,
        correlation_ids: Arc<dyn CorrelationIdProvider>,
    ) -> Self {
        Self {
            resolve_product_user,
            read_language_profile,
            mutate_language_profile,
            correlation_ids,
        }
    }
}

impl fmt::Debug for LanguageProfileRouteState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LanguageProfileRouteState")
            .field("resolve_product_user", &"ResolveProductUser(REDACTED)")
            .field("read_language_profile", &"ReadLanguageProfile")
            .field("mutate_language_profile", &"MutateLanguageProfile")
            .field("correlation_ids", &self.correlation_ids)
            .finish()
    }
}

/// TypeSpec `getLanguageProfile` and `mutateLanguageProfile` routes.
pub fn language_profile_routes(state: LanguageProfileRouteState) -> Router {
    Router::new()
        .route("/api/v1/language-profile", get(get_language_profile))
        .route(
            "/api/v1/language-profile/mutations",
            post(mutate_language_profile).layer(DefaultBodyLimit::max(PROFILE_MUTATION_MAX_BYTES)),
        )
        .with_state(state)
        .layer(middleware::from_fn(reject_oversized_bearer))
        .layer(middleware::from_fn(instrument_http))
}

async fn get_language_profile(
    State(state): State<LanguageProfileRouteState>,
    principal: Option<Extension<VerifiedExternalPrincipal>>,
    correlation: Option<Extension<RequestCorrelationId>>,
) -> Response {
    let correlation_id = request_correlation_id(correlation, &state);
    let Some(Extension(principal)) = principal else {
        return authentication_required(&correlation_id);
    };
    match resolve_owner(&state, &principal, &correlation_id).await {
        Ok(owner) => dispatch_read(&state.read_language_profile, owner, &correlation_id).await,
        Err(error) => resolve_product_user_error_response(error, &correlation_id),
    }
}

async fn mutate_language_profile(
    State(state): State<LanguageProfileRouteState>,
    principal: Option<Extension<VerifiedExternalPrincipal>>,
    correlation: Option<Extension<RequestCorrelationId>>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let correlation_id = request_correlation_id(correlation, &state);
    let bytes = match mutation_request_bytes(body) {
        Ok(bytes) => bytes,
        Err(error) => return error.into_response_for(&correlation_id),
    };
    let Some(Extension(principal)) = principal else {
        return authentication_required(&correlation_id);
    };
    if !has_json_content_type(&headers) {
        return MutationRequestError::SchemaRejected.into_response_for(&correlation_id);
    }
    let body = match decode_mutation_request_bytes(&bytes) {
        Ok(body) => body,
        Err(error) => return error.into_response_for(&correlation_id),
    };
    let owner = match resolve_owner(&state, &principal, &correlation_id).await {
        Ok(owner) => owner,
        Err(error) => return resolve_product_user_error_response(error, &correlation_id),
    };
    dispatch_mutate(&state.mutate_language_profile, owner, body, &correlation_id).await
}

async fn resolve_owner(
    state: &LanguageProfileRouteState,
    principal: &VerifiedExternalPrincipal,
    correlation_id: &RequestCorrelationId,
) -> Result<ProductUserId, IdentityResolutionApplicationError> {
    state
        .resolve_product_user
        .resolve(
            principal.external_identity(),
            identity_audit_correlation(correlation_id),
        )
        .await
        .map(|resolved| resolved.product_user().id())
}

async fn dispatch_read(
    read_language_profile: &ReadLanguageProfile,
    owner: ProductUserId,
    correlation_id: &RequestCorrelationId,
) -> Response {
    match read_language_profile.read(owner).await {
        Ok(profile) => match language_profile_view(&profile) {
            Ok(view) => {
                ObservabilitySignals::process().record_profile_read("ok", correlation_id.as_str());
                (StatusCode::OK, Json(view)).into_response()
            }
            Err(()) => infrastructure_unavailable(correlation_id),
        },
        Err(error) => map_read_error(error, correlation_id),
    }
}

async fn dispatch_mutate(
    mutate_language_profile: &MutateLanguageProfile,
    owner: ProductUserId,
    body: ProfileMutationRequestBody,
    correlation_id: &RequestCorrelationId,
) -> Response {
    let observed_version = body.observed_version;
    let operation_id_text = body.operation_id.clone();
    let command = match mutate_command(owner, body) {
        Ok(command) => command,
        Err(response) => return response.into_response_for(correlation_id),
    };
    match mutate_language_profile.mutate(command).await {
        Ok(result) => match mutation_result_body(&result, &operation_id_text) {
            Ok(body) => {
                ObservabilitySignals::process()
                    .record_profile_mutate_success(&result, correlation_id.as_str());
                (StatusCode::OK, Json(body)).into_response()
            }
            Err(()) => infrastructure_unavailable(correlation_id),
        },
        Err(error) => map_mutate_error(
            error,
            correlation_id,
            Some(operation_id_text.as_str()),
            observed_version,
        ),
    }
}

fn request_correlation_id(
    correlation: Option<Extension<RequestCorrelationId>>,
    state: &LanguageProfileRouteState,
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

fn map_read_error(
    error: ReadLanguageProfileError,
    correlation_id: &RequestCorrelationId,
) -> Response {
    ObservabilitySignals::process().record_profile_read_error(&error, correlation_id.as_str());
    match error {
        ReadLanguageProfileError::ResourceNotFound => api_error_response(
            StatusCode::NOT_FOUND,
            "resource_not_found",
            "error.resource_not_found",
            correlation_id,
        ),
        ReadLanguageProfileError::Unavailable
        | ReadLanguageProfileError::CatalogueUnavailable
        | ReadLanguageProfileError::CorruptStoredState => {
            infrastructure_unavailable(correlation_id)
        }
    }
}

fn map_mutate_error(
    error: MutateLanguageProfileError,
    correlation_id: &RequestCorrelationId,
    operation_id: Option<&str>,
    observed_version: Option<u32>,
) -> Response {
    ObservabilitySignals::process().record_profile_mutate_error(&error, correlation_id.as_str());
    match error {
        MutateLanguageProfileError::AccountAccessUnavailable => {
            account_access_unavailable_error_response(correlation_id)
        }
        MutateLanguageProfileError::ResourceNotFound => api_error_response(
            StatusCode::NOT_FOUND,
            "resource_not_found",
            "error.resource_not_found",
            correlation_id,
        ),
        MutateLanguageProfileError::OperationExpired => contextual_error(
            StatusCode::GONE,
            "operation_expired",
            correlation_id,
            ApiErrorContextBody {
                operation_id: operation_id.map(str::to_owned),
                retryable: Some(false),
                ..ApiErrorContextBody::default()
            },
        ),
        MutateLanguageProfileError::OperationIdentifierReused => contextual_error(
            StatusCode::CONFLICT,
            "operation_identifier_reused",
            correlation_id,
            ApiErrorContextBody {
                operation_id: operation_id.map(str::to_owned),
                ..ApiErrorContextBody::default()
            },
        ),
        MutateLanguageProfileError::LanguageSetVersionConflict { current_version } => {
            contextual_error(
                StatusCode::CONFLICT,
                "language_set_version_conflict",
                correlation_id,
                ApiErrorContextBody {
                    observed_version,
                    current_version,
                    ..ApiErrorContextBody::default()
                },
            )
        }
        MutateLanguageProfileError::ValidationFailed(rejection) => {
            map_validation(rejection, correlation_id)
        }
        MutateLanguageProfileError::Unavailable
        | MutateLanguageProfileError::CatalogueUnavailable
        | MutateLanguageProfileError::AuditPersistenceUnavailable
        | MutateLanguageProfileError::CorruptStoredState => {
            infrastructure_unavailable(correlation_id)
        }
    }
}

fn map_validation(
    rejection: ProfileMutationRejection,
    correlation_id: &RequestCorrelationId,
) -> Response {
    match rejection {
        ProfileMutationRejection::OwnershipDenied => api_error_response(
            StatusCode::NOT_FOUND,
            "resource_not_found",
            "error.resource_not_found",
            correlation_id,
        ),
        ProfileMutationRejection::IntegrityUnavailable => {
            account_access_unavailable_error_response(correlation_id)
        }
        ProfileMutationRejection::InputLimitExceeded => contextual_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "input_limit_exceeded",
            correlation_id,
            ApiErrorContextBody {
                field: Some("targetLanguageOptionIds"),
                max_allowed: Some(u32::try_from(MAX_TARGET_LANGUAGES).unwrap_or(5)),
                retryable: Some(false),
                ..ApiErrorContextBody::default()
            },
        ),
        ProfileMutationRejection::NativeLanguageRequired => simple_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "native_language_required",
            correlation_id,
        ),
        ProfileMutationRejection::LearningLanguageRequired => simple_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "learning_language_required",
            correlation_id,
        ),
        ProfileMutationRejection::NativeLanguageIsTarget => simple_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "native_language_is_target",
            correlation_id,
        ),
        ProfileMutationRejection::TargetLanguageRequired => simple_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "target_language_required",
            correlation_id,
        ),
        ProfileMutationRejection::TargetLanguageLimitExceeded => simple_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "target_language_limit_exceeded",
            correlation_id,
        ),
        ProfileMutationRejection::DuplicateTargetLanguage => simple_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "duplicate_target_language",
            correlation_id,
        ),
        ProfileMutationRejection::UnsupportedLanguage => simple_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "unsupported_language",
            correlation_id,
        ),
        ProfileMutationRejection::WritingSystemRequired => simple_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "writing_system_required",
            correlation_id,
        ),
    }
}

fn simple_error(
    status: StatusCode,
    code: &'static str,
    correlation_id: &RequestCorrelationId,
) -> Response {
    api_error_response(status, code, error_message_id(code), correlation_id)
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
        "account_access_unavailable" => "error.account_access_unavailable",
        "resource_not_found" => "error.resource_not_found",
        "operation_expired" => "error.operation_expired",
        "operation_identifier_reused" => "error.operation_identifier_reused",
        "language_set_version_conflict" => "error.language_set_version_conflict",
        "input_limit_exceeded" => "error.input_limit_exceeded",
        "native_language_required" => "error.native_language_required",
        "learning_language_required" => "error.learning_language_required",
        "native_language_is_target" => "error.native_language_is_target",
        "target_language_required" => "error.target_language_required",
        "target_language_limit_exceeded" => "error.target_language_limit_exceeded",
        "duplicate_target_language" => "error.duplicate_target_language",
        "unsupported_language" => "error.unsupported_language",
        "writing_system_required" => "error.writing_system_required",
        _ => "error.identity_unavailable",
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProfileMutationRequestBody {
    operation_id: String,
    screen_document_id: String,
    onboarding_session_id: String,
    correlation_id: String,
    observed_version: Option<u32>,
    native_language_option_id: String,
    learning_language_option_id: String,
    target_language_option_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MutationRequestError {
    ResourceNotFound,
    UnsupportedLanguage,
    SchemaRejected,
    InputLimitExceeded,
}

impl MutationRequestError {
    fn into_response_for(self, correlation_id: &RequestCorrelationId) -> Response {
        match self {
            Self::ResourceNotFound => api_error_response(
                StatusCode::NOT_FOUND,
                "resource_not_found",
                "error.resource_not_found",
                correlation_id,
            ),
            Self::InputLimitExceeded => contextual_error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "input_limit_exceeded",
                correlation_id,
                ApiErrorContextBody {
                    max_allowed: Some(DEFAULT_PROFILE_MUTATION_MAX_BYTES),
                    retryable: Some(false),
                    ..ApiErrorContextBody::default()
                },
            ),
            Self::UnsupportedLanguage | Self::SchemaRejected => simple_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "unsupported_language",
                correlation_id,
            ),
        }
    }
}

fn mutation_request_bytes(
    body: Result<Bytes, BytesRejection>,
) -> Result<Bytes, MutationRequestError> {
    match body {
        Ok(bytes) => bounded_mutation_bytes(bytes),
        Err(rejection) => {
            if matches!(
                rejection,
                BytesRejection::FailedToBufferBody(FailedToBufferBody::LengthLimitError(_))
            ) {
                Err(MutationRequestError::InputLimitExceeded)
            } else {
                Err(MutationRequestError::SchemaRejected)
            }
        }
    }
}

fn bounded_mutation_bytes(bytes: Bytes) -> Result<Bytes, MutationRequestError> {
    if bytes.len() > PROFILE_MUTATION_MAX_BYTES {
        Err(MutationRequestError::InputLimitExceeded)
    } else {
        Ok(bytes)
    }
}

fn has_json_content_type(headers: &HeaderMap) -> bool {
    let Some(Ok(value)) = headers
        .get(header::CONTENT_TYPE)
        .map(|value| value.to_str())
    else {
        return false;
    };
    let essence = value.split(';').next().unwrap_or("").trim().as_bytes();
    essence.eq_ignore_ascii_case(b"application/json")
        || (essence.len() >= 17
            && essence[..12].eq_ignore_ascii_case(b"application/")
            && essence[essence.len() - 5..].eq_ignore_ascii_case(b"+json"))
}

fn decode_mutation_request_bytes(
    bytes: &[u8],
) -> Result<ProfileMutationRequestBody, MutationRequestError> {
    if bytes.len() > PROFILE_MUTATION_MAX_BYTES {
        return Err(MutationRequestError::InputLimitExceeded);
    }
    serde_json::from_slice(bytes).map_err(|_| MutationRequestError::SchemaRejected)
}

fn mutate_command(
    owner: ProductUserId,
    body: ProfileMutationRequestBody,
) -> Result<MutateLanguageProfileCommand, MutationRequestError> {
    let operation_id = parse_uuid_bytes(&body.operation_id)
        .map(ProfileOperationId::from_bytes)
        .ok_or(MutationRequestError::ResourceNotFound)?;
    let document_id = parse_uuid_bytes(&body.screen_document_id)
        .map(ScreenDocumentId::from_bytes)
        .ok_or(MutationRequestError::ResourceNotFound)?;
    let onboarding_session_id = parse_uuid_bytes(&body.onboarding_session_id)
        .map(OnboardingSessionId::from_bytes)
        .ok_or(MutationRequestError::ResourceNotFound)?;
    let correlation_id = parse_uuid_bytes(&body.correlation_id)
        .map(ProfileCorrelationId::from_bytes)
        .ok_or(MutationRequestError::ResourceNotFound)?;
    let native_option_id = LanguageOptionId::parse(&body.native_language_option_id)
        .map_err(|_| MutationRequestError::UnsupportedLanguage)?;
    let learning_option_id = LanguageOptionId::parse(&body.learning_language_option_id)
        .map_err(|_| MutationRequestError::UnsupportedLanguage)?;
    let target_option_ids = body
        .target_language_option_ids
        .iter()
        .map(|value| {
            LanguageOptionId::parse(value).map_err(|_| MutationRequestError::UnsupportedLanguage)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(MutateLanguageProfileCommand::new(
        owner,
        operation_id,
        onboarding_session_id,
        document_id,
        correlation_id,
        body.observed_version,
        native_option_id,
        learning_option_id,
        target_option_ids,
    ))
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
enum ProfileMutationResultBody {
    // Internally tagged enums do not apply container `rename_all` to variant fields.
    #[serde(rename = "accepted", rename_all = "camelCase")]
    Accepted {
        changed: bool,
        operation_id: String,
        terminal_at: String,
        profile: LanguageProfileViewBody,
        created_first_language_set: bool,
    },
    #[serde(rename = "unchanged", rename_all = "camelCase")]
    Unchanged {
        changed: bool,
        operation_id: String,
        terminal_at: String,
        profile: LanguageProfileViewBody,
    },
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
    field: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_allowed: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    observed_version: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    current_version: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    operation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retryable: Option<bool>,
}

fn language_profile_view(profile: &ActiveLanguageProfile) -> Result<LanguageProfileViewBody, ()> {
    Ok(LanguageProfileViewBody {
        account_binding_id: profile.account_binding_id().to_canonical_uuid_text(),
        language_set_id: format_uuid_bytes(&profile.language_set_id().as_bytes()),
        version: wire_u32(profile.version().get())?,
        accepted_catalog_version: wire_u32(profile.accepted_catalogue_version().get())?,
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

fn mutation_result_body(
    result: &MutateLanguageProfileResult,
    operation_id: &str,
) -> Result<ProfileMutationResultBody, ()> {
    let profile = language_profile_view(result.profile())?;
    let terminal_at = format_rfc3339_utc(result.terminal_at())?;
    match result {
        MutateLanguageProfileResult::Accepted {
            created_first_language_set,
            ..
        } => Ok(ProfileMutationResultBody::Accepted {
            changed: true,
            operation_id: operation_id.to_owned(),
            terminal_at,
            profile,
            created_first_language_set: *created_first_language_set,
        }),
        MutateLanguageProfileResult::Unchanged { .. } => Ok(ProfileMutationResultBody::Unchanged {
            changed: false,
            operation_id: operation_id.to_owned(),
            terminal_at,
            profile,
        }),
    }
}

fn wire_u32(value: u64) -> Result<u32, ()> {
    u32::try_from(value).map_err(|_| ())
}

pub(crate) fn parse_uuid_bytes(value: &str) -> Option<[u8; 16]> {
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

pub(crate) fn format_uuid_bytes(bytes: &[u8; 16]) -> String {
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

pub(crate) fn format_rfc3339_utc(instant: ServerInstant) -> Result<String, ()> {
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

/// Howard Hinnant civil-from-days; `days` is the Unix epoch day count.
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
    use std::sync::Arc;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use http_body_util::BodyExt;
    use language_profile::application::ports::catalogue_repository::{
        CataloguePublicationResult, CatalogueRepository, CatalogueRepositoryError,
    };
    use language_profile::application::{
        LanguageProfileReadRepository, LanguageProfileReadRepositoryError, LanguageSetId,
        StoredActiveLanguageProfile, StoredImmutableLanguageSet,
    };
    use language_profile::domain::catalogue::{
        CatalogueInput, CatalogueVersion, LanguageOptionInput, RoleSupport, ValidatedCatalogue,
    };
    use language_profile::domain::language_set::LanguageSetVersion;
    use shared_kernel::AccountBindingId;

    const CORRELATION: &str = "00000000-0000-4000-8000-000000000001";
    const NATIVE_ID: &str = "10000000-0000-4000-8000-000000000001";
    const LEARNING_ID: &str = "20000000-0000-4000-8000-000000000002";
    const TARGET_ID: &str = "30000000-0000-4000-8000-000000000003";
    const VIEW_UPDATED_AT_MICROS: i64 = 1_784_548_800_000_000;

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

    #[derive(Clone)]
    struct FakeProfiles {
        seen: Arc<Mutex<Vec<ProductUserId>>>,
        result: Result<Option<StoredActiveLanguageProfile>, LanguageProfileReadRepositoryError>,
    }

    #[async_trait]
    impl LanguageProfileReadRepository for FakeProfiles {
        async fn load_active_language_profile(
            &self,
            product_user_id: ProductUserId,
        ) -> Result<Option<StoredActiveLanguageProfile>, LanguageProfileReadRepositoryError>
        {
            self.seen.lock().expect("seen").push(product_user_id);
            self.result.clone()
        }
    }

    #[derive(Clone)]
    struct FakeCatalogues {
        current: Result<Option<ValidatedCatalogue>, CatalogueRepositoryError>,
        accepted: Result<Option<ValidatedCatalogue>, CatalogueRepositoryError>,
    }

    #[async_trait]
    impl CatalogueRepository for FakeCatalogues {
        async fn load_active_published_catalogue(
            &self,
        ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
            self.current.clone()
        }

        async fn load_published_version(
            &self,
            _catalogue_version: CatalogueVersion,
        ) -> Result<Option<ValidatedCatalogue>, CatalogueRepositoryError> {
            self.accepted.clone()
        }

        async fn load_current_option_support(
            &self,
            language_option_id: LanguageOptionId,
        ) -> Result<Option<RoleSupport>, CatalogueRepositoryError> {
            Ok(self.current.as_ref().ok().and_then(|catalogue| {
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
            autonym_nfc: tag.to_uppercase(),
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

    fn stored_profile() -> StoredActiveLanguageProfile {
        StoredActiveLanguageProfile::new(
            AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(0xaa)).expect("binding"),
            StoredImmutableLanguageSet::new(
                LanguageSetId::from_bytes(uuid_bytes(0xbb)),
                LanguageSetVersion::FIRST,
                CatalogueVersion::new(1).expect("version"),
                LanguageOptionId::parse(NATIVE_ID).expect("native"),
                LanguageOptionId::parse(LEARNING_ID).expect("learning"),
                vec![LanguageOptionId::parse(TARGET_ID).expect("target")],
            ),
            ServerInstant::from_unix_micros(VIEW_UPDATED_AT_MICROS),
        )
    }

    fn read_service(
        profile: Option<StoredActiveLanguageProfile>,
        seen: Arc<Mutex<Vec<ProductUserId>>>,
    ) -> ReadLanguageProfile {
        ReadLanguageProfile::new(
            Arc::new(FakeProfiles {
                seen,
                result: Ok(profile),
            }),
            Arc::new(FakeCatalogues {
                current: Ok(Some(catalogue())),
                accepted: Ok(Some(catalogue())),
            }),
        )
    }

    fn valid_mutation_json() -> serde_json::Value {
        serde_json::json!({
            "operationId": "00000000-0000-4000-8000-000000000003",
            "screenDocumentId": "00000000-0000-4000-8000-000000000004",
            "onboardingSessionId": "00000000-0000-4000-8000-000000000005",
            "correlationId": CORRELATION,
            "observedVersion": 1,
            "nativeLanguageOptionId": NATIVE_ID,
            "learningLanguageOptionId": LEARNING_ID,
            "targetLanguageOptionIds": [TARGET_ID],
        })
    }

    fn parse_mutation_request_body(
        value: serde_json::Value,
    ) -> Result<ProfileMutationRequestBody, MutationRequestError> {
        let bytes = serde_json::to_vec(&value).expect("serialize fixture");
        decode_mutation_request_bytes(&bytes)
    }

    fn valid_mutation_body() -> ProfileMutationRequestBody {
        parse_mutation_request_body(valid_mutation_json()).expect("valid mutation body")
    }

    #[test]
    fn rfc3339_formats_language_profile_fixture_instant() {
        assert_eq!(
            format_rfc3339_utc(ServerInstant::from_unix_micros(VIEW_UPDATED_AT_MICROS))
                .expect("rfc3339"),
            "2026-07-20T12:00:00Z"
        );
        assert_eq!(
            format_rfc3339_utc(ServerInstant::from_unix_micros(0)).expect("epoch"),
            "1970-01-01T00:00:00Z"
        );
    }

    #[tokio::test]
    async fn get_uses_authenticated_owner_and_omits_product_user_id() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let read = read_service(Some(stored_profile()), Arc::clone(&seen));
        let (status, body) = body_json(dispatch_read(&read, owner(), &correlation()).await).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body["accountBindingId"],
            stored_profile()
                .account_binding_id()
                .to_canonical_uuid_text()
        );
        assert_eq!(body["version"], 1);
        assert_eq!(body["acceptedCatalogVersion"], 1);
        assert_eq!(body["nativeLanguage"]["optionId"], NATIVE_ID);
        assert_eq!(body["nativeLanguage"]["supportStatus"], "supported");
        assert_eq!(body["updatedAt"], "2026-07-20T12:00:00Z");
        assert!(body.get("productUserId").is_none());
        let serialized = body.to_string();
        assert!(!serialized.contains("productUserId"));
        assert!(!serialized.contains("11111111"));
        assert_eq!(seen.lock().expect("seen").as_slice(), [owner()]);
    }

    #[tokio::test]
    async fn get_missing_profile_is_non_enumerating_not_found() {
        let read = read_service(None, Arc::new(Mutex::new(Vec::new())));
        let (status, body) = body_json(dispatch_read(&read, owner(), &correlation()).await).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["code"], "resource_not_found");
        assert_eq!(body["messageId"], "error.resource_not_found");
        assert!(body.get("productUserId").is_none());
    }

    #[tokio::test]
    async fn identity_mapping_conflict_does_not_read_profile() {
        let (status, body) = body_json(resolve_product_user_error_response(
            IdentityResolutionApplicationError::MappingConflict,
            &correlation(),
        ))
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code"], "account_access_unavailable");
        assert_eq!(body["context"]["retryable"], false);
        assert_eq!(body.as_object().expect("object").len(), 4);
        let serialized = body.to_string().to_lowercase();
        assert!(!serialized.contains("issuer"));
        assert!(!serialized.contains("subject"));
        assert!(!serialized.contains("productuserid"));
    }

    #[tokio::test]
    async fn mutation_integrity_conflict_uses_shared_409_envelope() {
        let (status, body) = body_json(map_mutate_error(
            MutateLanguageProfileError::AccountAccessUnavailable,
            &correlation(),
            Some("00000000-0000-4000-8000-000000000003"),
            None,
        ))
        .await;
        let (shared_status, shared_body) =
            body_json(account_access_unavailable_error_response(&correlation())).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(status, shared_status);
        assert_eq!(body, shared_body);
        assert_eq!(body["code"], "account_access_unavailable");
        assert_eq!(body["context"]["retryable"], false);
    }

    #[tokio::test]
    async fn mutation_version_conflict_and_expired_are_typespec_shaped() {
        let (status, body) = body_json(map_mutate_error(
            MutateLanguageProfileError::LanguageSetVersionConflict {
                current_version: Some(2),
            },
            &correlation(),
            Some("00000000-0000-4000-8000-000000000003"),
            Some(1),
        ))
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code"], "language_set_version_conflict");
        assert_eq!(body["context"]["observedVersion"], 1);
        assert_eq!(body["context"]["currentVersion"], 2);

        let (status, body) = body_json(map_mutate_error(
            MutateLanguageProfileError::OperationExpired,
            &correlation(),
            Some("00000000-0000-4000-8000-000000000003"),
            None,
        ))
        .await;
        assert_eq!(status, StatusCode::GONE);
        assert_eq!(body["code"], "operation_expired");
        assert_eq!(
            body["context"]["operationId"],
            "00000000-0000-4000-8000-000000000003"
        );
        assert_eq!(body["context"]["retryable"], false);
    }

    #[test]
    fn mutation_body_rejects_client_supplied_account_binding_id() {
        let mut json = valid_mutation_json();
        json["accountBindingId"] = serde_json::json!("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
        assert!(matches!(
            parse_mutation_request_body(json),
            Err(MutationRequestError::SchemaRejected)
        ));
    }

    #[test]
    fn mutation_body_rejects_other_undeclared_properties() {
        let mut json = valid_mutation_json();
        json["notInContract"] = serde_json::json!(true);
        assert!(matches!(
            parse_mutation_request_body(json),
            Err(MutationRequestError::SchemaRejected)
        ));
    }

    fn padded_json_object(len: usize) -> Vec<u8> {
        let mut bytes = vec![b' '; len];
        bytes[0] = b'{';
        bytes[len - 1] = b'}';
        bytes
    }

    #[test]
    fn mutation_bytes_over_64_kib_are_rejected_before_json_parse() {
        let oversized = padded_json_object(PROFILE_MUTATION_MAX_BYTES + 1);
        assert!(matches!(
            decode_mutation_request_bytes(&oversized),
            Err(MutationRequestError::InputLimitExceeded)
        ));
        assert!(matches!(
            bounded_mutation_bytes(Bytes::from(oversized)),
            Err(MutationRequestError::InputLimitExceeded)
        ));
    }

    #[test]
    fn mutation_bytes_at_64_kib_are_deserialized() {
        let at_limit = padded_json_object(PROFILE_MUTATION_MAX_BYTES);
        assert!(matches!(
            decode_mutation_request_bytes(&at_limit),
            Err(MutationRequestError::SchemaRejected)
        ));
        assert!(bounded_mutation_bytes(Bytes::from(at_limit)).is_ok());
    }

    #[test]
    fn decode_accepts_valid_mutation_bytes_under_the_limit() {
        let bytes = serde_json::to_vec(&valid_mutation_json()).expect("serialize");
        assert!(bytes.len() < PROFILE_MUTATION_MAX_BYTES);
        let body = decode_mutation_request_bytes(&bytes).expect("decode");
        assert_eq!(body.native_language_option_id, NATIVE_ID);
    }

    #[tokio::test]
    async fn oversized_mutation_body_is_typespec_413_before_schema_errors() {
        let error =
            decode_mutation_request_bytes(&padded_json_object(PROFILE_MUTATION_MAX_BYTES + 1))
                .expect_err("rejected");
        let (status, body) = body_json(error.into_response_for(&correlation())).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(body["code"], "input_limit_exceeded");
        assert_eq!(body["messageId"], "error.input_limit_exceeded");
        assert_eq!(body["correlationId"], CORRELATION);
        assert_eq!(body["context"]["maxAllowed"], 64 * 1024);
        assert_eq!(body["context"]["retryable"], false);
        assert!(body["context"].get("field").is_none());
    }

    #[test]
    fn json_content_type_accepts_application_json_and_suffix() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::CONTENT_TYPE,
            axum::http::HeaderValue::from_static("application/json; charset=utf-8"),
        );
        assert!(has_json_content_type(&headers));
        headers.insert(
            header::CONTENT_TYPE,
            axum::http::HeaderValue::from_static("application/vnd.api+json"),
        );
        assert!(has_json_content_type(&headers));
        headers.insert(
            header::CONTENT_TYPE,
            axum::http::HeaderValue::from_static("text/plain"),
        );
        assert!(!has_json_content_type(&headers));
        assert!(!has_json_content_type(&HeaderMap::new()));
    }

    #[tokio::test]
    async fn mutation_undeclared_property_is_typespec_validation_envelope() {
        let mut json = valid_mutation_json();
        json["accountBindingId"] = serde_json::json!("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
        let error = parse_mutation_request_body(json).expect_err("rejected");
        let (status, body) = body_json(error.into_response_for(&correlation())).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["code"], "unsupported_language");
        assert_eq!(body["messageId"], "error.unsupported_language");
        assert_eq!(body["correlationId"], CORRELATION);
        let serialized = body.to_string();
        assert!(!serialized.contains("aaaaaaaa"));
        assert!(!serialized.contains("accountBindingId"));
        assert!(body.get("productUserId").is_none());
    }

    #[test]
    fn mutation_body_parses_owner_command_from_declared_fields_only() {
        let body = parse_mutation_request_body(valid_mutation_json()).expect("body");
        let command = mutate_command(owner(), body).expect("command");
        assert_eq!(command.product_user_id(), owner());
        assert_eq!(command.observed_version(), Some(1));
        assert_eq!(
            command.native_option_id(),
            LanguageOptionId::parse(NATIVE_ID).expect("native")
        );
        assert!(!format!("{command:?}").contains("aaaaaaaa"));
        assert!(!format!("{command:?}").contains("11111111"));
    }

    #[test]
    fn non_canonical_option_ids_are_application_invalid_without_using_binding() {
        let mut body = valid_mutation_body();
        body.native_language_option_id = "en".to_owned();
        assert!(matches!(
            mutate_command(owner(), body),
            Err(MutationRequestError::UnsupportedLanguage)
        ));
    }

    #[tokio::test]
    async fn missing_principal_fails_closed() {
        let (status, body) = body_json(authentication_required(&correlation())).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["code"], "authentication_required");
    }

    #[tokio::test]
    async fn accepted_mutation_result_uses_typespec_camel_case_and_omits_owner() {
        let read = read_service(Some(stored_profile()), Arc::new(Mutex::new(Vec::new())));
        let profile = read.read(owner()).await.expect("profile");
        let result = MutateLanguageProfileResult::Accepted {
            profile,
            terminal_at: ServerInstant::from_unix_micros(VIEW_UPDATED_AT_MICROS),
            created_first_language_set: true,
            exact_replay: false,
        };
        let body = mutation_result_body(&result, "00000000-0000-4000-8000-000000000003")
            .expect("mutation body");
        let json = serde_json::to_value(&body).expect("json");
        assert_eq!(json["kind"], "accepted");
        assert_eq!(json["changed"], true);
        assert_eq!(json["createdFirstLanguageSet"], true);
        assert_eq!(json["operationId"], "00000000-0000-4000-8000-000000000003");
        assert_eq!(json["terminalAt"], "2026-07-20T12:00:00Z");
        assert!(json.get("created_first_language_set").is_none());
        assert!(json.get("operation_id").is_none());
        assert!(json.get("productUserId").is_none());
        assert!(!json.to_string().contains("productUserId"));
        assert!(!json.to_string().contains("11111111"));
    }
}
