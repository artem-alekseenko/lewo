//! Canonical TypeSpec-aligned HTTP error-envelope boundary.

use std::fmt;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use thiserror::Error;

/// Bounded request correlation value supplied by correlation middleware or a provider.
#[derive(Clone, PartialEq, Eq)]
pub struct RequestCorrelationId(Box<str>);

impl RequestCorrelationId {
    pub fn new(value: String) -> Result<Self, RequestCorrelationIdError> {
        let bytes = value.as_bytes();
        if bytes.len() != 36
            || bytes.iter().enumerate().any(|(index, byte)| match index {
                8 | 13 | 18 | 23 => *byte != b'-',
                _ => !byte.is_ascii_hexdigit(),
            })
        {
            return Err(RequestCorrelationIdError);
        }
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for RequestCorrelationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("RequestCorrelationId")
            .field(&self.as_str())
            .finish()
    }
}

/// Invalid or unbounded correlation value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("request correlation ID is invalid")]
pub struct RequestCorrelationIdError;

/// Narrow seam used until the complete correlation middleware is installed.
pub trait CorrelationIdProvider: Send + Sync + fmt::Debug {
    fn next_correlation_id(&self) -> RequestCorrelationId;
}

/// Closed `code` of an `ApiErrorEnvelope` response, kept as a response extension so
/// outer observability middleware can read the outcome without parsing the body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiErrorCode(pub &'static str);

/// Canonical `ApiErrorEnvelope` fields shared by Phase 9 and later error mapping.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiErrorEnvelope<'a> {
    code: &'a str,
    message_id: &'a str,
    correlation_id: &'a str,
}

pub(crate) fn api_error_response(
    status: StatusCode,
    code: &'static str,
    message_id: &'static str,
    correlation_id: &RequestCorrelationId,
) -> Response {
    let mut response = (
        status,
        Json(ApiErrorEnvelope {
            code,
            message_id,
            correlation_id: correlation_id.as_str(),
        }),
    )
        .into_response();
    response.extensions_mut().insert(ApiErrorCode(code));
    response
}
