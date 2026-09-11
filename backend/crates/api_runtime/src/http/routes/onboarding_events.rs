//! Onboarding-event HTTP adapter (T163, T247).
//!
//! Exposes TypeSpec `POST /api/v1/onboarding/events` by calling
//! [`IngestOnboardingEvent`] after owner resolution. Conflict unions are HTTP 409
//! `account_access_unavailable` | `event_identifier_reused`. Schema and application
//! payload failures are HTTP 422 `event_payload_invalid`. Event envelopes are
//! capped at 16 KiB before JSON deserialization (FR-SEC-002). Route registration
//! on the process facade is T164. Guided routes reject JWT/bearer Authorization
//! fields over 16 KiB before handlers run. `AccountBindingId` is never accepted
//! from the client body (ADR-0007).

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::DefaultBodyLimit;
use axum::extract::rejection::{BytesRejection, FailedToBufferBody};
use axum::extract::{Extension, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use identity_access::application::ResolveProductUser;
use identity_access::application::ports::{
    IdentityAuditCorrelationId, IdentityResolutionApplicationError, VerifiedExternalPrincipal,
};
use onboarding::application::ports::assignment_repository::{
    ExperimentAssignmentId, ExperimentAssignmentVariant,
};
use onboarding::application::{
    ClientPlatform, IngestOnboardingEvent, IngestOnboardingEventCommand,
    IngestOnboardingEventError, IngestOnboardingEventOutcome, IngestedEventEnvelope,
    IngestedExperimentContext, IngestedLanguageSetId, IngestedOnboardingEventBody,
    IngestedOnboardingEventId, IngestedOnboardingExitReason, IngestedSafeFallbackReason,
    IngestedSynchronizationFailureCode, IngestedTimingEvidence, IngestedValidationIssueCode,
    IngestedValidationPreventedAction, IssuedDocumentTimingContext, OnboardingTimingRejection,
};
use onboarding::domain::screen_document::{
    CorrelationId, OnboardingSessionId, OperationId, SchemaVersion, ScreenDocumentId, SemanticId,
};
use serde::{Deserialize, Serialize};
use shared_kernel::{ProductUserId, ServerInstant};

use crate::config::settings::DEFAULT_EVENT_ENVELOPE_MAX_BYTES;
use crate::http::auth_middleware::reject_oversized_bearer;
use crate::http::decode_limits::json_content_type_is_json;
use crate::http::error_envelope::{
    CorrelationIdProvider, RequestCorrelationId, api_error_response,
};
use crate::http::error_map::{
    account_access_unavailable_error_response, resolve_product_user_error_response,
};
use crate::observability::{ObservabilitySignals, instrument_http};

const MAXIMUM_EXPERIMENT_KEY_CHARS: usize = 128;
const MAXIMUM_EXPERIMENT_VERSION_CHARS: usize = 128;

/// FR-SEC-002: event envelopes MUST be at most 16 KiB.
const EVENT_ENVELOPE_MAX_BYTES: usize = DEFAULT_EVENT_ENVELOPE_MAX_BYTES as usize;

/// Fail-closed lookup of server-issued document bindings for exposure verification.
///
/// Client event fields are never authority for [`shared_kernel::AccountBindingId`].
#[async_trait]
pub trait IssuedDocumentTimingLookup: Send + Sync {
    async fn lookup(
        &self,
        owner: ProductUserId,
        document_id: ScreenDocumentId,
    ) -> Result<Option<IssuedDocumentTimingContext>, IssuedDocumentTimingLookupError>;
}

/// Bounded lookup failures. Binding values are never carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssuedDocumentTimingLookupError {
    Unavailable,
}

/// Wired event-ingest route plus owner resolution for one process.
#[derive(Clone)]
pub struct OnboardingEventRouteState {
    resolve_product_user: ResolveProductUser,
    ingest_onboarding_event: IngestOnboardingEvent,
    issued_documents: Arc<dyn IssuedDocumentTimingLookup>,
    correlation_ids: Arc<dyn CorrelationIdProvider>,
}

impl OnboardingEventRouteState {
    #[must_use]
    pub fn new(
        resolve_product_user: ResolveProductUser,
        ingest_onboarding_event: IngestOnboardingEvent,
        issued_documents: Arc<dyn IssuedDocumentTimingLookup>,
        correlation_ids: Arc<dyn CorrelationIdProvider>,
    ) -> Self {
        Self {
            resolve_product_user,
            ingest_onboarding_event,
            issued_documents,
            correlation_ids,
        }
    }
}

impl fmt::Debug for OnboardingEventRouteState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OnboardingEventRouteState")
            .field("resolve_product_user", &"ResolveProductUser(REDACTED)")
            .field("ingest_onboarding_event", &"IngestOnboardingEvent")
            .field("issued_documents", &"IssuedDocumentTimingLookup")
            .field("correlation_ids", &self.correlation_ids)
            .finish()
    }
}

/// TypeSpec `ingestOnboardingEvent` route. Not registered on the facade here.
pub fn onboarding_event_routes(state: OnboardingEventRouteState) -> Router {
    Router::new()
        .route(
            "/api/v1/onboarding/events",
            post(ingest_onboarding_event).layer(DefaultBodyLimit::max(EVENT_ENVELOPE_MAX_BYTES)),
        )
        .with_state(state)
        .layer(middleware::from_fn(reject_oversized_bearer))
        .layer(middleware::from_fn(instrument_http))
}

async fn ingest_onboarding_event(
    State(state): State<OnboardingEventRouteState>,
    principal: Option<Extension<VerifiedExternalPrincipal>>,
    correlation: Option<Extension<RequestCorrelationId>>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let correlation_id = request_correlation_id(correlation, &state);
    let bytes = match event_request_bytes(body) {
        Ok(bytes) => bytes,
        Err(error) => return error.into_response_for(&correlation_id),
    };
    let Some(Extension(principal)) = principal else {
        return authentication_required(&correlation_id);
    };
    if !json_content_type_is_json(&headers) {
        return EventRequestError::PayloadInvalid.into_response_for(&correlation_id);
    }
    let parsed = match decode_event_request_bytes(&bytes) {
        Ok(parsed) => parsed,
        Err(error) => return error.into_response_for(&correlation_id),
    };
    let owner = match resolve_owner(&state, &principal, &correlation_id).await {
        Ok(owner) => owner,
        Err(error) => return resolve_product_user_error_response(error, &correlation_id),
    };
    dispatch_ingest(
        &state.ingest_onboarding_event,
        state.issued_documents.as_ref(),
        owner,
        parsed,
        &correlation_id,
    )
    .await
}

async fn resolve_owner(
    state: &OnboardingEventRouteState,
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

async fn dispatch_ingest(
    ingest: &IngestOnboardingEvent,
    issued_documents: &dyn IssuedDocumentTimingLookup,
    owner: ProductUserId,
    parsed: ParsedOnboardingEvent,
    correlation_id: &RequestCorrelationId,
) -> Response {
    let event_id_text = parsed.event_id_text.clone();
    let body = match complete_event_body(issued_documents, owner, parsed.body).await {
        Ok(body) => body,
        Err(error) => return error.into_response_for(correlation_id),
    };
    let command = match IngestOnboardingEventCommand::new(owner, parsed.envelope, body) {
        Ok(command) => command,
        Err(error) => {
            ObservabilitySignals::process().record_onboarding_event_error(
                &error,
                None,
                None,
                correlation_id.as_str(),
            );
            return map_ingest_error(error, correlation_id, &event_id_text);
        }
    };
    let platform = command.envelope().platform();
    let schema_version = command.envelope().schema_version().as_str().to_owned();
    let recorded_body = command.body().clone();
    match ingest.ingest(command).await {
        Ok(outcome) => {
            ObservabilitySignals::process().record_onboarding_event(
                &recorded_body,
                &outcome,
                platform,
                &schema_version,
                correlation_id.as_str(),
            );
            match ingestion_result_body(&outcome, &event_id_text) {
                Ok(body) => (StatusCode::OK, Json(body)).into_response(),
                Err(()) => infrastructure_unavailable(correlation_id),
            }
        }
        Err(error) => {
            ObservabilitySignals::process().record_onboarding_event_error(
                &error,
                Some(platform),
                Some(schema_version.as_str()),
                correlation_id.as_str(),
            );
            map_ingest_error(error, correlation_id, &event_id_text)
        }
    }
}

async fn complete_event_body(
    issued_documents: &dyn IssuedDocumentTimingLookup,
    owner: ProductUserId,
    body: ParsedEventBody,
) -> Result<IngestedOnboardingEventBody, EventRequestError> {
    match body {
        ParsedEventBody::Ready(body) => Ok(body),
        ParsedEventBody::ExperimentVariantRendered(pending) => {
            let issued_document = issued_documents
                .lookup(owner, pending.document_id)
                .await
                .map_err(|_| EventRequestError::Unavailable)?
                .ok_or(EventRequestError::PayloadInvalid)?;
            Ok(IngestedOnboardingEventBody::ExperimentVariantRendered {
                operation_id: pending.operation_id,
                experiment: pending.experiment,
                timing: pending.timing,
                anchor_id: pending.anchor_id,
                timing_token: pending.timing_token,
                issued_document,
            })
        }
    }
}

fn request_correlation_id(
    correlation: Option<Extension<RequestCorrelationId>>,
    state: &OnboardingEventRouteState,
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

fn map_ingest_error(
    error: IngestOnboardingEventError,
    correlation_id: &RequestCorrelationId,
    event_id: &str,
) -> Response {
    match error {
        IngestOnboardingEventError::AccountAccessUnavailable => {
            account_access_unavailable_error_response(correlation_id)
        }
        IngestOnboardingEventError::EventIdentifierReused { .. } => contextual_error(
            StatusCode::CONFLICT,
            "event_identifier_reused",
            correlation_id,
            ApiErrorContextBody {
                event_id: Some(event_id.to_owned()),
                retryable: Some(false),
                ..ApiErrorContextBody::default()
            },
        ),
        IngestOnboardingEventError::InvalidInput => simple_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "event_payload_invalid",
            correlation_id,
        ),
        IngestOnboardingEventError::Unavailable => infrastructure_unavailable(correlation_id),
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
        "event_identifier_reused" => "error.event_identifier_reused",
        "event_payload_invalid" => "error.event_payload_invalid",
        "account_access_unavailable" => "error.account_access_unavailable",
        "input_limit_exceeded" => "error.input_limit_exceeded",
        _ => "error.identity_unavailable",
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "eventType", deny_unknown_fields)]
enum OnboardingEventRequest {
    #[serde(rename = "onboarding_started", rename_all = "camelCase")]
    OnboardingStarted {
        event_id: String,
        schema_version: String,
        occurred_at: String,
        onboarding_session_id: String,
        platform: String,
        application_version: String,
        screen_document_id: String,
        correlation_id: String,
        operation_id: String,
        meaning: String,
        #[serde(default)]
        experiment: Option<ExperimentEventContextBody>,
    },
    #[serde(rename = "experiment_variant_rendered", rename_all = "camelCase")]
    ExperimentVariantRendered {
        event_id: String,
        schema_version: String,
        occurred_at: String,
        onboarding_session_id: String,
        platform: String,
        application_version: String,
        screen_document_id: String,
        correlation_id: String,
        operation_id: String,
        experiment: ExperimentEventContextBody,
        render_evidence: ExposureRenderEvidenceBody,
    },
    #[serde(rename = "validation_error", rename_all = "camelCase")]
    ValidationError {
        event_id: String,
        schema_version: String,
        occurred_at: String,
        onboarding_session_id: String,
        platform: String,
        application_version: String,
        screen_document_id: String,
        correlation_id: String,
        operation_id: String,
        prevented_action: String,
        issues: Vec<ProfileValidationIssueBody>,
        #[serde(default)]
        experiment: Option<ExperimentEventContextBody>,
    },
    #[serde(rename = "onboarding_completed", rename_all = "camelCase")]
    OnboardingCompleted {
        event_id: String,
        schema_version: String,
        occurred_at: String,
        onboarding_session_id: String,
        platform: String,
        application_version: String,
        screen_document_id: String,
        correlation_id: String,
        operation_id: String,
        language_set_id: String,
        language_set_version: u32,
        meaning: String,
        #[serde(default)]
        experiment: Option<ExperimentEventContextBody>,
    },
    #[serde(rename = "onboarding_exited", rename_all = "camelCase")]
    OnboardingExited {
        event_id: String,
        schema_version: String,
        occurred_at: String,
        onboarding_session_id: String,
        platform: String,
        application_version: String,
        screen_document_id: String,
        correlation_id: String,
        operation_id: String,
        reason: String,
        #[serde(default)]
        experiment: Option<ExperimentEventContextBody>,
    },
    #[serde(rename = "safe_fallback_rendered", rename_all = "camelCase")]
    SafeFallbackRendered {
        event_id: String,
        schema_version: String,
        occurred_at: String,
        onboarding_session_id: String,
        platform: String,
        application_version: String,
        screen_document_id: String,
        correlation_id: String,
        #[serde(default)]
        operation_id: Option<String>,
        reason: String,
        meaning: String,
        #[serde(default)]
        failed_section_id: Option<String>,
        #[serde(default)]
        experiment: Option<ExperimentEventContextBody>,
    },
    #[serde(rename = "synchronization_failed", rename_all = "camelCase")]
    SynchronizationFailed {
        event_id: String,
        schema_version: String,
        occurred_at: String,
        onboarding_session_id: String,
        platform: String,
        application_version: String,
        screen_document_id: String,
        correlation_id: String,
        operation_id: String,
        result_code: String,
        retryable: bool,
        attempt_number: u8,
        #[serde(default)]
        experiment: Option<ExperimentEventContextBody>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExperimentEventContextBody {
    experiment_key: String,
    experiment_version: String,
    assignment_id: String,
    variant: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExposureRenderEvidenceBody {
    visible: bool,
    in_accessibility_tree: bool,
    operable: bool,
    timing: RenderTimingEvidenceBody,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AnchoredElapsedTimingEvidenceBody {
    anchor_id: String,
    token: String,
    elapsed_milliseconds: u32,
    #[serde(default)]
    client_occurred_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ClockDiscontinuityTimingEvidenceBody {
    anchor_id: String,
    token: String,
    kind: String,
    #[serde(default)]
    client_occurred_at: Option<String>,
}

/// TypeSpec `RenderTimingEvidence` is `@oneOf` with closed variant schemas
/// (`unevaluatedProperties: false`). Untagged derive would accept mixed fields by
/// selecting the first matching variant; deserialize each closed schema and require
/// exactly one match.
#[derive(Debug)]
enum RenderTimingEvidenceBody {
    ClockDiscontinuity(ClockDiscontinuityTimingEvidenceBody),
    Elapsed(AnchoredElapsedTimingEvidenceBody),
}

impl<'de> Deserialize<'de> for RenderTimingEvidenceBody {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        let elapsed = serde_json::from_value::<AnchoredElapsedTimingEvidenceBody>(value.clone());
        let clock = serde_json::from_value::<ClockDiscontinuityTimingEvidenceBody>(value);
        match (elapsed, clock) {
            (Ok(elapsed), Err(_)) => Ok(Self::Elapsed(elapsed)),
            (Err(_), Ok(clock)) => Ok(Self::ClockDiscontinuity(clock)),
            (Ok(_), Ok(_)) | (Err(_), Err(_)) => Err(serde::de::Error::custom(
                "timing must match exactly one closed RenderTimingEvidence variant",
            )),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProfileValidationIssueBody {
    code: String,
    field: String,
    message_id: String,
    #[serde(default)]
    arguments: Option<Vec<serde_json::Value>>,
}

struct ParsedOnboardingEvent {
    event_id_text: String,
    envelope: IngestedEventEnvelope,
    body: ParsedEventBody,
}

enum ParsedEventBody {
    Ready(IngestedOnboardingEventBody),
    ExperimentVariantRendered(PendingExperimentVariantRendered),
}

struct PendingExperimentVariantRendered {
    document_id: ScreenDocumentId,
    operation_id: OperationId,
    experiment: IngestedExperimentContext,
    timing: IngestedTimingEvidence,
    anchor_id: [u8; 16],
    timing_token: Box<str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EventRequestError {
    PayloadInvalid,
    InputLimitExceeded,
    Unavailable,
}

impl EventRequestError {
    fn into_response_for(self, correlation_id: &RequestCorrelationId) -> Response {
        match self {
            Self::PayloadInvalid => simple_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "event_payload_invalid",
                correlation_id,
            ),
            Self::InputLimitExceeded => contextual_error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "input_limit_exceeded",
                correlation_id,
                ApiErrorContextBody {
                    max_allowed: Some(DEFAULT_EVENT_ENVELOPE_MAX_BYTES),
                    retryable: Some(false),
                    ..ApiErrorContextBody::default()
                },
            ),
            Self::Unavailable => infrastructure_unavailable(correlation_id),
        }
    }
}

fn event_request_bytes(body: Result<Bytes, BytesRejection>) -> Result<Bytes, EventRequestError> {
    match body {
        Ok(bytes) => bounded_event_bytes(bytes),
        Err(rejection) => {
            if matches!(
                rejection,
                BytesRejection::FailedToBufferBody(FailedToBufferBody::LengthLimitError(_))
            ) {
                Err(EventRequestError::InputLimitExceeded)
            } else {
                Err(EventRequestError::PayloadInvalid)
            }
        }
    }
}

fn bounded_event_bytes(bytes: Bytes) -> Result<Bytes, EventRequestError> {
    if bytes.len() > EVENT_ENVELOPE_MAX_BYTES {
        Err(EventRequestError::InputLimitExceeded)
    } else {
        Ok(bytes)
    }
}

fn decode_event_request_bytes(bytes: &[u8]) -> Result<ParsedOnboardingEvent, EventRequestError> {
    if bytes.len() > EVENT_ENVELOPE_MAX_BYTES {
        return Err(EventRequestError::InputLimitExceeded);
    }
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| EventRequestError::PayloadInvalid)?;
    parse_onboarding_event(value)
}

fn parse_onboarding_event(
    value: serde_json::Value,
) -> Result<ParsedOnboardingEvent, EventRequestError> {
    let request: OnboardingEventRequest =
        serde_json::from_value(value).map_err(|_| EventRequestError::PayloadInvalid)?;
    match request {
        OnboardingEventRequest::OnboardingStarted {
            event_id,
            schema_version,
            occurred_at,
            onboarding_session_id,
            platform,
            application_version,
            screen_document_id,
            correlation_id,
            operation_id,
            meaning,
            experiment,
        } => {
            if meaning != "first_interactive_content_operable" {
                return Err(EventRequestError::PayloadInvalid);
            }
            let envelope = parse_envelope(
                &event_id,
                &schema_version,
                &occurred_at,
                &onboarding_session_id,
                &platform,
                &application_version,
                &screen_document_id,
                &correlation_id,
            )?;
            Ok(ParsedOnboardingEvent {
                event_id_text: event_id,
                envelope,
                body: ParsedEventBody::Ready(IngestedOnboardingEventBody::OnboardingStarted {
                    operation_id: parse_operation_id(&operation_id)?,
                    experiment: parse_optional_experiment(experiment)?,
                }),
            })
        }
        OnboardingEventRequest::ExperimentVariantRendered {
            event_id,
            schema_version,
            occurred_at,
            onboarding_session_id,
            platform,
            application_version,
            screen_document_id,
            correlation_id,
            operation_id,
            experiment,
            render_evidence,
        } => {
            let envelope = parse_envelope(
                &event_id,
                &schema_version,
                &occurred_at,
                &onboarding_session_id,
                &platform,
                &application_version,
                &screen_document_id,
                &correlation_id,
            )?;
            let (timing, anchor_id, timing_token) = parse_render_evidence(render_evidence)?;
            Ok(ParsedOnboardingEvent {
                event_id_text: event_id,
                envelope,
                body: ParsedEventBody::ExperimentVariantRendered(
                    PendingExperimentVariantRendered {
                        document_id: parse_document_id(&screen_document_id)?,
                        operation_id: parse_operation_id(&operation_id)?,
                        experiment: parse_experiment(experiment)?,
                        timing,
                        anchor_id,
                        timing_token,
                    },
                ),
            })
        }
        OnboardingEventRequest::ValidationError {
            event_id,
            schema_version,
            occurred_at,
            onboarding_session_id,
            platform,
            application_version,
            screen_document_id,
            correlation_id,
            operation_id,
            prevented_action,
            issues,
            experiment,
        } => {
            let envelope = parse_envelope(
                &event_id,
                &schema_version,
                &occurred_at,
                &onboarding_session_id,
                &platform,
                &application_version,
                &screen_document_id,
                &correlation_id,
            )?;
            Ok(ParsedOnboardingEvent {
                event_id_text: event_id,
                envelope,
                body: ParsedEventBody::Ready(IngestedOnboardingEventBody::ValidationError {
                    operation_id: parse_operation_id(&operation_id)?,
                    prevented_action: parse_prevented_action(&prevented_action)?,
                    issue_codes: parse_issue_codes(&issues)?,
                    experiment: parse_optional_experiment(experiment)?,
                }),
            })
        }
        OnboardingEventRequest::OnboardingCompleted {
            event_id,
            schema_version,
            occurred_at,
            onboarding_session_id,
            platform,
            application_version,
            screen_document_id,
            correlation_id,
            operation_id,
            language_set_id,
            language_set_version,
            meaning,
            experiment,
        } => {
            if meaning != "accepted_first_language_set" {
                return Err(EventRequestError::PayloadInvalid);
            }
            let envelope = parse_envelope(
                &event_id,
                &schema_version,
                &occurred_at,
                &onboarding_session_id,
                &platform,
                &application_version,
                &screen_document_id,
                &correlation_id,
            )?;
            let language_set_id = parse_uuid_bytes(&language_set_id)
                .map(IngestedLanguageSetId::from_bytes)
                .ok_or(EventRequestError::PayloadInvalid)?;
            Ok(ParsedOnboardingEvent {
                event_id_text: event_id,
                envelope,
                body: ParsedEventBody::Ready(IngestedOnboardingEventBody::OnboardingCompleted {
                    operation_id: parse_operation_id(&operation_id)?,
                    language_set_id,
                    language_set_version,
                    experiment: parse_optional_experiment(experiment)?,
                }),
            })
        }
        OnboardingEventRequest::OnboardingExited {
            event_id,
            schema_version,
            occurred_at,
            onboarding_session_id,
            platform,
            application_version,
            screen_document_id,
            correlation_id,
            operation_id,
            reason,
            experiment,
        } => {
            let envelope = parse_envelope(
                &event_id,
                &schema_version,
                &occurred_at,
                &onboarding_session_id,
                &platform,
                &application_version,
                &screen_document_id,
                &correlation_id,
            )?;
            Ok(ParsedOnboardingEvent {
                event_id_text: event_id,
                envelope,
                body: ParsedEventBody::Ready(IngestedOnboardingEventBody::OnboardingExited {
                    operation_id: parse_operation_id(&operation_id)?,
                    reason: parse_exit_reason(&reason)?,
                    experiment: parse_optional_experiment(experiment)?,
                }),
            })
        }
        OnboardingEventRequest::SafeFallbackRendered {
            event_id,
            schema_version,
            occurred_at,
            onboarding_session_id,
            platform,
            application_version,
            screen_document_id,
            correlation_id,
            operation_id,
            reason,
            meaning,
            failed_section_id,
            experiment,
        } => {
            if meaning != "local_fallback_operable" {
                return Err(EventRequestError::PayloadInvalid);
            }
            let envelope = parse_envelope(
                &event_id,
                &schema_version,
                &occurred_at,
                &onboarding_session_id,
                &platform,
                &application_version,
                &screen_document_id,
                &correlation_id,
            )?;
            let failed_section_id = match failed_section_id {
                Some(value) => {
                    Some(SemanticId::new(value).map_err(|_| EventRequestError::PayloadInvalid)?)
                }
                None => None,
            };
            Ok(ParsedOnboardingEvent {
                event_id_text: event_id,
                envelope,
                body: ParsedEventBody::Ready(IngestedOnboardingEventBody::SafeFallbackRendered {
                    operation_id: match operation_id {
                        Some(value) => Some(parse_operation_id(&value)?),
                        None => None,
                    },
                    reason: parse_fallback_reason(&reason)?,
                    failed_section_id,
                    experiment: parse_optional_experiment(experiment)?,
                }),
            })
        }
        OnboardingEventRequest::SynchronizationFailed {
            event_id,
            schema_version,
            occurred_at,
            onboarding_session_id,
            platform,
            application_version,
            screen_document_id,
            correlation_id,
            operation_id,
            result_code,
            retryable,
            attempt_number,
            experiment,
        } => {
            let envelope = parse_envelope(
                &event_id,
                &schema_version,
                &occurred_at,
                &onboarding_session_id,
                &platform,
                &application_version,
                &screen_document_id,
                &correlation_id,
            )?;
            Ok(ParsedOnboardingEvent {
                event_id_text: event_id,
                envelope,
                body: ParsedEventBody::Ready(IngestedOnboardingEventBody::SynchronizationFailed {
                    operation_id: parse_operation_id(&operation_id)?,
                    result_code: parse_sync_failure_code(&result_code)?,
                    retryable,
                    attempt_number,
                    experiment: parse_optional_experiment(experiment)?,
                }),
            })
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_envelope(
    event_id: &str,
    schema_version: &str,
    occurred_at: &str,
    onboarding_session_id: &str,
    platform: &str,
    application_version: &str,
    screen_document_id: &str,
    correlation_id: &str,
) -> Result<IngestedEventEnvelope, EventRequestError> {
    let event_id = parse_uuid_bytes(event_id)
        .map(IngestedOnboardingEventId::from_bytes)
        .ok_or(EventRequestError::PayloadInvalid)?;
    let schema_version =
        SchemaVersion::new(schema_version).map_err(|_| EventRequestError::PayloadInvalid)?;
    let occurred_at = parse_rfc3339_utc(occurred_at)?;
    let session_id = parse_uuid_bytes(onboarding_session_id)
        .map(OnboardingSessionId::from_bytes)
        .ok_or(EventRequestError::PayloadInvalid)?;
    let platform = ClientPlatform::parse(platform).ok_or(EventRequestError::PayloadInvalid)?;
    let document_id = parse_document_id(screen_document_id)?;
    let correlation_id = parse_uuid_bytes(correlation_id)
        .map(CorrelationId::from_bytes)
        .ok_or(EventRequestError::PayloadInvalid)?;
    IngestedEventEnvelope::new(
        event_id,
        schema_version,
        occurred_at,
        session_id,
        platform,
        application_version,
        document_id,
        correlation_id,
    )
    .map_err(|_| EventRequestError::PayloadInvalid)
}

fn parse_document_id(value: &str) -> Result<ScreenDocumentId, EventRequestError> {
    parse_uuid_bytes(value)
        .map(ScreenDocumentId::from_bytes)
        .ok_or(EventRequestError::PayloadInvalid)
}

fn parse_operation_id(value: &str) -> Result<OperationId, EventRequestError> {
    parse_uuid_bytes(value)
        .map(OperationId::from_bytes)
        .ok_or(EventRequestError::PayloadInvalid)
}

fn parse_optional_experiment(
    experiment: Option<ExperimentEventContextBody>,
) -> Result<Option<IngestedExperimentContext>, EventRequestError> {
    experiment.map(parse_experiment).transpose()
}

fn parse_experiment(
    body: ExperimentEventContextBody,
) -> Result<IngestedExperimentContext, EventRequestError> {
    if !bounded_token(&body.experiment_key, MAXIMUM_EXPERIMENT_KEY_CHARS)
        || !bounded_token(&body.experiment_version, MAXIMUM_EXPERIMENT_VERSION_CHARS)
    {
        return Err(EventRequestError::PayloadInvalid);
    }
    let assignment_id = parse_uuid_bytes(&body.assignment_id)
        .map(ExperimentAssignmentId::from_bytes)
        .ok_or(EventRequestError::PayloadInvalid)?;
    let variant = match body.variant.as_str() {
        "guided" => ExperimentAssignmentVariant::Guided,
        "compact" => ExperimentAssignmentVariant::Compact,
        _ => return Err(EventRequestError::PayloadInvalid),
    };
    Ok(IngestedExperimentContext::new(assignment_id, variant))
}

fn parse_render_evidence(
    evidence: ExposureRenderEvidenceBody,
) -> Result<(IngestedTimingEvidence, [u8; 16], Box<str>), EventRequestError> {
    if !evidence.visible || !evidence.in_accessibility_tree || !evidence.operable {
        return Err(EventRequestError::PayloadInvalid);
    }
    match evidence.timing {
        RenderTimingEvidenceBody::ClockDiscontinuity(body) => {
            if body.kind != "clock_discontinuity" || body.token.is_empty() {
                return Err(EventRequestError::PayloadInvalid);
            }
            reject_optional_client_occurred_at(body.client_occurred_at)?;
            let anchor_id =
                parse_uuid_bytes(&body.anchor_id).ok_or(EventRequestError::PayloadInvalid)?;
            Ok((
                IngestedTimingEvidence::ClockDiscontinuity,
                anchor_id,
                body.token.into_boxed_str(),
            ))
        }
        RenderTimingEvidenceBody::Elapsed(body) => {
            if body.token.is_empty() {
                return Err(EventRequestError::PayloadInvalid);
            }
            reject_optional_client_occurred_at(body.client_occurred_at)?;
            let anchor_id =
                parse_uuid_bytes(&body.anchor_id).ok_or(EventRequestError::PayloadInvalid)?;
            Ok((
                IngestedTimingEvidence::Elapsed {
                    milliseconds: body.elapsed_milliseconds,
                },
                anchor_id,
                body.token.into_boxed_str(),
            ))
        }
    }
}

fn parse_prevented_action(
    value: &str,
) -> Result<IngestedValidationPreventedAction, EventRequestError> {
    match value {
        "advance" => Ok(IngestedValidationPreventedAction::Advance),
        "save" => Ok(IngestedValidationPreventedAction::Save),
        _ => Err(EventRequestError::PayloadInvalid),
    }
}

fn parse_issue_codes(
    issues: &[ProfileValidationIssueBody],
) -> Result<Vec<IngestedValidationIssueCode>, EventRequestError> {
    if issues.is_empty() {
        return Err(EventRequestError::PayloadInvalid);
    }
    issues
        .iter()
        .map(|issue| {
            if !bounded_token(&issue.field, 64) || !bounded_token(&issue.message_id, 80) {
                return Err(EventRequestError::PayloadInvalid);
            }
            if issue
                .arguments
                .as_ref()
                .is_some_and(|arguments| arguments.len() > 16)
            {
                return Err(EventRequestError::PayloadInvalid);
            }
            parse_issue_code(&issue.code)
        })
        .collect()
}

fn reject_optional_client_occurred_at(
    client_occurred_at: Option<String>,
) -> Result<(), EventRequestError> {
    match client_occurred_at {
        Some(value) => parse_rfc3339_utc(&value).map(|_| ()),
        None => Ok(()),
    }
}

fn parse_issue_code(value: &str) -> Result<IngestedValidationIssueCode, EventRequestError> {
    match value {
        "native_language_required" => Ok(IngestedValidationIssueCode::NativeLanguageRequired),
        "learning_language_required" => Ok(IngestedValidationIssueCode::LearningLanguageRequired),
        "native_language_is_target" => Ok(IngestedValidationIssueCode::NativeLanguageIsTarget),
        "target_language_required" => Ok(IngestedValidationIssueCode::TargetLanguageRequired),
        "target_language_limit_exceeded" => {
            Ok(IngestedValidationIssueCode::TargetLanguageLimitExceeded)
        }
        "duplicate_target_language" => Ok(IngestedValidationIssueCode::DuplicateTargetLanguage),
        "unsupported_language" => Ok(IngestedValidationIssueCode::UnsupportedLanguage),
        "writing_system_required" => Ok(IngestedValidationIssueCode::WritingSystemRequired),
        _ => Err(EventRequestError::PayloadInvalid),
    }
}

fn parse_exit_reason(value: &str) -> Result<IngestedOnboardingExitReason, EventRequestError> {
    match value {
        "user_selected_exit" => Ok(IngestedOnboardingExitReason::UserSelectedExit),
        "user_closed_onboarding" => Ok(IngestedOnboardingExitReason::UserClosedOnboarding),
        "user_navigated_away" => Ok(IngestedOnboardingExitReason::UserNavigatedAway),
        _ => Err(EventRequestError::PayloadInvalid),
    }
}

fn parse_fallback_reason(value: &str) -> Result<IngestedSafeFallbackReason, EventRequestError> {
    match value {
        "unsupported_required_component" => {
            Ok(IngestedSafeFallbackReason::UnsupportedRequiredComponent)
        }
        "unsupported_required_action" => Ok(IngestedSafeFallbackReason::UnsupportedRequiredAction),
        "document_incompatible" => Ok(IngestedSafeFallbackReason::DocumentIncompatible),
        "document_expired" => Ok(IngestedSafeFallbackReason::DocumentExpired),
        "cached_document_invalid" => Ok(IngestedSafeFallbackReason::CachedDocumentInvalid),
        _ => Err(EventRequestError::PayloadInvalid),
    }
}

fn parse_sync_failure_code(
    value: &str,
) -> Result<IngestedSynchronizationFailureCode, EventRequestError> {
    match value {
        "authentication_required" => Ok(IngestedSynchronizationFailureCode::AuthenticationRequired),
        "token_expired" => Ok(IngestedSynchronizationFailureCode::TokenExpired),
        "invalid_token" => Ok(IngestedSynchronizationFailureCode::InvalidToken),
        "identity_not_mappable" => Ok(IngestedSynchronizationFailureCode::IdentityNotMappable),
        "consent_required" => Ok(IngestedSynchronizationFailureCode::ConsentRequired),
        "account_disabled" => Ok(IngestedSynchronizationFailureCode::AccountDisabled),
        "account_deleted" => Ok(IngestedSynchronizationFailureCode::AccountDeleted),
        "account_access_unavailable" => {
            Ok(IngestedSynchronizationFailureCode::AccountAccessUnavailable)
        }
        "eligibility_unavailable" => Ok(IngestedSynchronizationFailureCode::EligibilityUnavailable),
        "resource_not_found" => Ok(IngestedSynchronizationFailureCode::ResourceNotFound),
        "language_set_version_conflict" => {
            Ok(IngestedSynchronizationFailureCode::LanguageSetVersionConflict)
        }
        "operation_identifier_reused" => {
            Ok(IngestedSynchronizationFailureCode::OperationIdentifierReused)
        }
        "operation_expired" => Ok(IngestedSynchronizationFailureCode::OperationExpired),
        "input_limit_exceeded" => Ok(IngestedSynchronizationFailureCode::InputLimitExceeded),
        "native_language_required" => {
            Ok(IngestedSynchronizationFailureCode::NativeLanguageRequired)
        }
        "learning_language_required" => {
            Ok(IngestedSynchronizationFailureCode::LearningLanguageRequired)
        }
        "native_language_is_target" => {
            Ok(IngestedSynchronizationFailureCode::NativeLanguageIsTarget)
        }
        "target_language_required" => {
            Ok(IngestedSynchronizationFailureCode::TargetLanguageRequired)
        }
        "target_language_limit_exceeded" => {
            Ok(IngestedSynchronizationFailureCode::TargetLanguageLimitExceeded)
        }
        "duplicate_target_language" => {
            Ok(IngestedSynchronizationFailureCode::DuplicateTargetLanguage)
        }
        "unsupported_language" => Ok(IngestedSynchronizationFailureCode::UnsupportedLanguage),
        "writing_system_required" => Ok(IngestedSynchronizationFailureCode::WritingSystemRequired),
        "rate_limit_exceeded" => Ok(IngestedSynchronizationFailureCode::RateLimitExceeded),
        "authentication_unavailable" => {
            Ok(IngestedSynchronizationFailureCode::AuthenticationUnavailable)
        }
        _ => Err(EventRequestError::PayloadInvalid),
    }
}

fn bounded_token(value: &str, max_chars: usize) -> bool {
    let chars = value.chars().count();
    (1..=max_chars).contains(&chars)
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind")]
enum OnboardingEventIngestionResultBody {
    #[serde(rename = "recorded", rename_all = "camelCase")]
    Recorded {
        event_id: String,
        received_at: String,
    },
    #[serde(rename = "counted", rename_all = "camelCase")]
    Counted {
        event_id: String,
        received_at: String,
        canonical_exposure_at: String,
    },
    #[serde(rename = "diagnostic_only", rename_all = "camelCase")]
    DiagnosticOnly {
        event_id: String,
        received_at: String,
        reason: &'static str,
    },
}

fn ingestion_result_body(
    outcome: &IngestOnboardingEventOutcome,
    event_id: &str,
) -> Result<OnboardingEventIngestionResultBody, ()> {
    match outcome {
        IngestOnboardingEventOutcome::Recorded { received_at, .. } => {
            Ok(OnboardingEventIngestionResultBody::Recorded {
                event_id: event_id.to_owned(),
                received_at: format_rfc3339_utc(*received_at)?,
            })
        }
        IngestOnboardingEventOutcome::Counted {
            received_at,
            canonical_exposure_at,
            ..
        } => Ok(OnboardingEventIngestionResultBody::Counted {
            event_id: event_id.to_owned(),
            received_at: format_rfc3339_utc(*received_at)?,
            canonical_exposure_at: format_rfc3339_utc(*canonical_exposure_at)?,
        }),
        IngestOnboardingEventOutcome::DiagnosticOnly {
            received_at,
            reason,
            ..
        } => Ok(OnboardingEventIngestionResultBody::DiagnosticOnly {
            event_id: event_id.to_owned(),
            received_at: format_rfc3339_utc(*received_at)?,
            reason: diagnostic_reason_token(*reason),
        }),
    }
}

fn diagnostic_reason_token(reason: OnboardingTimingRejection) -> &'static str {
    reason.as_str()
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
    event_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_allowed: Option<u32>,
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

fn parse_rfc3339_utc(value: &str) -> Result<ServerInstant, EventRequestError> {
    let bytes = value.as_bytes();
    if bytes.len() < 20 || (bytes[bytes.len() - 1] != b'Z' && bytes[bytes.len() - 1] != b'z') {
        return Err(EventRequestError::PayloadInvalid);
    }
    let body = &value[..value.len() - 1];
    let (date_time, fraction) = match body.split_once('.') {
        Some((date_time, fraction)) => (date_time, Some(fraction)),
        None => (body, None),
    };
    let date_time_bytes = date_time.as_bytes();
    if date_time_bytes.len() != 19 || date_time_bytes[10] != b'T' && date_time_bytes[10] != b't' {
        return Err(EventRequestError::PayloadInvalid);
    }
    let year = parse_fixed_u32(&date_time_bytes[0..4])?;
    if date_time_bytes[4] != b'-' || date_time_bytes[7] != b'-' {
        return Err(EventRequestError::PayloadInvalid);
    }
    let month = parse_fixed_u32(&date_time_bytes[5..7])?;
    let day = parse_fixed_u32(&date_time_bytes[8..10])?;
    if date_time_bytes[13] != b':' || date_time_bytes[16] != b':' {
        return Err(EventRequestError::PayloadInvalid);
    }
    let hour = parse_fixed_u32(&date_time_bytes[11..13])?;
    let minute = parse_fixed_u32(&date_time_bytes[14..16])?;
    let second = parse_fixed_u32(&date_time_bytes[17..19])?;
    if !(1..=12).contains(&month) || day == 0 || day > 31 || hour > 23 || minute > 59 || second > 60
    {
        return Err(EventRequestError::PayloadInvalid);
    }
    let year = i32::try_from(year).map_err(|_| EventRequestError::PayloadInvalid)?;
    let days = unix_days_from_civil(year, month, day)?;
    let (round_trip_year, round_trip_month, round_trip_day) =
        civil_from_unix_days(days).map_err(|()| EventRequestError::PayloadInvalid)?;
    if round_trip_year != year || round_trip_month != month || round_trip_day != day {
        return Err(EventRequestError::PayloadInvalid);
    }
    let tod_micros = i64::from(hour) * 3_600 * 1_000_000
        + i64::from(minute) * 60 * 1_000_000
        + i64::from(second) * 1_000_000;
    let fraction_micros = parse_fraction_micros(fraction)?;
    let micros = days
        .checked_mul(86_400 * 1_000_000)
        .and_then(|value| value.checked_add(tod_micros))
        .and_then(|value| value.checked_add(fraction_micros))
        .ok_or(EventRequestError::PayloadInvalid)?;
    Ok(ServerInstant::from_unix_micros(micros))
}

fn parse_fixed_u32(digits: &[u8]) -> Result<u32, EventRequestError> {
    if digits.is_empty() || digits.iter().any(|byte| !byte.is_ascii_digit()) {
        return Err(EventRequestError::PayloadInvalid);
    }
    digits
        .iter()
        .try_fold(0_u32, |acc, byte| {
            acc.checked_mul(10)
                .and_then(|acc| acc.checked_add(u32::from(byte - b'0')))
        })
        .ok_or(EventRequestError::PayloadInvalid)
}

fn parse_fraction_micros(fraction: Option<&str>) -> Result<i64, EventRequestError> {
    let Some(fraction) = fraction else {
        return Ok(0);
    };
    if fraction.is_empty()
        || fraction.len() > 6
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(EventRequestError::PayloadInvalid);
    }
    let mut padded = fraction.to_owned();
    while padded.len() < 6 {
        padded.push('0');
    }
    padded
        .parse::<i64>()
        .map_err(|_| EventRequestError::PayloadInvalid)
}

fn unix_days_from_civil(year: i32, month: u32, day: u32) -> Result<i64, EventRequestError> {
    let y = if month <= 2 {
        i64::from(year) - 1
    } else {
        i64::from(year)
    };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 {
        i64::from(month) - 3
    } else {
        i64::from(month) + 9
    };
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Ok(era * 146_097 + doe - 719_468)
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
    use std::collections::{HashMap, HashSet};
    use std::sync::Mutex;

    use http_body_util::BodyExt;
    use onboarding::application::OnboardingAuditPolicy;
    use onboarding::application::ports::assignment_repository::{
        ExperimentAssignment, ExperimentAssignmentRepository, ExperimentAssignmentRepositoryError,
        PersistExperimentAssignment, PersistExperimentAssignmentOutcome,
    };
    use onboarding::application::ports::onboarding_audit::{
        AppendOnboardingAuditRecord, OnboardingAudit, OnboardingAuditAppended,
        OnboardingAuditAssignmentId, OnboardingAuditError,
    };
    use onboarding::application::ports::{
        TimingAnchorVerifier, TimingAnchorVerifyOutcome, VerifyTimingAnchorCommand,
        VerifyTimingAnchorError,
    };
    use onboarding::application::{
        ClassifiedOnboardingEventPersist, IngestOnboardingEventPersistOutcome,
        OnboardingEventIngestionRepository, OnboardingEventIngestionRepositoryError,
        PersistedOnboardingEvent,
    };
    use shared_kernel::AccountBindingId;

    const CORRELATION: &str = "00000000-0000-4000-8000-000000000001";
    const EVENT_ID: &str = "00000000-0000-4000-8000-000000000020";
    const RECEIPT_MICROS: i64 = 1_784_548_800_500_000;
    const NOW_MICROS: i64 = 1_784_548_800_000_000;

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

    fn started_json() -> serde_json::Value {
        serde_json::json!({
            "eventId": EVENT_ID,
            "schemaVersion": "1",
            "occurredAt": "2026-07-20T12:05:00Z",
            "onboardingSessionId": "00000000-0000-4000-8000-000000000005",
            "platform": "web",
            "applicationVersion": "0.1.0-fixture",
            "screenDocumentId": "00000000-0000-4000-8000-000000000004",
            "correlationId": CORRELATION,
            "eventType": "onboarding_started",
            "operationId": "00000000-0000-4000-8000-000000000003",
            "meaning": "first_interactive_content_operable"
        })
    }

    fn rendered_json() -> serde_json::Value {
        serde_json::json!({
            "eventId": "00000000-0000-4000-8000-000000000021",
            "schemaVersion": "1",
            "occurredAt": "2026-07-20T12:05:00Z",
            "onboardingSessionId": "00000000-0000-4000-8000-000000000005",
            "platform": "web",
            "applicationVersion": "0.1.0-fixture",
            "screenDocumentId": "00000000-0000-4000-8000-000000000004",
            "correlationId": CORRELATION,
            "eventType": "experiment_variant_rendered",
            "operationId": "00000000-0000-4000-8000-000000000003",
            "experiment": {
                "experimentKey": "onboarding_layout",
                "experimentVersion": "2026-q3",
                "assignmentId": "00000000-0000-4000-8000-000000000013",
                "variant": "guided"
            },
            "renderEvidence": {
                "visible": true,
                "inAccessibilityTree": true,
                "operable": true,
                "timing": {
                    "anchorId": "00000000-0000-4000-8000-000000000012",
                    "token": "opaque-timing-token-v1-fixture",
                    "elapsedMilliseconds": 1500
                }
            }
        })
    }

    struct MemoryEvents {
        rows: Mutex<HashMap<[u8; 16], (IngestOnboardingEventCommand, PersistedOnboardingEvent)>>,
        counted: Mutex<HashSet<[u8; 16]>>,
    }

    impl MemoryEvents {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                rows: Mutex::new(HashMap::new()),
                counted: Mutex::new(HashSet::new()),
            })
        }
    }

    #[async_trait]
    impl OnboardingEventIngestionRepository for MemoryEvents {
        async fn receipt_instant(
            &self,
        ) -> Result<ServerInstant, OnboardingEventIngestionRepositoryError> {
            Ok(ServerInstant::from_unix_micros(RECEIPT_MICROS))
        }

        async fn has_counted_exposure(
            &self,
            product_user_id: ProductUserId,
        ) -> Result<bool, OnboardingEventIngestionRepositoryError> {
            Ok(self
                .counted
                .lock()
                .expect("counted")
                .contains(product_user_id.as_bytes()))
        }

        async fn ingest(
            &self,
            command: ClassifiedOnboardingEventPersist,
        ) -> Result<IngestOnboardingEventPersistOutcome, OnboardingEventIngestionRepositoryError>
        {
            let event_id = command.command().event_id().as_bytes();
            let owner = command.command().product_user_id();
            let mut rows = self.rows.lock().expect("rows");
            if let Some((stored_command, stored)) = rows.get(&event_id) {
                if stored_command.product_user_id() != owner {
                    return Err(OnboardingEventIngestionRepositoryError::NotFound);
                }
                if stored_command == command.command() {
                    return Ok(IngestOnboardingEventPersistOutcome::ExactRetry(*stored));
                }
                return Ok(IngestOnboardingEventPersistOutcome::IdentifierReused {
                    stored: *stored,
                });
            }
            let stored = PersistedOnboardingEvent::new(
                command.command().event_id(),
                owner,
                command.result(),
                command.received_at(),
                command.command().body().experiment().map(|context| {
                    OnboardingAuditAssignmentId::from_bytes(context.assignment_id().as_bytes())
                }),
            );
            rows.insert(event_id, (command.command().clone(), stored));
            Ok(IngestOnboardingEventPersistOutcome::Inserted(stored))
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

    struct UnusedVerifier;

    impl TimingAnchorVerifier for UnusedVerifier {
        fn verify(
            &self,
            _command: &VerifyTimingAnchorCommand,
        ) -> Result<TimingAnchorVerifyOutcome, VerifyTimingAnchorError> {
            panic!("timing-anchor verifier should not be called")
        }
    }

    struct RecordingAudit;

    #[async_trait]
    impl OnboardingAudit for RecordingAudit {
        async fn append(
            &self,
            _record: AppendOnboardingAuditRecord,
        ) -> Result<OnboardingAuditAppended, OnboardingAuditError> {
            Ok(OnboardingAuditAppended)
        }
    }

    struct MissingDocuments;

    #[async_trait]
    impl IssuedDocumentTimingLookup for MissingDocuments {
        async fn lookup(
            &self,
            _owner: ProductUserId,
            _document_id: ScreenDocumentId,
        ) -> Result<Option<IssuedDocumentTimingContext>, IssuedDocumentTimingLookupError> {
            Ok(None)
        }
    }

    struct FixedDocuments {
        context: IssuedDocumentTimingContext,
    }

    #[async_trait]
    impl IssuedDocumentTimingLookup for FixedDocuments {
        async fn lookup(
            &self,
            _owner: ProductUserId,
            _document_id: ScreenDocumentId,
        ) -> Result<Option<IssuedDocumentTimingContext>, IssuedDocumentTimingLookupError> {
            Ok(Some(self.context))
        }
    }

    fn ingest_service(events: Arc<MemoryEvents>) -> IngestOnboardingEvent {
        IngestOnboardingEvent::new(
            events,
            Arc::new(EmptyAssignments),
            Arc::new(UnusedVerifier),
            OnboardingAuditPolicy::new(Arc::new(RecordingAudit), "onboarding-audit-v1")
                .expect("policy"),
        )
    }

    struct DispatchHarness {
        ingest: IngestOnboardingEvent,
        documents: Arc<dyn IssuedDocumentTimingLookup>,
    }

    impl DispatchHarness {
        fn new(events: Arc<MemoryEvents>, documents: Arc<dyn IssuedDocumentTimingLookup>) -> Self {
            Self {
                ingest: ingest_service(events),
                documents,
            }
        }

        async fn dispatch(&self, parsed: ParsedOnboardingEvent) -> Response {
            dispatch_ingest(
                &self.ingest,
                self.documents.as_ref(),
                owner(),
                parsed,
                &correlation(),
            )
            .await
        }
    }

    #[test]
    fn event_route_is_exposed_on_the_module() {
        let _: fn(OnboardingEventRouteState) -> Router = onboarding_event_routes;
    }

    #[test]
    fn request_rejects_client_supplied_account_binding_id() {
        let mut json = started_json();
        json["accountBindingId"] = serde_json::json!("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
        assert!(matches!(
            parse_onboarding_event(json),
            Err(EventRequestError::PayloadInvalid)
        ));
    }

    #[test]
    fn request_rejects_undeclared_properties() {
        let mut json = started_json();
        json["notInContract"] = serde_json::json!(true);
        assert!(matches!(
            parse_onboarding_event(json),
            Err(EventRequestError::PayloadInvalid)
        ));
    }

    fn clock_discontinuity_timing() -> serde_json::Value {
        serde_json::json!({
            "anchorId": "00000000-0000-4000-8000-000000000012",
            "token": "opaque-timing-token-v1-fixture",
            "kind": "clock_discontinuity"
        })
    }

    async fn assert_event_payload_invalid(json: serde_json::Value) {
        let error = match parse_onboarding_event(json) {
            Err(error) => error,
            Ok(_) => panic!("expected event_payload_invalid"),
        };
        assert!(matches!(error, EventRequestError::PayloadInvalid));
        let (status, body) = body_json(error.into_response_for(&correlation())).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["code"], "event_payload_invalid");
    }

    #[test]
    fn request_parses_all_seven_typespec_variants() {
        let fixtures = [
            started_json(),
            rendered_json(),
            serde_json::json!({
                "eventId": "00000000-0000-4000-8000-000000000022",
                "schemaVersion": "1",
                "occurredAt": "2026-07-20T12:05:00Z",
                "onboardingSessionId": "00000000-0000-4000-8000-000000000005",
                "platform": "web",
                "applicationVersion": "0.1.0-fixture",
                "screenDocumentId": "00000000-0000-4000-8000-000000000004",
                "correlationId": CORRELATION,
                "eventType": "validation_error",
                "operationId": "00000000-0000-4000-8000-000000000003",
                "preventedAction": "advance",
                "issues": [{
                    "code": "native_language_required",
                    "field": "nativeLanguage",
                    "messageId": "validation.native_language_required"
                }]
            }),
            serde_json::json!({
                "eventId": "00000000-0000-4000-8000-000000000023",
                "schemaVersion": "1",
                "occurredAt": "2026-07-20T12:05:00Z",
                "onboardingSessionId": "00000000-0000-4000-8000-000000000005",
                "platform": "web",
                "applicationVersion": "0.1.0-fixture",
                "screenDocumentId": "00000000-0000-4000-8000-000000000004",
                "correlationId": CORRELATION,
                "eventType": "onboarding_completed",
                "operationId": "00000000-0000-4000-8000-000000000003",
                "languageSetId": "00000000-0000-4000-8000-000000000011",
                "languageSetVersion": 1,
                "meaning": "accepted_first_language_set"
            }),
            serde_json::json!({
                "eventId": "00000000-0000-4000-8000-000000000024",
                "schemaVersion": "1",
                "occurredAt": "2026-07-20T12:05:00Z",
                "onboardingSessionId": "00000000-0000-4000-8000-000000000005",
                "platform": "web",
                "applicationVersion": "0.1.0-fixture",
                "screenDocumentId": "00000000-0000-4000-8000-000000000004",
                "correlationId": CORRELATION,
                "eventType": "onboarding_exited",
                "operationId": "00000000-0000-4000-8000-000000000003",
                "reason": "user_selected_exit"
            }),
            serde_json::json!({
                "eventId": "00000000-0000-4000-8000-000000000025",
                "schemaVersion": "1",
                "occurredAt": "2026-07-20T12:05:00Z",
                "onboardingSessionId": "00000000-0000-4000-8000-000000000005",
                "platform": "web",
                "applicationVersion": "0.1.0-fixture",
                "screenDocumentId": "00000000-0000-4000-8000-000000000004",
                "correlationId": CORRELATION,
                "eventType": "safe_fallback_rendered",
                "operationId": "00000000-0000-4000-8000-000000000003",
                "reason": "unsupported_required_component",
                "meaning": "local_fallback_operable",
                "failedSectionId": "learning_language_selection"
            }),
            serde_json::json!({
                "eventId": "00000000-0000-4000-8000-000000000026",
                "schemaVersion": "1",
                "occurredAt": "2026-07-20T12:05:00Z",
                "onboardingSessionId": "00000000-0000-4000-8000-000000000005",
                "platform": "web",
                "applicationVersion": "0.1.0-fixture",
                "screenDocumentId": "00000000-0000-4000-8000-000000000004",
                "correlationId": CORRELATION,
                "eventType": "synchronization_failed",
                "operationId": "00000000-0000-4000-8000-000000000003",
                "resultCode": "account_access_unavailable",
                "retryable": false,
                "attemptNumber": 1
            }),
        ];
        for fixture in fixtures {
            parse_onboarding_event(fixture).expect("fixture parses");
        }
        let mut clock = rendered_json();
        clock["renderEvidence"]["timing"] = clock_discontinuity_timing();
        parse_onboarding_event(clock).expect("clock_discontinuity timing parses");
    }

    #[tokio::test]
    async fn mixed_timing_variant_fields_are_event_payload_invalid() {
        let mut json = rendered_json();
        json["renderEvidence"]["timing"] = serde_json::json!({
            "anchorId": "00000000-0000-4000-8000-000000000012",
            "token": "opaque-timing-token-v1-fixture",
            "kind": "clock_discontinuity",
            "elapsedMilliseconds": 1500
        });
        assert_event_payload_invalid(json).await;
    }

    #[tokio::test]
    async fn unexpected_timing_fields_are_event_payload_invalid() {
        let mut elapsed = rendered_json();
        elapsed["renderEvidence"]["timing"]["notInContract"] = serde_json::json!(true);
        assert_event_payload_invalid(elapsed).await;

        let mut clock = rendered_json();
        clock["renderEvidence"]["timing"] = clock_discontinuity_timing();
        clock["renderEvidence"]["timing"]["notInContract"] = serde_json::json!(true);
        assert_event_payload_invalid(clock).await;
    }

    #[test]
    fn rfc3339_round_trips_event_fixture_instant() {
        let instant = parse_rfc3339_utc("2026-07-20T12:05:00Z").expect("parse");
        assert_eq!(
            format_rfc3339_utc(instant).expect("format"),
            "2026-07-20T12:05:00Z"
        );
        assert_eq!(
            parse_rfc3339_utc("2026-07-20T12:00:00.500000Z").expect("fraction"),
            ServerInstant::from_unix_micros(RECEIPT_MICROS)
        );
    }

    #[tokio::test]
    async fn missing_principal_fails_closed() {
        let (status, body) = body_json(authentication_required(&correlation())).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["code"], "authentication_required");
    }

    #[tokio::test]
    async fn conflict_union_is_account_access_unavailable_or_event_identifier_reused() {
        let (status, body) = body_json(map_ingest_error(
            IngestOnboardingEventError::AccountAccessUnavailable,
            &correlation(),
            EVENT_ID,
        ))
        .await;
        let (shared_status, shared_body) =
            body_json(account_access_unavailable_error_response(&correlation())).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(status, shared_status);
        assert_eq!(body, shared_body);
        assert_eq!(body["code"], "account_access_unavailable");
        assert_eq!(body["context"]["retryable"], false);
        let serialized = body.to_string().to_lowercase();
        assert!(!serialized.contains("issuer"));
        assert!(!serialized.contains("subject"));
        assert!(!serialized.contains("productuserid"));

        let (status, body) = body_json(map_ingest_error(
            IngestOnboardingEventError::EventIdentifierReused {
                event_id: IngestedOnboardingEventId::from_bytes(uuid_bytes(0x21)),
                received_at: ServerInstant::from_unix_micros(RECEIPT_MICROS),
                first_result: onboarding::application::OnboardingEventResultKind::Recorded,
            },
            &correlation(),
            EVENT_ID,
        ))
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code"], "event_identifier_reused");
        assert_eq!(body["messageId"], "error.event_identifier_reused");
        assert_eq!(body["context"]["eventId"], EVENT_ID);
        assert_eq!(body["context"]["retryable"], false);
        assert!(body.get("productUserId").is_none());
    }

    #[tokio::test]
    async fn recorded_counted_and_diagnostic_bodies_are_typespec_shaped() {
        let event_id =
            IngestedOnboardingEventId::from_bytes(parse_uuid_bytes(EVENT_ID).expect("event id"));
        let received_at = ServerInstant::from_unix_micros(RECEIPT_MICROS);
        let recorded = ingestion_result_body(
            &IngestOnboardingEventOutcome::Recorded {
                event_id,
                received_at,
            },
            EVENT_ID,
        )
        .expect("recorded");
        let json = serde_json::to_value(&recorded).expect("json");
        assert_eq!(json["kind"], "recorded");
        assert_eq!(json["eventId"], EVENT_ID);
        assert_eq!(json["receivedAt"], "2026-07-20T12:00:00.500000Z");
        assert!(json.get("productUserId").is_none());

        let counted = ingestion_result_body(
            &IngestOnboardingEventOutcome::Counted {
                event_id,
                received_at,
                canonical_exposure_at: received_at,
            },
            EVENT_ID,
        )
        .expect("counted");
        let json = serde_json::to_value(&counted).expect("json");
        assert_eq!(json["kind"], "counted");
        assert_eq!(json["canonicalExposureAt"], json["receivedAt"]);

        let diagnostic = ingestion_result_body(
            &IngestOnboardingEventOutcome::DiagnosticOnly {
                event_id,
                received_at,
                reason: OnboardingTimingRejection::AnchorInvalid,
            },
            EVENT_ID,
        )
        .expect("diagnostic");
        let json = serde_json::to_value(&diagnostic).expect("json");
        assert_eq!(json["kind"], "diagnostic_only");
        assert_eq!(json["reason"], "anchor_invalid");
    }

    #[tokio::test]
    async fn dispatch_records_started_event_without_owner_in_body() {
        let events = MemoryEvents::new();
        let harness = DispatchHarness::new(events, Arc::new(MissingDocuments));
        let parsed = parse_onboarding_event(started_json()).expect("parsed");
        let (status, body) = body_json(harness.dispatch(parsed).await).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["kind"], "recorded");
        assert_eq!(body["eventId"], EVENT_ID);
        assert_eq!(body["receivedAt"], "2026-07-20T12:00:00.500000Z");
        assert!(body.get("productUserId").is_none());
        assert!(!body.to_string().contains("11111111"));
    }

    #[tokio::test]
    async fn dispatch_changed_payload_is_409_event_identifier_reused() {
        let events = MemoryEvents::new();
        let harness = DispatchHarness::new(Arc::clone(&events), Arc::new(MissingDocuments));
        let first = parse_onboarding_event(started_json()).expect("first");
        harness.dispatch(first).await;
        let mut reused = started_json();
        reused["eventType"] = serde_json::json!("onboarding_exited");
        reused["reason"] = serde_json::json!("user_selected_exit");
        reused.as_object_mut().expect("object").remove("meaning");
        let second = parse_onboarding_event(reused).expect("second");
        let (status, body) = body_json(harness.dispatch(second).await).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code"], "event_identifier_reused");
        assert_eq!(body["context"]["eventId"], EVENT_ID);
        assert_eq!(body["context"]["retryable"], false);
    }

    #[tokio::test]
    async fn exposure_without_server_document_is_event_payload_invalid() {
        let events = MemoryEvents::new();
        let harness = DispatchHarness::new(events, Arc::new(MissingDocuments));
        let parsed = parse_onboarding_event(rendered_json()).expect("parsed");
        let (status, body) = body_json(harness.dispatch(parsed).await).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["code"], "event_payload_invalid");
        assert!(body.get("accountBindingId").is_none());
    }

    #[tokio::test]
    async fn exposure_does_not_take_binding_from_the_client_body() {
        let mut json = rendered_json();
        json["accountBindingId"] = serde_json::json!("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
        assert!(matches!(
            parse_onboarding_event(json),
            Err(EventRequestError::PayloadInvalid)
        ));
        let binding =
            AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(0x61)).expect("binding");
        let documents = Arc::new(FixedDocuments {
            context: IssuedDocumentTimingContext::new(
                binding,
                ServerInstant::from_unix_micros(NOW_MICROS + 1_000_000),
                1,
            ),
        });
        let parsed = parse_onboarding_event(rendered_json()).expect("parsed");
        let events = MemoryEvents::new();
        let harness = DispatchHarness::new(events, documents);
        let (status, body) = body_json(harness.dispatch(parsed).await).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["kind"], "diagnostic_only");
        assert_eq!(body["reason"], "assignment_not_found");
        assert!(!body.to_string().contains("aaaaaaaa"));
        assert!(!body.to_string().contains("accountBindingId"));
    }

    fn padded_json_object(len: usize) -> Vec<u8> {
        let mut bytes = vec![b' '; len];
        bytes[0] = b'{';
        bytes[len - 1] = b'}';
        bytes
    }

    #[test]
    fn event_bytes_over_16_kib_are_rejected_before_json_parse() {
        let oversized = padded_json_object(EVENT_ENVELOPE_MAX_BYTES + 1);
        assert!(matches!(
            decode_event_request_bytes(&oversized),
            Err(EventRequestError::InputLimitExceeded)
        ));
        assert!(matches!(
            bounded_event_bytes(Bytes::from(oversized)),
            Err(EventRequestError::InputLimitExceeded)
        ));
    }

    #[test]
    fn event_bytes_at_16_kib_are_deserialized() {
        let at_limit = padded_json_object(EVENT_ENVELOPE_MAX_BYTES);
        assert!(matches!(
            decode_event_request_bytes(&at_limit),
            Err(EventRequestError::PayloadInvalid)
        ));
        assert!(bounded_event_bytes(Bytes::from(at_limit)).is_ok());
    }

    #[test]
    fn decode_accepts_valid_event_bytes_under_the_limit() {
        let bytes = serde_json::to_vec(&started_json()).expect("serialize");
        assert!(bytes.len() < EVENT_ENVELOPE_MAX_BYTES);
        decode_event_request_bytes(&bytes).expect("decode");
    }

    #[tokio::test]
    async fn oversized_event_body_is_typespec_413_before_schema_errors() {
        let error =
            match decode_event_request_bytes(&padded_json_object(EVENT_ENVELOPE_MAX_BYTES + 1)) {
                Err(error) => error,
                Ok(_) => panic!("expected input_limit_exceeded"),
            };
        let (status, body) = body_json(error.into_response_for(&correlation())).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(body["code"], "input_limit_exceeded");
        assert_eq!(body["messageId"], "error.input_limit_exceeded");
        assert_eq!(body["correlationId"], CORRELATION);
        assert_eq!(body["context"]["maxAllowed"], 16 * 1024);
        assert_eq!(body["context"]["retryable"], false);
        assert!(body["context"].get("field").is_none());
        assert!(body["context"].get("eventId").is_none());
    }
}
