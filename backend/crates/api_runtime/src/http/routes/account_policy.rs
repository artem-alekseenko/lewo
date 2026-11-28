//! Verified-principal-only policy HTTP surface, deliberately before ProductUser mapping.
use account_policy::{
    application::{ExactDocument, Mutation, PolicyError, PolicyState},
    interface::AccountPolicyRuntime,
};
use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use identity_access::application::ports::VerifiedExternalPrincipal;
use serde::Deserialize;
use tracing::Instrument;

use crate::http::error_envelope::RequestCorrelationId;

/// TypeSpec policy bodies are small; a tighter cap than profile mutations still
/// admits valid accept/choices/withdraw documents.
const POLICY_MAX_BODY_BYTES: usize = 8192;

pub fn routes(runtime: AccountPolicyRuntime) -> Router {
    Router::new()
        .route("/api/v1/account-policy", get(sync))
        .route("/api/v1/account-policy/sync", post(sync))
        .route("/api/v1/account-policy/accept", post(accept))
        .route("/api/v1/account-policy/choices", post(choices))
        .route("/api/v1/account-policy/withdraw", post(withdraw))
        .layer(middleware::from_fn(correlate_policy_request))
        .layer(DefaultBodyLimit::max(POLICY_MAX_BODY_BYTES))
        .layer(middleware::from_fn(policy_error_surface))
        .with_state(runtime)
}

/// Parent span for policy handlers. Correlation is a log/trace field only.
async fn correlate_policy_request(request: Request, next: Next) -> Response {
    let correlation = request
        .extensions()
        .get::<RequestCorrelationId>()
        .map(RequestCorrelationId::as_str)
        .unwrap_or("")
        .to_owned();
    let span = tracing::info_span!(
        "account_policy.sync",
        operation_class = "account_policy_sync",
        correlation_id = correlation.as_str(),
    );
    next.run(request).instrument(span).await
}

/// Cache-Control: no-store on every policy response, and TypeSpec `{code}` bodies
/// for bounded auth/rate/unavailable errors (FR-010, FR-016).
pub(crate) async fn policy_error_surface(request: Request, next: Next) -> Response {
    bound_policy_error_response(next.run(request).await)
}

fn bound_policy_error_response(mut response: Response) -> Response {
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    let code = match response.status() {
        StatusCode::BAD_REQUEST => Some("invalid_request"),
        StatusCode::UNAUTHORIZED => Some("authentication_required"),
        StatusCode::CONFLICT => Some("operation_conflict"),
        StatusCode::TOO_MANY_REQUESTS => Some("rate_limit_exceeded"),
        StatusCode::SERVICE_UNAVAILABLE => Some("policy_unavailable"),
        _ => None,
    };
    let Some(code) = code else {
        return response;
    };
    *response.body_mut() = Body::from(format!(r#"{{"code":"{code}"}}"#));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json"),
    );
    response.headers_mut().remove(header::CONTENT_LENGTH);
    response
}

fn with_no_store(mut response: Response) -> Response {
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}

fn response(result: Result<PolicyState, PolicyError>) -> Response {
    with_no_store(match result {
        Ok(state) => Json(state).into_response(),
        Err(error) => {
            let (status, code) = match error {
                PolicyError::InvalidRequest => (StatusCode::BAD_REQUEST, "invalid_request"),
                PolicyError::Conflict => (StatusCode::CONFLICT, "operation_conflict"),
                PolicyError::Unavailable => (StatusCode::SERVICE_UNAVAILABLE, "policy_unavailable"),
            };
            (status, Json(serde_json::json!({"code": code}))).into_response()
        }
    })
}

async fn sync(
    State(runtime): State<AccountPolicyRuntime>,
    Extension(principal): Extension<VerifiedExternalPrincipal>,
) -> Response {
    response(runtime.synchronize(&principal, None).await)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Accept {
    operation_id: String,
    documents: Vec<ExactDocument>,
    adult_confirmed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Choices {
    operation_id: String,
    analytics: bool,
    marketing: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Withdraw {
    operation_id: String,
    purpose: String,
}

fn exact_document_is_schema_valid(document: &ExactDocument) -> bool {
    matches!(document.purpose.as_str(), "terms" | "privacy")
        && (1..=128).contains(&document.version.chars().count())
        && document.digest.len() == 64
        && document
            .digest
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn accept_mutation(
    body: Result<Json<Accept>, axum::extract::rejection::JsonRejection>,
) -> Result<(String, Mutation), PolicyError> {
    let Ok(Json(accept)) = body else {
        return Err(PolicyError::InvalidRequest);
    };
    if !accept.adult_confirmed
        || accept.documents.len() != 2
        || accept
            .documents
            .iter()
            .any(|document| !exact_document_is_schema_valid(document))
    {
        return Err(PolicyError::InvalidRequest);
    }
    Ok((
        accept.operation_id,
        Mutation::Accept {
            documents: accept.documents,
            adult_confirmed: true,
        },
    ))
}

fn choices_mutation(
    body: Result<Json<Choices>, axum::extract::rejection::JsonRejection>,
) -> Result<(String, Mutation), PolicyError> {
    let Ok(Json(choices)) = body else {
        return Err(PolicyError::InvalidRequest);
    };
    Ok((
        choices.operation_id,
        Mutation::Choices {
            analytics: choices.analytics,
            marketing: choices.marketing,
        },
    ))
}

fn withdraw_mutation(
    body: Result<Json<Withdraw>, axum::extract::rejection::JsonRejection>,
) -> Result<(String, Mutation), PolicyError> {
    let Ok(Json(withdraw)) = body else {
        return Err(PolicyError::InvalidRequest);
    };
    Ok((
        withdraw.operation_id,
        Mutation::Withdraw {
            purpose: withdraw.purpose,
        },
    ))
}

async fn accept(
    State(runtime): State<AccountPolicyRuntime>,
    Extension(principal): Extension<VerifiedExternalPrincipal>,
    body: Result<Json<Accept>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Ok((operation_id, mutation)) = accept_mutation(body) else {
        return response(Err(PolicyError::InvalidRequest));
    };
    response(
        runtime
            .synchronize(&principal, Some((&operation_id, mutation)))
            .await,
    )
}

async fn choices(
    State(runtime): State<AccountPolicyRuntime>,
    Extension(principal): Extension<VerifiedExternalPrincipal>,
    body: Result<Json<Choices>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Ok((operation_id, mutation)) = choices_mutation(body) else {
        return response(Err(PolicyError::InvalidRequest));
    };
    response(
        runtime
            .synchronize(&principal, Some((&operation_id, mutation)))
            .await,
    )
}

async fn withdraw(
    State(runtime): State<AccountPolicyRuntime>,
    Extension(principal): Extension<VerifiedExternalPrincipal>,
    body: Result<Json<Withdraw>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Ok((operation_id, mutation)) = withdraw_mutation(body) else {
        return response(Err(PolicyError::InvalidRequest));
    };
    response(
        runtime
            .synchronize(&principal, Some((&operation_id, mutation)))
            .await,
    )
}

/// Refresh policy on every protected product request before identity resolution.
/// Non-eligible projections and port failures fail closed (FM-003, FM-008, ADR-0001).
pub async fn require_policy(
    State(runtime): State<AccountPolicyRuntime>,
    request: Request,
    next: Next,
) -> Response {
    let Some(principal) = request.extensions().get::<VerifiedExternalPrincipal>() else {
        return with_no_store(
            (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({"code": "authentication_required"})),
            )
                .into_response(),
        );
    };
    let correlation = request
        .extensions()
        .get::<RequestCorrelationId>()
        .map(RequestCorrelationId::as_str)
        .unwrap_or("")
        .to_owned();
    let span = tracing::info_span!(
        "account_policy.sync",
        operation_class = "account_policy_sync",
        correlation_id = correlation.as_str(),
    );
    match runtime.synchronize(principal, None).instrument(span).await {
        Ok(state) if state.state == "eligible" => next.run(request).await,
        Ok(state) => with_no_store((StatusCode::FORBIDDEN, Json(state)).into_response()),
        Err(error) => response(Err(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{Request as HttpRequest, header};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    fn parse_json(raw: &str) -> Result<Accept, serde_json::Error> {
        serde_json::from_str(raw)
    }

    #[test]
    fn accept_rejects_client_supplied_firebase_uid() {
        let body = r#"{
            "operationId":"00000000-0000-4000-8000-000000000001",
            "documents":[
                {"purpose":"terms","version":"test-terms-1","digest":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
                {"purpose":"privacy","version":"test-privacy-1","digest":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}
            ],
            "adultConfirmed":true,
            "firebaseUid":"uid-from-client"
        }"#;
        assert!(parse_json(body).is_err());
    }

    #[test]
    fn accept_rejects_schema_invalid_adult_false_count_and_digest() {
        let valid_docs = r#"[
            {"purpose":"terms","version":"test-terms-1","digest":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
            {"purpose":"privacy","version":"test-privacy-1","digest":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}
        ]"#;
        let adult_false = format!(
            r#"{{"operationId":"00000000-0000-4000-8000-000000000005","documents":{valid_docs},"adultConfirmed":false}}"#
        );
        let parsed = parse_json(&adult_false).expect("bool deserializes");
        assert!(accept_mutation(Ok(Json(parsed))).is_err());

        let single = r#"{
            "operationId":"00000000-0000-4000-8000-000000000006",
            "documents":[{"purpose":"terms","version":"test-terms-1","digest":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}],
            "adultConfirmed":true
        }"#;
        let parsed = parse_json(single).expect("one document deserializes");
        assert!(accept_mutation(Ok(Json(parsed))).is_err());

        let malformed = r#"{
            "operationId":"00000000-0000-4000-8000-000000000007",
            "documents":[
                {"purpose":"terms","version":"test-terms-1","digest":"not-a-sha256-hex-digest"},
                {"purpose":"privacy","version":"test-privacy-1","digest":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}
            ],
            "adultConfirmed":true
        }"#;
        let parsed = parse_json(malformed).expect("malformed digest deserializes as string");
        assert!(accept_mutation(Ok(Json(parsed))).is_err());
    }

    #[tokio::test]
    async fn bounded_errors_contain_only_code() {
        for (error, status, code) in [
            (
                PolicyError::InvalidRequest,
                StatusCode::BAD_REQUEST,
                "invalid_request",
            ),
            (
                PolicyError::Conflict,
                StatusCode::CONFLICT,
                "operation_conflict",
            ),
            (
                PolicyError::Unavailable,
                StatusCode::SERVICE_UNAVAILABLE,
                "policy_unavailable",
            ),
        ] {
            let mapped = response(Err(error));
            assert_eq!(mapped.status(), status);
            assert_eq!(
                mapped
                    .headers()
                    .get(header::CACHE_CONTROL)
                    .and_then(|value| value.to_str().ok()),
                Some("no-store")
            );
            let body = mapped.into_body().collect().await.expect("body").to_bytes();
            let json: serde_json::Value = serde_json::from_slice(&body).expect("json");
            assert_eq!(json, serde_json::json!({"code": code}));
        }
    }

    #[tokio::test]
    async fn policy_error_surface_strips_internal_fields_and_sets_no_store() {
        let app = Router::new()
            .route(
                "/api/v1/account-policy",
                get(|| async {
                    (
                        StatusCode::UNAUTHORIZED,
                        Json(serde_json::json!({
                            "code": "authentication_required",
                            "messageId": "error.authentication_required",
                            "correlationId": "00000000-0000-4000-8000-000000000001"
                        })),
                    )
                }),
            )
            .layer(middleware::from_fn(policy_error_surface));
        let response = app
            .oneshot(
                HttpRequest::builder()
                    .uri("/api/v1/account-policy")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("oneshot");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            response
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|value| value.to_str().ok()),
            Some("no-store")
        );
        let body = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(json, serde_json::json!({"code": "authentication_required"}));
    }

    #[tokio::test]
    async fn policy_ok_response_is_not_rewritten_and_is_no_store() {
        let app = Router::new()
            .route(
                "/api/v1/account-policy",
                get(|| async { Json(serde_json::json!({"state": "consent_required"})) }),
            )
            .layer(middleware::from_fn(policy_error_surface));
        let response = app
            .oneshot(
                HttpRequest::builder()
                    .uri("/api/v1/account-policy")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("oneshot");
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|value| value.to_str().ok()),
            Some("no-store")
        );
        let body = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(json["state"], "consent_required");
    }
}
