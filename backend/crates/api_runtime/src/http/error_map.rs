//! Identity/eligibility application-error to TypeSpec envelope mapping (T090).
//!
//! Translates the Phase 11 `identity_access` application errors into the exact public
//! error codes, HTTP statuses, and envelope shapes defined in `contracts/v1/errors.tsp`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use identity_access::application::AuthorizeActiveUserError;
use identity_access::application::ports::identity_resolution_unit_of_work::IdentityResolutionApplicationError;
use identity_access::domain::eligibility::EligibilityDecisionKind;
use serde::Serialize;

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
    render(map_resolve_product_user_error(error), correlation_id)
}

#[must_use]
pub fn authorize_active_user_error_response(
    error: AuthorizeActiveUserError,
    correlation_id: &RequestCorrelationId,
) -> Response {
    render(map_authorize_active_user_error(error), correlation_id)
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

    fn correlation() -> RequestCorrelationId {
        RequestCorrelationId::new("11111111-2222-4333-8444-555555555555".to_owned())
            .expect("valid correlation id")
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

    #[test]
    fn infrastructure_failures_do_not_use_eligibility_unavailable() {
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
        }
    }

    #[test]
    fn lifecycle_audit_failure_maps_to_identity_unavailable() {
        assert_eq!(
            map_authorize_active_user_error(AuthorizeActiveUserError::AuditPersistenceUnavailable)
                .code,
            "identity_unavailable"
        );
    }

    #[tokio::test]
    async fn mapping_conflict_body_is_non_retryable_without_details() {
        let response = resolve_product_user_error_response(
            IdentityResolutionApplicationError::MappingConflict,
            &correlation(),
        );
        let (status, body) = body_json(response).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code"], "account_access_unavailable");
        assert_eq!(body["context"]["retryable"], false);
        assert_eq!(body.as_object().expect("object").len(), 4);
    }
}
