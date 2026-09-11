//! Provider-neutral bearer authentication middleware.
//!
//! Full verification (`require_external_auth`) is installed by later composition.
//! Guided routes install [`reject_oversized_bearer`] for the FR-SEC-002 16 KiB JWT bound.

use std::fmt;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use identity_access::application::ports::{
    ExternalTokenVerificationError, ExternalTokenVerifier, MAX_SECRET_BEARER_TOKEN_BYTES,
    SecretBearerToken,
};

use crate::observability::ObservabilitySignals;

use super::error_envelope::{CorrelationIdProvider, RequestCorrelationId, api_error_response};

/// Maximum field bytes: exact JWT ceiling plus the one `Bearer ` framing sequence.
///
/// FR-SEC-002 applies the 16 KiB ceiling to JWT bytes. This framing bound prevents an
/// unbounded intermediate allocation while still accepting a token exactly at its ceiling.
pub const MAX_AUTHORIZATION_FIELD_BYTES: usize = MAX_SECRET_BEARER_TOKEN_BYTES + b"Bearer ".len();

/// Correlation used only when an oversized Authorization header is rejected before
/// correlation middleware has attached a request ID.
const OVERSIZED_BEARER_FALLBACK_CORRELATION: &str = "00000000-0000-4000-8000-000000000000";

/// Provider-neutral authentication state plus the bounded correlation fallback seam.
#[derive(Clone)]
pub struct ExternalAuthState {
    verifier: Arc<dyn ExternalTokenVerifier>,
    correlation_ids: Arc<dyn CorrelationIdProvider>,
}

impl ExternalAuthState {
    #[must_use]
    pub fn new(
        verifier: Arc<dyn ExternalTokenVerifier>,
        correlation_ids: Arc<dyn CorrelationIdProvider>,
    ) -> Self {
        Self {
            verifier,
            correlation_ids,
        }
    }
}

impl fmt::Debug for ExternalAuthState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExternalAuthState")
            .field("verifier", &"ExternalTokenVerifier(REDACTED)")
            .field("correlation_ids", &self.correlation_ids)
            .finish()
    }
}

/// True when any `Authorization` field or Bearer credential exceeds FR-SEC-002 (16 KiB).
///
/// Missing Authorization is not oversized; later auth middleware still fail-closes.
#[must_use]
pub fn authorization_exceeds_jwt_limit(headers: &HeaderMap) -> bool {
    headers
        .get_all(AUTHORIZATION)
        .iter()
        .any(|value| authorization_field_exceeds_jwt_limit(value.as_bytes()))
}

fn authorization_field_exceeds_jwt_limit(field: &[u8]) -> bool {
    if field.len() > MAX_AUTHORIZATION_FIELD_BYTES {
        return true;
    }
    bearer_credential_bytes(field)
        .is_some_and(|credential| credential.len() > MAX_SECRET_BEARER_TOKEN_BYTES)
}

fn bearer_credential_bytes(field: &[u8]) -> Option<&[u8]> {
    if field.len() <= b"Bearer ".len()
        || !field
            .get(..6)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case(b"Bearer"))
        || field.get(6) != Some(&b' ')
    {
        return None;
    }
    Some(&field[7..])
}

/// Reject Authorization headers whose JWT/bearer bytes exceed 16 KiB before handlers run.
///
/// Missing or undersized credentials pass through so later verification can fail closed.
pub async fn reject_oversized_bearer(request: Request, next: Next) -> Response {
    if !authorization_exceeds_jwt_limit(request.headers()) {
        return next.run(request).await;
    }
    authentication_error(
        AuthenticationPublicError::Invalid,
        oversized_bearer_correlation(&request),
    )
}

fn oversized_bearer_correlation(request: &Request) -> RequestCorrelationId {
    request
        .extensions()
        .get::<RequestCorrelationId>()
        .cloned()
        .unwrap_or_else(|| {
            RequestCorrelationId::new(OVERSIZED_BEARER_FALLBACK_CORRELATION.to_owned())
                .expect("fallback correlation is a valid UUID")
        })
}

/// Require exactly one bounded bearer credential and attach its verified principal.
pub async fn require_external_auth(
    State(state): State<ExternalAuthState>,
    mut request: Request,
    next: Next,
) -> Response {
    let token = match parse_authorization(request.headers()) {
        Ok(token) => token,
        Err(HeaderAuthenticationError::Missing) => {
            return authentication_error(
                AuthenticationPublicError::Required,
                request_correlation_id(&request, &state),
            );
        }
        Err(HeaderAuthenticationError::Invalid) => {
            return authentication_error(
                AuthenticationPublicError::Invalid,
                request_correlation_id(&request, &state),
            );
        }
    };

    match state.verifier.verify(&token).await {
        Ok(principal) => {
            request.extensions_mut().insert(principal);
            next.run(request).await
        }
        Err(ExternalTokenVerificationError::ExpiredCredential) => authentication_error(
            AuthenticationPublicError::Expired,
            request_correlation_id(&request, &state),
        ),
        Err(ExternalTokenVerificationError::InvalidCredential) => authentication_error(
            AuthenticationPublicError::Invalid,
            request_correlation_id(&request, &state),
        ),
        Err(ExternalTokenVerificationError::Unavailable) => authentication_error(
            AuthenticationPublicError::Unavailable,
            request_correlation_id(&request, &state),
        ),
    }
}

fn request_correlation_id(request: &Request, state: &ExternalAuthState) -> RequestCorrelationId {
    request
        .extensions()
        .get::<RequestCorrelationId>()
        .cloned()
        .unwrap_or_else(|| state.correlation_ids.next_correlation_id())
}

fn parse_authorization(
    headers: &HeaderMap,
) -> Result<SecretBearerToken, HeaderAuthenticationError> {
    let mut values = headers.get_all(AUTHORIZATION).iter();
    let value = values.next().ok_or(HeaderAuthenticationError::Missing)?;
    if values.next().is_some() {
        return Err(HeaderAuthenticationError::Invalid);
    }

    let field = value.as_bytes();
    if authorization_field_exceeds_jwt_limit(field)
        || field
            .iter()
            .any(|byte| byte.is_ascii_control() && *byte != b'\t')
    {
        return Err(HeaderAuthenticationError::Invalid);
    }
    let Some(credential) = bearer_credential_bytes(field) else {
        return Err(HeaderAuthenticationError::Invalid);
    };

    if credential.is_empty()
        || credential.contains(&b',')
        || credential
            .iter()
            .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
    {
        return Err(HeaderAuthenticationError::Invalid);
    }
    let plaintext =
        String::from_utf8(credential.to_vec()).map_err(|_| HeaderAuthenticationError::Invalid)?;
    SecretBearerToken::new(plaintext).map_err(|_| HeaderAuthenticationError::Invalid)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HeaderAuthenticationError {
    Missing,
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuthenticationPublicError {
    Required,
    Expired,
    Invalid,
    Unavailable,
}

impl AuthenticationPublicError {
    const fn status(self) -> StatusCode {
        match self {
            Self::Required | Self::Expired | Self::Invalid => StatusCode::UNAUTHORIZED,
            Self::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    const fn code(self) -> &'static str {
        match self {
            Self::Required => "authentication_required",
            Self::Expired => "token_expired",
            Self::Invalid => "invalid_token",
            Self::Unavailable => "authentication_unavailable",
        }
    }

    const fn message_id(self) -> &'static str {
        match self {
            Self::Required => "error.authentication_required",
            Self::Expired => "error.token_expired",
            Self::Invalid => "error.invalid_token",
            Self::Unavailable => "error.authentication_unavailable",
        }
    }
}

fn authentication_error(
    error: AuthenticationPublicError,
    correlation_id: RequestCorrelationId,
) -> Response {
    ObservabilitySignals::process().record_authentication(error.code(), correlation_id.as_str());
    let status = error.status();
    let mut response =
        api_error_response(status, error.code(), error.message_id(), &correlation_id);
    if status == StatusCode::UNAUTHORIZED {
        response
            .headers_mut()
            .insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::Body;
    use axum::http::Request;
    use axum::middleware;
    use axum::routing::get;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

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
}
