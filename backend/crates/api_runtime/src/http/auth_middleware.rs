//! Provider-neutral bearer authentication middleware.
//!
//! This module is intentionally not installed on the router shell in Phase 9.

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

use super::error_envelope::{CorrelationIdProvider, RequestCorrelationId, api_error_response};

/// Maximum field bytes: exact JWT ceiling plus the one `Bearer ` framing sequence.
///
/// FR-SEC-002 applies the 16 KiB ceiling to JWT bytes. This framing bound prevents an
/// unbounded intermediate allocation while still accepting a token exactly at its ceiling.
pub const MAX_AUTHORIZATION_FIELD_BYTES: usize = MAX_SECRET_BEARER_TOKEN_BYTES + b"Bearer ".len();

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
    if field.len() > MAX_AUTHORIZATION_FIELD_BYTES
        || field
            .iter()
            .any(|byte| byte.is_ascii_control() && *byte != b'\t')
    {
        return Err(HeaderAuthenticationError::Invalid);
    }
    if field.len() <= b"Bearer ".len()
        || !field
            .get(..6)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case(b"Bearer"))
        || field.get(6) != Some(&b' ')
    {
        return Err(HeaderAuthenticationError::Invalid);
    }

    let credential = &field[7..];
    if credential.is_empty()
        || credential.len() > MAX_SECRET_BEARER_TOKEN_BYTES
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
