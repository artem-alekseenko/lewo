//! Identity/eligibility application-error to TypeSpec envelope mapping (T090).
//!
//! Translates the Phase 11 `identity_access` application errors into the exact public
//! error codes, HTTP statuses, and envelope shapes defined in `contracts/v1/errors.tsp`.
//! [`VocabularyError`] maps the feature 018 vocabulary codes (T036).

use axum::Json;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use identity_access::application::AuthorizeActiveUserError;
use identity_access::application::ports::identity_resolution_unit_of_work::IdentityResolutionApplicationError;
use identity_access::domain::eligibility::EligibilityDecisionKind;
use serde::Serialize;

use crate::observability::ObservabilitySignals;

use super::error_envelope::{RequestCorrelationId, api_error_response};

/// Shape of the public envelope required for one mapped identity error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnvelopeShape {
    Base,
    NonRetryableConflict,
    Eligibility(EligibilityDecisionKind),
}

/// Fully resolved public mapping for an identity/eligibility application error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IdentityErrorMapping {
    status: StatusCode,
    code: &'static str,
    message_id: &'static str,
    shape: EnvelopeShape,
}

pub(crate) fn map_resolve_product_user_error(
    error: IdentityResolutionApplicationError,
) -> IdentityErrorMapping {
    match error {
        IdentityResolutionApplicationError::ProductAccessDenied => IdentityErrorMapping {
            status: StatusCode::FORBIDDEN,
            code: "identity_not_mappable",
            message_id: "error.identity_not_mappable",
            shape: EnvelopeShape::Base,
        },
        IdentityResolutionApplicationError::RequiredConsentUnsatisfied => IdentityErrorMapping {
            status: StatusCode::FORBIDDEN,
            code: "consent_required",
            message_id: "error.consent_required",
            shape: EnvelopeShape::Base,
        },
        IdentityResolutionApplicationError::AccountDisabled => account_disabled_mapping(),
        IdentityResolutionApplicationError::AccountDeleted => account_deleted_mapping(),
        IdentityResolutionApplicationError::MappingConflict => IdentityErrorMapping {
            status: StatusCode::CONFLICT,
            code: "account_access_unavailable",
            message_id: "error.account_access_unavailable",
            shape: EnvelopeShape::NonRetryableConflict,
        },
        IdentityResolutionApplicationError::EligibilityUnavailable(kind) => IdentityErrorMapping {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "eligibility_unavailable",
            message_id: "error.eligibility_unavailable",
            shape: EnvelopeShape::Eligibility(kind),
        },
        IdentityResolutionApplicationError::PolicyDecisionUnavailable
        | IdentityResolutionApplicationError::TombstoneDependencyUnavailable
        | IdentityResolutionApplicationError::MappingStorageUnavailable
        | IdentityResolutionApplicationError::AuditPersistenceUnavailable
        | IdentityResolutionApplicationError::TransactionFinalizationUnavailable
        | IdentityResolutionApplicationError::InvalidInternalState => {
            identity_unavailable_mapping()
        }
    }
}

pub(crate) fn map_authorize_active_user_error(
    error: AuthorizeActiveUserError,
) -> IdentityErrorMapping {
    match error {
        AuthorizeActiveUserError::Disabled => account_disabled_mapping(),
        AuthorizeActiveUserError::Deleted => account_deleted_mapping(),
        AuthorizeActiveUserError::AuditPersistenceUnavailable => identity_unavailable_mapping(),
    }
}

const fn account_disabled_mapping() -> IdentityErrorMapping {
    IdentityErrorMapping {
        status: StatusCode::FORBIDDEN,
        code: "account_disabled",
        message_id: "error.account_disabled",
        shape: EnvelopeShape::Base,
    }
}

const fn account_deleted_mapping() -> IdentityErrorMapping {
    IdentityErrorMapping {
        status: StatusCode::FORBIDDEN,
        code: "account_deleted",
        message_id: "error.account_deleted",
        shape: EnvelopeShape::Base,
    }
}

const fn identity_unavailable_mapping() -> IdentityErrorMapping {
    IdentityErrorMapping {
        status: StatusCode::SERVICE_UNAVAILABLE,
        code: "identity_unavailable",
        message_id: "error.identity_unavailable",
        shape: EnvelopeShape::Base,
    }
}

#[must_use]
pub fn resolve_product_user_error_response(
    error: IdentityResolutionApplicationError,
    correlation_id: &RequestCorrelationId,
) -> Response {
    ObservabilitySignals::process().record_identity_resolution(error, correlation_id.as_str());
    render(map_resolve_product_user_error(error), correlation_id)
}

/// Public 409 `account_access_unavailable` envelope shared by identity mapping
/// conflicts and later protected-operation integrity failures.
#[must_use]
pub fn account_access_unavailable_error_response(
    correlation_id: &RequestCorrelationId,
) -> Response {
    render(
        IdentityErrorMapping {
            status: StatusCode::CONFLICT,
            code: "account_access_unavailable",
            message_id: "error.account_access_unavailable",
            shape: EnvelopeShape::NonRetryableConflict,
        },
        correlation_id,
    )
}

#[must_use]
pub fn authorize_active_user_error_response(
    error: AuthorizeActiveUserError,
    correlation_id: &RequestCorrelationId,
) -> Response {
    let result_code = match error {
        AuthorizeActiveUserError::Disabled => "account_disabled",
        AuthorizeActiveUserError::Deleted => "account_deleted",
        AuthorizeActiveUserError::AuditPersistenceUnavailable => "identity_unavailable",
    };
    ObservabilitySignals::process()
        .record_authorize_active_user(result_code, correlation_id.as_str());
    render(map_authorize_active_user_error(error), correlation_id)
}

/// Vocabulary contract error codes (`specs/018-vocabulary-core/contracts/v1/errors.tsp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VocabularyError {
    InvalidInput,
    InvalidCursor,
    NotFound,
    LanguageNotInSet,
    OnboardingIncomplete,
    OperationConflict,
    LanguageSetChanged,
    KnowledgeChanged,
    NoTranslations,
    VocabularyLimitReached,
    LanguageNotMissing,
    RateLimited,
    TemporarilyUnavailable,
}

impl VocabularyError {
    /// Contract status, `code` and `messageId`.
    #[must_use]
    pub const fn mapping(self) -> (StatusCode, &'static str, &'static str) {
        match self {
            Self::InvalidInput => (
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "error.invalid_input",
            ),
            Self::InvalidCursor => (
                StatusCode::BAD_REQUEST,
                "invalid_cursor",
                "error.invalid_cursor",
            ),
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found", "error.not_found"),
            Self::LanguageNotInSet => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "language_not_in_set",
                "error.language_not_in_set",
            ),
            Self::OnboardingIncomplete => (
                StatusCode::CONFLICT,
                "onboarding_incomplete",
                "error.onboarding_incomplete",
            ),
            Self::OperationConflict => (
                StatusCode::CONFLICT,
                "operation_conflict",
                "error.operation_conflict",
            ),
            Self::LanguageSetChanged => (
                StatusCode::CONFLICT,
                "language_set_changed",
                "error.language_set_changed",
            ),
            Self::KnowledgeChanged => (
                StatusCode::CONFLICT,
                "knowledge_changed",
                "error.knowledge_changed",
            ),
            Self::NoTranslations => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "no_translations",
                "error.no_translations",
            ),
            Self::VocabularyLimitReached => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "vocabulary_limit_reached",
                "error.vocabulary_limit_reached",
            ),
            Self::LanguageNotMissing => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "language_not_missing",
                "error.language_not_missing",
            ),
            Self::RateLimited => (
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                "error.rate_limited",
            ),
            Self::TemporarilyUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "temporarily_unavailable",
                "error.temporarily_unavailable",
            ),
        }
    }
}

/// Vocabulary error envelope with `Cache-Control: no-store` (contract `errors.tsp`).
#[must_use]
pub fn vocabulary_error_response(
    error: VocabularyError,
    correlation_id: &RequestCorrelationId,
) -> Response {
    let (status, code, message_id) = error.mapping();
    let mut response = api_error_response(status, code, message_id, correlation_id);
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}

#[derive(Serialize)]
struct NonRetryableConflictContext {
    retryable: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountAccessUnavailableEnvelope<'a> {
    code: &'a str,
    message_id: &'a str,
    correlation_id: &'a str,
    context: NonRetryableConflictContext,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EligibilityUnavailableEnvelope<'a> {
    code: &'a str,
    message_id: &'a str,
    correlation_id: &'a str,
    decision_kind: &'a str,
}

fn render(mapping: IdentityErrorMapping, correlation_id: &RequestCorrelationId) -> Response {
    match mapping.shape {
        EnvelopeShape::Base => api_error_response(
            mapping.status,
            mapping.code,
            mapping.message_id,
            correlation_id,
        ),
        EnvelopeShape::NonRetryableConflict => (
            mapping.status,
            Json(AccountAccessUnavailableEnvelope {
                code: mapping.code,
                message_id: mapping.message_id,
                correlation_id: correlation_id.as_str(),
                context: NonRetryableConflictContext { retryable: false },
            }),
        )
            .into_response(),
        EnvelopeShape::Eligibility(kind) => (
            mapping.status,
            Json(EligibilityUnavailableEnvelope {
                code: mapping.code,
                message_id: mapping.message_id,
                correlation_id: correlation_id.as_str(),
                decision_kind: kind.as_str(),
            }),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;

    const CORRELATION: &str = "11111111-2222-4333-8444-555555555555";
    const DISCLOSURE_FORBIDDEN: &[&str] = &[
        "error",
        "internalError",
        "sql",
        "issuer",
        "subject",
        "token",
        "mapping",
        "mappingConflict",
        "productUserId",
        "lifecycle",
        "policyPrincipalId",
    ];

    fn correlation() -> RequestCorrelationId {
        RequestCorrelationId::new(CORRELATION.to_owned()).expect("valid correlation id")
    }

    async fn body_json(response: Response) -> (StatusCode, serde_json::Value) {
        let status = response.status();
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        (status, serde_json::from_slice(&bytes).expect("json body"))
    }

    fn assert_no_disclosure(body: &serde_json::Value) {
        let object = body.as_object().expect("object");
        for key in DISCLOSURE_FORBIDDEN {
            assert!(
                !object.contains_key(*key),
                "public envelope must omit `{key}`"
            );
        }
        let serialized = body.to_string().to_lowercase();
        for leaked in [
            "internalerror",
            "sql",
            "issuer",
            "subject",
            "token",
            "mappingconflict",
            "productuserid",
            "lifecycle",
            "policyprincipalid",
            "postgres",
            "select ",
        ] {
            assert!(
                !serialized.contains(leaked),
                "public envelope must not leak `{leaked}`"
            );
        }
    }

    #[test]
    fn resolve_product_user_mapping_matrix_is_exhaustive() {
        let cases: &[(
            IdentityResolutionApplicationError,
            StatusCode,
            &str,
            &str,
            EnvelopeShape,
        )] = &[
            (
                IdentityResolutionApplicationError::ProductAccessDenied,
                StatusCode::FORBIDDEN,
                "identity_not_mappable",
                "error.identity_not_mappable",
                EnvelopeShape::Base,
            ),
            (
                IdentityResolutionApplicationError::RequiredConsentUnsatisfied,
                StatusCode::FORBIDDEN,
                "consent_required",
                "error.consent_required",
                EnvelopeShape::Base,
            ),
            (
                IdentityResolutionApplicationError::AccountDisabled,
                StatusCode::FORBIDDEN,
                "account_disabled",
                "error.account_disabled",
                EnvelopeShape::Base,
            ),
            (
                IdentityResolutionApplicationError::AccountDeleted,
                StatusCode::FORBIDDEN,
                "account_deleted",
                "error.account_deleted",
                EnvelopeShape::Base,
            ),
            (
                IdentityResolutionApplicationError::MappingConflict,
                StatusCode::CONFLICT,
                "account_access_unavailable",
                "error.account_access_unavailable",
                EnvelopeShape::NonRetryableConflict,
            ),
            (
                IdentityResolutionApplicationError::EligibilityUnavailable(
                    EligibilityDecisionKind::ProductAccess,
                ),
                StatusCode::SERVICE_UNAVAILABLE,
                "eligibility_unavailable",
                "error.eligibility_unavailable",
                EnvelopeShape::Eligibility(EligibilityDecisionKind::ProductAccess),
            ),
            (
                IdentityResolutionApplicationError::EligibilityUnavailable(
                    EligibilityDecisionKind::RequiredConsent,
                ),
                StatusCode::SERVICE_UNAVAILABLE,
                "eligibility_unavailable",
                "error.eligibility_unavailable",
                EnvelopeShape::Eligibility(EligibilityDecisionKind::RequiredConsent),
            ),
            (
                IdentityResolutionApplicationError::PolicyDecisionUnavailable,
                StatusCode::SERVICE_UNAVAILABLE,
                "identity_unavailable",
                "error.identity_unavailable",
                EnvelopeShape::Base,
            ),
            (
                IdentityResolutionApplicationError::TombstoneDependencyUnavailable,
                StatusCode::SERVICE_UNAVAILABLE,
                "identity_unavailable",
                "error.identity_unavailable",
                EnvelopeShape::Base,
            ),
            (
                IdentityResolutionApplicationError::MappingStorageUnavailable,
                StatusCode::SERVICE_UNAVAILABLE,
                "identity_unavailable",
                "error.identity_unavailable",
                EnvelopeShape::Base,
            ),
            (
                IdentityResolutionApplicationError::AuditPersistenceUnavailable,
                StatusCode::SERVICE_UNAVAILABLE,
                "identity_unavailable",
                "error.identity_unavailable",
                EnvelopeShape::Base,
            ),
            (
                IdentityResolutionApplicationError::TransactionFinalizationUnavailable,
                StatusCode::SERVICE_UNAVAILABLE,
                "identity_unavailable",
                "error.identity_unavailable",
                EnvelopeShape::Base,
            ),
            (
                IdentityResolutionApplicationError::InvalidInternalState,
                StatusCode::SERVICE_UNAVAILABLE,
                "identity_unavailable",
                "error.identity_unavailable",
                EnvelopeShape::Base,
            ),
        ];

        for (error, status, code, message_id, shape) in cases {
            let mapping = map_resolve_product_user_error(*error);
            assert_eq!(mapping.status, *status, "status for {error:?}");
            assert_eq!(mapping.code, *code, "code for {error:?}");
            assert_eq!(mapping.message_id, *message_id, "messageId for {error:?}");
            assert_eq!(mapping.shape, *shape, "shape for {error:?}");
        }
    }

    #[test]
    fn authorize_active_user_mapping_matrix_is_exhaustive() {
        let cases: &[(AuthorizeActiveUserError, StatusCode, &str, &str)] = &[
            (
                AuthorizeActiveUserError::Disabled,
                StatusCode::FORBIDDEN,
                "account_disabled",
                "error.account_disabled",
            ),
            (
                AuthorizeActiveUserError::Deleted,
                StatusCode::FORBIDDEN,
                "account_deleted",
                "error.account_deleted",
            ),
            (
                AuthorizeActiveUserError::AuditPersistenceUnavailable,
                StatusCode::SERVICE_UNAVAILABLE,
                "identity_unavailable",
                "error.identity_unavailable",
            ),
        ];

        for (error, status, code, message_id) in cases {
            let mapping = map_authorize_active_user_error(*error);
            assert_eq!(mapping.status, *status, "status for {error:?}");
            assert_eq!(mapping.code, *code, "code for {error:?}");
            assert_eq!(mapping.message_id, *message_id, "messageId for {error:?}");
            assert_eq!(mapping.shape, EnvelopeShape::Base, "shape for {error:?}");
        }
    }

    #[test]
    fn infrastructure_failures_do_not_use_access_unavailable() {
        for error in [
            IdentityResolutionApplicationError::AuditPersistenceUnavailable,
            IdentityResolutionApplicationError::MappingStorageUnavailable,
            IdentityResolutionApplicationError::TombstoneDependencyUnavailable,
            IdentityResolutionApplicationError::PolicyDecisionUnavailable,
            IdentityResolutionApplicationError::TransactionFinalizationUnavailable,
            IdentityResolutionApplicationError::InvalidInternalState,
        ] {
            let mapping = map_resolve_product_user_error(error);
            assert_eq!(mapping.code, "identity_unavailable");
            assert_eq!(mapping.status, StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(mapping.shape, EnvelopeShape::Base);
        }
    }

    #[test]
    fn lifecycle_audit_failure_maps_to_mapping_unavailable() {
        assert_eq!(
            map_authorize_active_user_error(AuthorizeActiveUserError::AuditPersistenceUnavailable)
                .code,
            "identity_unavailable"
        );
    }

    #[tokio::test]
    async fn resolve_and_authorize_responses_share_canonical_vocabulary() {
        let resolve_disabled = resolve_product_user_error_response(
            IdentityResolutionApplicationError::AccountDisabled,
            &correlation(),
        );
        let authorize_disabled = authorize_active_user_error_response(
            AuthorizeActiveUserError::Disabled,
            &correlation(),
        );
        let (resolve_status, resolve_body) = body_json(resolve_disabled).await;
        let (authorize_status, authorize_body) = body_json(authorize_disabled).await;
        assert_eq!(resolve_status, authorize_status);
        assert_eq!(resolve_body, authorize_body);

        let resolve_deleted = resolve_product_user_error_response(
            IdentityResolutionApplicationError::AccountDeleted,
            &correlation(),
        );
        let authorize_deleted =
            authorize_active_user_error_response(AuthorizeActiveUserError::Deleted, &correlation());
        let (_, resolve_body) = body_json(resolve_deleted).await;
        let (_, authorize_body) = body_json(authorize_deleted).await;
        assert_eq!(resolve_body, authorize_body);

        let resolve_unavailable = resolve_product_user_error_response(
            IdentityResolutionApplicationError::AuditPersistenceUnavailable,
            &correlation(),
        );
        let authorize_unavailable = authorize_active_user_error_response(
            AuthorizeActiveUserError::AuditPersistenceUnavailable,
            &correlation(),
        );
        let (_, resolve_body) = body_json(resolve_unavailable).await;
        let (_, authorize_body) = body_json(authorize_unavailable).await;
        assert_eq!(resolve_body, authorize_body);
    }

    #[tokio::test]
    async fn vocabulary_errors_use_contract_statuses_and_no_store() {
        let cases = [
            (VocabularyError::InvalidInput, 400, "invalid_input"),
            (VocabularyError::InvalidCursor, 400, "invalid_cursor"),
            (VocabularyError::NotFound, 404, "not_found"),
            (
                VocabularyError::OnboardingIncomplete,
                409,
                "onboarding_incomplete",
            ),
            (
                VocabularyError::OperationConflict,
                409,
                "operation_conflict",
            ),
            (
                VocabularyError::LanguageSetChanged,
                409,
                "language_set_changed",
            ),
            (VocabularyError::KnowledgeChanged, 409, "knowledge_changed"),
            (
                VocabularyError::LanguageNotInSet,
                422,
                "language_not_in_set",
            ),
            (VocabularyError::NoTranslations, 422, "no_translations"),
            (
                VocabularyError::VocabularyLimitReached,
                422,
                "vocabulary_limit_reached",
            ),
            (
                VocabularyError::LanguageNotMissing,
                422,
                "language_not_missing",
            ),
            (VocabularyError::RateLimited, 429, "rate_limited"),
            (
                VocabularyError::TemporarilyUnavailable,
                503,
                "temporarily_unavailable",
            ),
        ];
        for (error, status, code) in cases {
            let response = vocabulary_error_response(error, &correlation());
            assert_eq!(
                response
                    .headers()
                    .get(header::CACHE_CONTROL)
                    .map(|v| v.as_bytes()),
                Some(&b"no-store"[..])
            );
            let (actual, body) = body_json(response).await;
            assert_eq!(actual.as_u16(), status, "{error:?}");
            assert_eq!(body["code"], code);
            assert_eq!(body["messageId"], format!("error.{code}"));
            assert_eq!(body["correlationId"], CORRELATION);
        }
    }

    #[tokio::test]
    async fn mapping_conflict_body_is_non_retryable_without_details() {
        let identity = resolve_product_user_error_response(
            IdentityResolutionApplicationError::MappingConflict,
            &correlation(),
        );
        let shared = account_access_unavailable_error_response(&correlation());
        let (identity_status, identity_body) = body_json(identity).await;
        let (shared_status, shared_body) = body_json(shared).await;
        assert_eq!(identity_status, shared_status);
        assert_eq!(identity_body, shared_body);
        let response = resolve_product_user_error_response(
            IdentityResolutionApplicationError::MappingConflict,
            &correlation(),
        );
        let (status, body) = body_json(response).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code"], "account_access_unavailable");
        assert_eq!(body["messageId"], "error.account_access_unavailable");
        assert_eq!(body["correlationId"], CORRELATION);
        assert_eq!(body["context"]["retryable"], false);
        assert_eq!(body.as_object().expect("object").len(), 4);
        assert_no_disclosure(&body);
    }

    #[tokio::test]
    async fn every_resolve_response_preserves_correlation_and_omits_internal_fields() {
        let errors = [
            IdentityResolutionApplicationError::ProductAccessDenied,
            IdentityResolutionApplicationError::RequiredConsentUnsatisfied,
            IdentityResolutionApplicationError::AccountDisabled,
            IdentityResolutionApplicationError::AccountDeleted,
            IdentityResolutionApplicationError::MappingConflict,
            IdentityResolutionApplicationError::EligibilityUnavailable(
                EligibilityDecisionKind::ProductAccess,
            ),
            IdentityResolutionApplicationError::EligibilityUnavailable(
                EligibilityDecisionKind::RequiredConsent,
            ),
            IdentityResolutionApplicationError::PolicyDecisionUnavailable,
            IdentityResolutionApplicationError::TombstoneDependencyUnavailable,
            IdentityResolutionApplicationError::MappingStorageUnavailable,
            IdentityResolutionApplicationError::AuditPersistenceUnavailable,
            IdentityResolutionApplicationError::TransactionFinalizationUnavailable,
            IdentityResolutionApplicationError::InvalidInternalState,
        ];

        for error in errors {
            let (status, body) =
                body_json(resolve_product_user_error_response(error, &correlation())).await;
            assert!(
                !status.is_success(),
                "{error:?} must map to an error status"
            );
            assert_eq!(body["correlationId"], CORRELATION, "{error:?}");
            assert_no_disclosure(&body);
            let code = body["code"].as_str().expect("code");
            assert_eq!(
                body["messageId"],
                format!("error.{code}"),
                "{error:?} messageId must match TypeSpec"
            );
        }
    }
}
