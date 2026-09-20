//! Architecture tests for FR-SEC-002 bearer size limits.
//!
//! These tests must not live under `auth_middleware`: that module name contains the
//! `auth_` registry prefix, which would make Cargo substring execution collide with
//! the architecture suite.

use axum::Router;
use axum::body::Body;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, HeaderValue, Request, StatusCode};
use axum::middleware;
use axum::routing::get;
use http_body_util::BodyExt;
use identity_access::application::ports::MAX_SECRET_BEARER_TOKEN_BYTES;
use tower::ServiceExt;

use super::auth_middleware::{
    MAX_AUTHORIZATION_FIELD_BYTES, OVERSIZED_BEARER_FALLBACK_CORRELATION,
    authorization_exceeds_jwt_limit, reject_oversized_bearer,
};

fn bearer_value(credential_bytes: usize) -> HeaderValue {
    HeaderValue::from_str(&format!("Bearer {}", "a".repeat(credential_bytes)))
        .expect("printable bearer")
}

#[test]
fn architecture_missing_authorization_is_not_oversized() {
    assert!(!authorization_exceeds_jwt_limit(&HeaderMap::new()));
}

#[test]
fn architecture_exact_16_kib_jwt_is_not_oversized() {
    let mut headers = HeaderMap::new();
    headers.insert(AUTHORIZATION, bearer_value(MAX_SECRET_BEARER_TOKEN_BYTES));
    assert!(!authorization_exceeds_jwt_limit(&headers));
    assert_eq!(
        headers.get(AUTHORIZATION).expect("header").as_bytes().len(),
        MAX_AUTHORIZATION_FIELD_BYTES
    );
}

#[test]
fn architecture_jwt_over_16_kib_is_oversized() {
    let mut headers = HeaderMap::new();
    headers.insert(
        AUTHORIZATION,
        bearer_value(MAX_SECRET_BEARER_TOKEN_BYTES + 1),
    );
    assert!(authorization_exceeds_jwt_limit(&headers));
}

async fn send(app: Router, authorization: Option<HeaderValue>) -> (StatusCode, String) {
    let mut builder = Request::builder().uri("/");
    if let Some(value) = authorization {
        builder = builder.header(AUTHORIZATION, value);
    }
    let response = app
        .oneshot(builder.body(Body::empty()).expect("request"))
        .await
        .expect("oneshot");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    (status, String::from_utf8(bytes.to_vec()).expect("utf8"))
}

fn size_limited_router() -> Router {
    Router::new()
        .route("/", get(|| async { StatusCode::NO_CONTENT }))
        .layer(middleware::from_fn(reject_oversized_bearer))
}

#[tokio::test]
async fn architecture_oversized_bearer_is_rejected_before_the_handler() {
    let (status, body) = send(
        size_limited_router(),
        Some(bearer_value(MAX_SECRET_BEARER_TOKEN_BYTES + 1)),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body.contains("\"code\":\"invalid_token\""));
    assert!(body.contains(OVERSIZED_BEARER_FALLBACK_CORRELATION));
}

#[tokio::test]
async fn architecture_missing_and_exact_limit_bearers_reach_the_handler() {
    let (status, body) = send(size_limited_router(), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(body.is_empty());

    let (status, body) = send(
        size_limited_router(),
        Some(bearer_value(MAX_SECRET_BEARER_TOKEN_BYTES)),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(body.is_empty());
}
