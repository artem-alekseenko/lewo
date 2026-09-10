//! JSON decode and collection limits for untrusted request bodies (T138, FR-SEC-002).
//!
//! TypeSpec `@maxLength` / `@maxItems` ceilings and a shallow configured nesting depth
//! are enforced while streaming JSON, before typed deserialization. Aggregate HTTP byte
//! limits (16 KiB JWT/event, 64 KiB mutation, 256 KiB ScreenDocument) remain separate
//! and are never inferred from these member bounds.
//!
//! Router registration is [`crate::http::router::with_guided_route_controls`]
//! (guided) and [`crate::http::router::with_full_route_controls`] (full composition).

use std::cell::Cell;
use std::fmt;

use axum::Json;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::http::header::{self, HeaderMap};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use http_body_util::{BodyExt, LengthLimitError, Limited};
use serde::Serialize;
use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use thiserror::Error;

use crate::config::settings::DEFAULT_PROFILE_MUTATION_MAX_BYTES;
use crate::http::error_envelope::RequestCorrelationId;

/// Largest TypeSpec `@maxLength` in the v1 contract (`OpaqueTimingToken`).
pub const MAX_TYPESPEC_STRING_CHARS: u32 = 4096;
/// Largest TypeSpec `@maxItems` in the v1 contract (`LanguageCatalogSnapshot.languages`).
pub const MAX_TYPESPEC_COLLECTION_ITEMS: u32 = 512;
/// Shallow JSON object/array nesting ceiling. Valid v1 request documents stay well below this.
pub const DEFAULT_JSON_NESTING_DEPTH: u32 = 8;
/// Fail-closed buffer cap matching the largest approved request body (profile mutation).
pub const MAX_JSON_DECODE_BODY_BYTES: usize = DEFAULT_PROFILE_MUTATION_MAX_BYTES as usize;

const OVERSIZED_DECODE_FALLBACK_CORRELATION: &str = "00000000-0000-4000-8000-000000000000";

/// Configured decode ceilings. Defaults are the approved TypeSpec / nesting bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeLimits {
    pub max_string_chars: u32,
    pub max_collection_items: u32,
    pub max_nesting_depth: u32,
}

impl DecodeLimits {
    /// Approved FR-SEC-002 / TypeSpec ceilings plus the shallow nesting default.
    #[must_use]
    pub const fn approved() -> Self {
        Self {
            max_string_chars: MAX_TYPESPEC_STRING_CHARS,
            max_collection_items: MAX_TYPESPEC_COLLECTION_ITEMS,
            max_nesting_depth: DEFAULT_JSON_NESTING_DEPTH,
        }
    }
}

impl Default for DecodeLimits {
    fn default() -> Self {
        Self::approved()
    }
}

/// Which configured decode bound was exceeded. Never carries the rejected payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum DecodeLimitKind {
    #[error("JSON nesting exceeds {max_allowed}")]
    Nesting { max_allowed: u32 },
    #[error("JSON collection exceeds {max_allowed}")]
    Collection { max_allowed: u32 },
    #[error("JSON string exceeds {max_allowed}")]
    String { max_allowed: u32 },
    #[error("JSON body exceeds {max_allowed} bytes")]
    BodyBytes { max_allowed: u32 },
}

impl DecodeLimitKind {
    #[must_use]
    pub const fn max_allowed(self) -> u32 {
        match self {
            Self::Nesting { max_allowed }
            | Self::Collection { max_allowed }
            | Self::String { max_allowed }
            | Self::BodyBytes { max_allowed } => max_allowed,
        }
    }
}

/// Result of inspecting a JSON document without allocating the typed payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum InspectJsonError {
    #[error("{0}")]
    Limit(DecodeLimitKind),
    #[error("JSON document is invalid")]
    InvalidJson,
}

/// True when `len` exceeds a caller-supplied TypeSpec `@maxItems` bound.
#[must_use]
pub fn collection_exceeds_bound(len: usize, max_items: u32) -> bool {
    u32::try_from(len).is_ok_and(|count| count > max_items) || u32::try_from(len).is_err()
}

/// True when `value` exceeds a caller-supplied TypeSpec `@maxLength` bound.
#[must_use]
pub fn string_exceeds_bound(value: &str, max_chars: u32) -> bool {
    let count = value.chars().count();
    u32::try_from(count).is_ok_and(|count| count > max_chars) || u32::try_from(count).is_err()
}

/// Walk `bytes` as JSON and reject TypeSpec string/collection or nesting overflow.
///
/// Syntax errors are [`InspectJsonError::InvalidJson`] with no payload snippet.
/// Aggregate body size is not derived from member bounds; callers that already
/// bounded the buffer may still pass a document whose UTF-8 length is large.
pub fn inspect_json_bytes(bytes: &[u8], limits: DecodeLimits) -> Result<(), InspectJsonError> {
    let exceeded = Cell::new(None);
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    let visitor = BoundedVisitor {
        limits,
        depth: 1,
        exceeded: &exceeded,
    };
    match deserializer.deserialize_any(visitor) {
        Ok(()) => deserializer
            .end()
            .map_err(|_| InspectJsonError::InvalidJson),
        Err(_) => Err(exceeded
            .take()
            .map(InspectJsonError::Limit)
            .unwrap_or(InspectJsonError::InvalidJson)),
    }
}

/// Reject JSON requests that exceed configured decode/collection/nesting limits.
///
/// Non-JSON and empty bodies pass through. Invalid JSON also passes through so the
/// route handler can map schema errors. Body buffering is capped at the approved
/// 64 KiB mutation aggregate, which is not computed from string or collection members.
pub async fn reject_decode_limit_exceeded(request: Request, next: Next) -> Response {
    reject_decode_limit_exceeded_with(DecodeLimits::approved(), request, next).await
}

/// Same as [`reject_decode_limit_exceeded`] with caller-supplied ceilings.
pub async fn reject_decode_limit_exceeded_with(
    limits: DecodeLimits,
    request: Request,
    next: Next,
) -> Response {
    if !json_content_type_is_json(request.headers()) {
        return next.run(request).await;
    }
    let correlation_id = request_correlation_id(&request);
    let (parts, body) = request.into_parts();
    let collected = match Limited::new(body, MAX_JSON_DECODE_BODY_BYTES)
        .collect()
        .await
    {
        Ok(collected) => collected,
        Err(error) => {
            let kind = if error.downcast_ref::<LengthLimitError>().is_some() {
                DecodeLimitKind::BodyBytes {
                    max_allowed: DEFAULT_PROFILE_MUTATION_MAX_BYTES,
                }
            } else {
                return next.run(Request::from_parts(parts, Body::empty())).await;
            };
            return input_limit_exceeded_response(&correlation_id, kind);
        }
    };
    let bytes = collected.to_bytes();
    if !bytes.is_empty() {
        match inspect_json_bytes(&bytes, limits) {
            Ok(()) | Err(InspectJsonError::InvalidJson) => {}
            Err(InspectJsonError::Limit(kind)) => {
                return input_limit_exceeded_response(&correlation_id, kind);
            }
        }
    }
    next.run(Request::from_parts(parts, Body::from(bytes)))
        .await
}

/// TypeSpec `input_limit_exceeded` envelope (HTTP 413). Context never echoes the input.
#[must_use]
pub fn input_limit_exceeded_response(
    correlation_id: &RequestCorrelationId,
    kind: DecodeLimitKind,
) -> Response {
    (
        StatusCode::PAYLOAD_TOO_LARGE,
        Json(InputLimitErrorBody {
            code: "input_limit_exceeded",
            message_id: "error.input_limit_exceeded",
            correlation_id: correlation_id.as_str(),
            context: InputLimitContext {
                max_allowed: kind.max_allowed(),
                retryable: false,
            },
        }),
    )
        .into_response()
}

/// True when `Content-Type` is JSON (`application/json` or `+json` suffix).
#[must_use]
pub fn json_content_type_is_json(headers: &HeaderMap) -> bool {
    let Some(Ok(value)) = headers
        .get(header::CONTENT_TYPE)
        .map(header::HeaderValue::to_str)
    else {
        return false;
    };
    let essence = value.split(';').next().unwrap_or("").trim().as_bytes();
    essence.eq_ignore_ascii_case(b"application/json")
        || (essence.len() >= 17
            && essence[..12].eq_ignore_ascii_case(b"application/")
            && essence[essence.len() - 5..].eq_ignore_ascii_case(b"+json"))
}

fn request_correlation_id(request: &Request) -> RequestCorrelationId {
    request
        .extensions()
        .get::<RequestCorrelationId>()
        .cloned()
        .unwrap_or_else(|| {
            RequestCorrelationId::new(OVERSIZED_DECODE_FALLBACK_CORRELATION.to_owned())
                .expect("fallback correlation is a valid UUID")
        })
}

#[derive(Clone, Copy)]
struct BoundedVisitor<'a> {
    limits: DecodeLimits,
    depth: u32,
    exceeded: &'a Cell<Option<DecodeLimitKind>>,
}

impl BoundedVisitor<'_> {
    fn child(self) -> Self {
        Self {
            depth: self.depth.saturating_add(1),
            ..self
        }
    }

    fn fail_nesting<E: de::Error>(self) -> Result<(), E> {
        self.exceeded.set(Some(DecodeLimitKind::Nesting {
            max_allowed: self.limits.max_nesting_depth,
        }));
        Err(E::custom("input_limit_exceeded"))
    }

    fn fail_collection<E: de::Error>(self) -> Result<(), E> {
        self.exceeded.set(Some(DecodeLimitKind::Collection {
            max_allowed: self.limits.max_collection_items,
        }));
        Err(E::custom("input_limit_exceeded"))
    }

    fn fail_string<E: de::Error>(self) -> Result<(), E> {
        self.exceeded.set(Some(DecodeLimitKind::String {
            max_allowed: self.limits.max_string_chars,
        }));
        Err(E::custom("input_limit_exceeded"))
    }

    fn enter_container<E: de::Error>(self) -> Result<(), E> {
        if self.depth > self.limits.max_nesting_depth {
            self.fail_nesting()
        } else {
            Ok(())
        }
    }

    fn check_string<E: de::Error>(self, value: &str) -> Result<(), E> {
        if string_exceeds_bound(value, self.limits.max_string_chars) {
            self.fail_string()
        } else {
            Ok(())
        }
    }

    fn bump_collection<E: de::Error>(self, count: &mut u32) -> Result<(), E> {
        *count = match count.checked_add(1) {
            Some(next) => next,
            None => return self.fail_collection(),
        };
        if *count > self.limits.max_collection_items {
            self.fail_collection()
        } else {
            Ok(())
        }
    }
}

impl<'de> DeserializeSeed<'de> for BoundedVisitor<'_> {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<(), D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for BoundedVisitor<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value within configured decode limits")
    }

    fn visit_bool<E>(self, _value: bool) -> Result<(), E>
    where
        E: de::Error,
    {
        Ok(())
    }

    fn visit_i64<E>(self, _value: i64) -> Result<(), E>
    where
        E: de::Error,
    {
        Ok(())
    }

    fn visit_u64<E>(self, _value: u64) -> Result<(), E>
    where
        E: de::Error,
    {
        Ok(())
    }

    fn visit_f64<E>(self, _value: f64) -> Result<(), E>
    where
        E: de::Error,
    {
        Ok(())
    }

    fn visit_str<E>(self, value: &str) -> Result<(), E>
    where
        E: de::Error,
    {
        self.check_string(value)
    }

    fn visit_string<E>(self, value: String) -> Result<(), E>
    where
        E: de::Error,
    {
        self.check_string(&value)
    }

    fn visit_unit<E>(self) -> Result<(), E>
    where
        E: de::Error,
    {
        Ok(())
    }

    fn visit_seq<A>(self, mut seq: A) -> Result<(), A::Error>
    where
        A: SeqAccess<'de>,
    {
        self.enter_container()?;
        let mut count = 0_u32;
        while seq.next_element_seed(self.child())?.is_some() {
            self.bump_collection(&mut count)?;
        }
        Ok(())
    }

    fn visit_map<A>(self, mut map: A) -> Result<(), A::Error>
    where
        A: MapAccess<'de>,
    {
        self.enter_container()?;
        let mut count = 0_u32;
        while let Some(key) = map.next_key::<String>()? {
            self.check_string(&key)?;
            self.bump_collection(&mut count)?;
            map.next_value_seed(self.child())?;
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct InputLimitErrorBody<'a> {
    code: &'a str,
    message_id: &'a str,
    correlation_id: &'a str,
    context: InputLimitContext,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct InputLimitContext {
    max_allowed: u32,
    retryable: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::http::Request as HttpRequest;
    use axum::middleware;
    use axum::routing::post;
    use tower::ServiceExt;

    const CORRELATION: &str = "00000000-0000-4000-8000-000000000021";

    fn correlation() -> RequestCorrelationId {
        RequestCorrelationId::new(CORRELATION.to_owned()).expect("correlation")
    }

    fn nested_arrays(depth: u32) -> String {
        let mut document = String::new();
        for _ in 0..depth {
            document.push('[');
        }
        document.push('1');
        for _ in 0..depth {
            document.push(']');
        }
        document
    }

    fn array_of_zeros(len: usize) -> String {
        let mut document = String::from("[");
        for index in 0..len {
            if index > 0 {
                document.push(',');
            }
            document.push('0');
        }
        document.push(']');
        document
    }

    fn object_with_keys(len: usize) -> String {
        let mut document = String::from("{");
        for index in 0..len {
            if index > 0 {
                document.push(',');
            }
            document.push_str(&format!("\"k{index}\":0"));
        }
        document.push('}');
        document
    }

    fn json_string(chars: usize) -> String {
        let mut document = String::from("\"");
        document.extend(std::iter::repeat_n('a', chars));
        document.push('"');
        document
    }

    #[test]
    fn approved_limits_match_typespec_and_shallow_nesting() {
        let limits = DecodeLimits::approved();
        assert_eq!(limits.max_string_chars, 4096);
        assert_eq!(limits.max_collection_items, 512);
        assert_eq!(limits.max_nesting_depth, 8);
    }

    #[test]
    fn inspect_accepts_profile_mutation_json() {
        let body = serde_json::json!({
            "operationId": "00000000-0000-4000-8000-000000000003",
            "screenDocumentId": "00000000-0000-4000-8000-000000000004",
            "onboardingSessionId": "00000000-0000-4000-8000-000000000005",
            "correlationId": CORRELATION,
            "observedVersion": 1,
            "nativeLanguageOptionId": "10000000-0000-4000-8000-000000000001",
            "learningLanguageOptionId": "20000000-0000-4000-8000-000000000002",
            "targetLanguageOptionIds": ["30000000-0000-4000-8000-000000000003"],
        });
        let bytes = serde_json::to_vec(&body).expect("serialize");
        inspect_json_bytes(&bytes, DecodeLimits::approved()).expect("accepted");
    }

    #[test]
    fn inspect_accepts_screen_resolve_json() {
        let body = serde_json::json!({
            "operationId": "00000000-0000-4000-8000-000000000003",
            "capabilities": {
                "contractMajor": 1,
                "platform": "web",
                "applicationVersion": "1.0.0",
                "requestedPresentationLocale": "en",
                "documentSchemaVersions": ["1"],
                "supportedComponents": ["role_explanation"],
                "supportedActions": ["advance"],
                "supportedVariants": ["guided"],
                "supportedExtensions": [{
                    "componentType": "extra_notice",
                    "versions": [1],
                    "variants": ["default"]
                }],
                "supportedLocales": ["en"]
            }
        });
        let bytes = serde_json::to_vec(&body).expect("serialize");
        inspect_json_bytes(&bytes, DecodeLimits::approved()).expect("accepted");
    }

    #[test]
    fn inspect_accepts_schema_max_collection() {
        let document = array_of_zeros(MAX_TYPESPEC_COLLECTION_ITEMS as usize);
        inspect_json_bytes(document.as_bytes(), DecodeLimits::approved()).expect("at maxItems");
    }

    #[test]
    fn inspect_rejects_collection_over_typespec_max() {
        let document = array_of_zeros(MAX_TYPESPEC_COLLECTION_ITEMS as usize + 1);
        assert_eq!(
            inspect_json_bytes(document.as_bytes(), DecodeLimits::approved()),
            Err(InspectJsonError::Limit(DecodeLimitKind::Collection {
                max_allowed: MAX_TYPESPEC_COLLECTION_ITEMS,
            }))
        );
    }

    #[test]
    fn inspect_rejects_object_over_typespec_max_keys() {
        let document = object_with_keys(MAX_TYPESPEC_COLLECTION_ITEMS as usize + 1);
        assert_eq!(
            inspect_json_bytes(document.as_bytes(), DecodeLimits::approved()),
            Err(InspectJsonError::Limit(DecodeLimitKind::Collection {
                max_allowed: MAX_TYPESPEC_COLLECTION_ITEMS,
            }))
        );
    }

    #[test]
    fn inspect_accepts_schema_max_string() {
        let document = json_string(MAX_TYPESPEC_STRING_CHARS as usize);
        inspect_json_bytes(document.as_bytes(), DecodeLimits::approved()).expect("at maxLength");
    }

    #[test]
    fn inspect_rejects_string_over_typespec_max() {
        let document = json_string(MAX_TYPESPEC_STRING_CHARS as usize + 1);
        assert_eq!(
            inspect_json_bytes(document.as_bytes(), DecodeLimits::approved()),
            Err(InspectJsonError::Limit(DecodeLimitKind::String {
                max_allowed: MAX_TYPESPEC_STRING_CHARS,
            }))
        );
    }

    #[test]
    fn inspect_counts_unicode_scalars_for_string_bounds() {
        let mut document = String::from("\"");
        document.extend(std::iter::repeat_n('é', MAX_TYPESPEC_STRING_CHARS as usize));
        document.push('"');
        inspect_json_bytes(document.as_bytes(), DecodeLimits::approved()).expect("unicode at max");
        document.insert(document.len() - 1, 'é');
        assert_eq!(
            inspect_json_bytes(document.as_bytes(), DecodeLimits::approved()),
            Err(InspectJsonError::Limit(DecodeLimitKind::String {
                max_allowed: MAX_TYPESPEC_STRING_CHARS,
            }))
        );
    }

    #[test]
    fn inspect_accepts_shallow_nesting_at_limit() {
        let document = nested_arrays(DEFAULT_JSON_NESTING_DEPTH);
        inspect_json_bytes(document.as_bytes(), DecodeLimits::approved()).expect("depth at limit");
    }

    #[test]
    fn inspect_rejects_nesting_beyond_configured_depth() {
        let document = nested_arrays(DEFAULT_JSON_NESTING_DEPTH + 1);
        assert_eq!(
            inspect_json_bytes(document.as_bytes(), DecodeLimits::approved()),
            Err(InspectJsonError::Limit(DecodeLimitKind::Nesting {
                max_allowed: DEFAULT_JSON_NESTING_DEPTH,
            }))
        );
    }

    #[test]
    fn inspect_does_not_infer_body_size_from_member_bounds() {
        let limits = DecodeLimits {
            max_string_chars: 8,
            max_collection_items: 32,
            max_nesting_depth: 2,
        };
        let mut document = String::from("{\"a\":[");
        for index in 0..32 {
            if index > 0 {
                document.push(',');
            }
            document.push_str("\"abcdefgh\"");
        }
        document.push_str("]}");
        assert!(document.len() > limits.max_string_chars as usize * 2);
        inspect_json_bytes(document.as_bytes(), limits).expect("member bounds only");
    }

    #[test]
    fn inspect_six_targets_are_not_generic_decode_failures() {
        let body = serde_json::json!({
            "targetLanguageOptionIds": ["a", "b", "c", "d", "e", "f"]
        });
        let bytes = serde_json::to_vec(&body).expect("serialize");
        inspect_json_bytes(&bytes, DecodeLimits::approved())
            .expect("per-field 5 is not this layer");
    }

    #[test]
    fn inspect_invalid_json_does_not_echo_payload() {
        let error =
            inspect_json_bytes(b"{\"secret\":", DecodeLimits::approved()).expect_err("invalid");
        assert_eq!(error, InspectJsonError::InvalidJson);
        assert_eq!(error.to_string(), "JSON document is invalid");
        assert!(!error.to_string().contains("secret"));
    }

    #[test]
    fn collection_and_string_bound_helpers_match_typespec_counts() {
        assert!(!collection_exceeds_bound(5, 5));
        assert!(collection_exceeds_bound(6, 5));
        assert!(!string_exceeds_bound("abcd", 4));
        assert!(string_exceeds_bound("abcde", 4));
        assert!(string_exceeds_bound("éeé", 2));
        assert!(!string_exceeds_bound("éé", 2));
    }

    #[test]
    fn input_limit_envelope_is_typespec_413_without_payload() {
        let response = input_limit_exceeded_response(
            &correlation(),
            DecodeLimitKind::Collection {
                max_allowed: MAX_TYPESPEC_COLLECTION_ITEMS,
            },
        );
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    async fn send_json(body: Vec<u8>, content_type: &str) -> (StatusCode, String) {
        let app = Router::new()
            .route("/", post(|| async { StatusCode::NO_CONTENT }))
            .layer(middleware::from_fn(reject_decode_limit_exceeded));
        let response = app
            .oneshot(
                HttpRequest::builder()
                    .method("POST")
                    .uri("/")
                    .header(header::CONTENT_TYPE, content_type)
                    .body(Body::from(body))
                    .expect("request"),
            )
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

    #[tokio::test]
    async fn middleware_rejects_oversized_collection_before_handler() {
        let (status, body) = send_json(
            array_of_zeros(MAX_TYPESPEC_COLLECTION_ITEMS as usize + 1).into_bytes(),
            "application/json",
        )
        .await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert!(body.contains("\"code\":\"input_limit_exceeded\""));
        assert!(body.contains("\"messageId\":\"error.input_limit_exceeded\""));
        assert!(body.contains(&format!("\"maxAllowed\":{MAX_TYPESPEC_COLLECTION_ITEMS}")));
        assert!(body.contains("\"retryable\":false"));
        assert!(body.contains(OVERSIZED_DECODE_FALLBACK_CORRELATION));
        assert!(!body.contains("k513"));
    }

    #[tokio::test]
    async fn middleware_rejects_oversized_nesting_before_handler() {
        let (status, body) = send_json(
            nested_arrays(DEFAULT_JSON_NESTING_DEPTH + 1).into_bytes(),
            "application/json",
        )
        .await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert!(body.contains("\"code\":\"input_limit_exceeded\""));
        assert!(body.contains(&format!("\"maxAllowed\":{DEFAULT_JSON_NESTING_DEPTH}")));
    }

    #[tokio::test]
    async fn middleware_accepts_valid_json_and_non_json() {
        let (status, body) = send_json(b"{\"ok\":true}".to_vec(), "application/json").await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(body.is_empty());

        let (status, body) = send_json(b"not-json".to_vec(), "text/plain").await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(body.is_empty());
    }

    #[tokio::test]
    async fn middleware_passes_invalid_json_to_the_handler() {
        let (status, body) = send_json(b"{".to_vec(), "application/json").await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(body.is_empty());
    }

    #[tokio::test]
    async fn middleware_rejects_body_over_aggregate_mutation_cap() {
        let oversized = vec![b'x'; MAX_JSON_DECODE_BODY_BYTES + 1];
        let (status, body) = send_json(oversized, "application/json").await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert!(body.contains("\"code\":\"input_limit_exceeded\""));
        assert!(body.contains(&format!(
            "\"maxAllowed\":{DEFAULT_PROFILE_MUTATION_MAX_BYTES}"
        )));
        assert!(!body.contains("xxxxx"));
    }
}
