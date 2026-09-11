//! Liveness and readiness routes plus guided-MVP and full probes (T046/T064/T141/T275).
//!
//! `/live` confirms the HTTP process can answer. `/ready` reflects the injected
//! readiness state plus, for guided composition, the reviewed feature seed and
//! active catalogue. Full readiness additionally requires validated config,
//! PostgreSQL connectivity, the expected reviewed migration ledger, usable
//! Firebase signing keys, and purpose-separated signing/digest key material.
//! Policy-principal producer availability is not a network readiness dependency.
//! Catalogue inspection is delegated to the module-owned `language_profile`
//! facade; feature-seed inspection uses the onboarding application port. This
//! HTTP adapter does not query private tables.

use std::sync::Arc;

use async_trait::async_trait;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use language_profile::interface::catalogue_runtime::{CatalogueHealth, CatalogueRuntime};
use onboarding::application::ports::FeatureConfigurationRepository;
use serde::Serialize;
use tokio::sync::RwLock;

/// Conservative readiness reason before dependency checks exist.
pub const REASON_DEPENDENCIES_NOT_CONFIGURED: &str = "dependencies_not_configured";
/// Single public reason for every unavailable, absent, incomplete, or corrupt catalogue.
pub const REASON_LANGUAGE_CATALOGUE_UNAVAILABLE: &str = "language_catalogue_unavailable";
/// Missing, unavailable, or corrupt `language-profile-onboarding-enabled` seed.
pub const REASON_LANGUAGE_PROFILE_ONBOARDING_FEATURE_UNAVAILABLE: &str =
    "language_profile_onboarding_feature_unavailable";
/// Readiness reason published while the process is draining.
pub const REASON_SHUTTING_DOWN: &str = "shutting_down";
/// Validated runtime configuration is missing or no longer usable.
pub const REASON_CONFIGURATION_UNAVAILABLE: &str = "configuration_unavailable";
/// PostgreSQL connectivity failed for a required schema-scoped pool.
pub const REASON_POSTGRES_UNAVAILABLE: &str = "postgres_unavailable";
/// Applied migration ledger does not match the reviewed embed.
pub const REASON_MIGRATION_VERSION_MISMATCH: &str = "migration_version_mismatch";
/// Firebase signing certificates are missing, empty, expired, or unreachable.
pub const REASON_FIREBASE_SIGNING_KEYS_UNAVAILABLE: &str = "firebase_signing_keys_unavailable";
/// Required purpose-separated signing/digest HMAC material is missing or unusable.
pub const REASON_KEY_MATERIAL_UNAVAILABLE: &str = "key_material_unavailable";

/// Injectable readiness state for `/ready`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadinessState {
    Ready,
    NotReady { reason: &'static str },
}

impl ReadinessState {
    #[must_use]
    pub const fn not_ready_dependencies() -> Self {
        Self::NotReady {
            reason: REASON_DEPENDENCIES_NOT_CONFIGURED,
        }
    }

    /// Bounded state for all catalogue readiness failures.
    #[must_use]
    pub const fn not_ready_language_catalogue() -> Self {
        Self::NotReady {
            reason: REASON_LANGUAGE_CATALOGUE_UNAVAILABLE,
        }
    }

    /// Bounded state when the reviewed onboarding feature seed is missing or unusable.
    #[must_use]
    pub const fn not_ready_onboarding_feature() -> Self {
        Self::NotReady {
            reason: REASON_LANGUAGE_PROFILE_ONBOARDING_FEATURE_UNAVAILABLE,
        }
    }

    /// Bounded state published while the HTTP process is draining.
    #[must_use]
    pub const fn not_ready_shutting_down() -> Self {
        Self::NotReady {
            reason: REASON_SHUTTING_DOWN,
        }
    }

    /// Bounded state when validated runtime configuration is unusable.
    #[must_use]
    pub const fn not_ready_configuration() -> Self {
        Self::NotReady {
            reason: REASON_CONFIGURATION_UNAVAILABLE,
        }
    }

    /// Bounded state when required PostgreSQL pools cannot answer.
    #[must_use]
    pub const fn not_ready_postgres() -> Self {
        Self::NotReady {
            reason: REASON_POSTGRES_UNAVAILABLE,
        }
    }

    /// Bounded state when the applied migration ledger is not the reviewed set.
    #[must_use]
    pub const fn not_ready_migration_version() -> Self {
        Self::NotReady {
            reason: REASON_MIGRATION_VERSION_MISMATCH,
        }
    }

    /// Bounded state when Firebase signing certificates are not usable.
    #[must_use]
    pub const fn not_ready_firebase_signing_keys() -> Self {
        Self::NotReady {
            reason: REASON_FIREBASE_SIGNING_KEYS_UNAVAILABLE,
        }
    }

    /// Bounded state when purpose-separated HMAC material is missing or unusable.
    #[must_use]
    pub const fn not_ready_key_material() -> Self {
        Self::NotReady {
            reason: REASON_KEY_MATERIAL_UNAVAILABLE,
        }
    }

    #[must_use]
    pub const fn is_ready(&self) -> bool {
        matches!(self, Self::Ready)
    }

    #[must_use]
    pub const fn reason(&self) -> Option<&'static str> {
        match self {
            Self::Ready => None,
            Self::NotReady { reason } => Some(*reason),
        }
    }
}

/// Shared readiness handle for route handlers.
#[derive(Debug, Clone)]
pub struct ReadinessHandle {
    inner: Arc<RwLock<ReadinessState>>,
}

impl ReadinessHandle {
    #[must_use]
    pub fn new(initial: ReadinessState) -> Self {
        Self {
            inner: Arc::new(RwLock::new(initial)),
        }
    }

    #[must_use]
    pub fn not_ready_dependencies() -> Self {
        Self::new(ReadinessState::not_ready_dependencies())
    }

    pub async fn get(&self) -> ReadinessState {
        self.inner.read().await.clone()
    }

    pub async fn set(&self, state: ReadinessState) {
        *self.inner.write().await = state;
    }
}

#[derive(Debug, Serialize)]
struct LiveBody {
    status: &'static str,
}

#[derive(Debug, Serialize)]
struct ReadyBody {
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
}

/// Route module exposing `/live` and `/ready`.
pub fn health_routes(readiness: ReadinessHandle) -> Router {
    Router::new()
        .route("/live", get(live))
        .route("/ready", get(ready))
        .with_state(readiness)
}

#[derive(Clone)]
struct CatalogueReadinessRouteState {
    readiness: ReadinessHandle,
    catalogue: CatalogueRuntime,
}

/// Route module whose `/ready` response probes the complete active catalogue on demand.
///
/// This Phase 8 constructor is intentionally not wired into `main.rs`. It preserves any
/// pre-existing not-ready reason and adds only the module-owned catalogue dependency check;
/// later phases can compose further readiness dependencies without exposing catalogue data.
pub fn health_routes_with_catalogue(
    readiness: ReadinessHandle,
    catalogue: CatalogueRuntime,
) -> Router {
    Router::new()
        .route("/live", get(live))
        .route("/ready", get(ready_with_catalogue))
        .with_state(CatalogueReadinessRouteState {
            readiness,
            catalogue,
        })
}

#[derive(Clone)]
struct GuidedMvpReadinessRouteState {
    readiness: ReadinessHandle,
    catalogue: CatalogueRuntime,
    features: Arc<dyn FeatureConfigurationRepository>,
    catalogue_required: bool,
}

/// Guided-MVP `/live` and `/ready` routes: feature seed plus optional catalogue probe.
///
/// Preserves any pre-existing not-ready reason (including shutdown). Does not start
/// workers, ingest events, or evaluate experiment configuration (FR-EXP-001).
pub fn health_routes_with_guided_mvp(
    readiness: ReadinessHandle,
    catalogue: CatalogueRuntime,
    features: Arc<dyn FeatureConfigurationRepository>,
    catalogue_required: bool,
) -> Router {
    Router::new()
        .route("/live", get(live))
        .route("/ready", get(ready_with_guided_mvp))
        .with_state(GuidedMvpReadinessRouteState {
            readiness,
            catalogue,
            features,
            catalogue_required,
        })
}

/// Full-composition readiness probes. Policy-principal producer availability is
/// intentionally absent: it is not a network readiness dependency.
#[async_trait]
pub trait FullReadinessChecks: Send + Sync {
    async fn validated_config(&self) -> bool;
    async fn postgres_connectivity(&self) -> bool;
    async fn expected_migration_version(&self) -> bool;
    async fn firebase_signing_keys(&self) -> bool;
    async fn active_catalogue(&self) -> bool;
    async fn purpose_separated_key_material(&self) -> bool;
}

#[derive(Clone)]
struct FullReadinessRouteState {
    readiness: ReadinessHandle,
    checks: Arc<dyn FullReadinessChecks>,
}

/// Full `/live` and `/ready` routes for validated config, PostgreSQL, migrations,
/// Firebase signing keys, active catalogue, and purpose-separated key material.
///
/// Preserves any pre-existing not-ready reason (including shutdown). Remains unwired
/// from `main.rs`; final composition (T277) attaches this constructor.
pub fn health_routes_with_full_readiness(
    readiness: ReadinessHandle,
    checks: Arc<dyn FullReadinessChecks>,
) -> Router {
    Router::new()
        .route("/live", get(live))
        .route("/ready", get(ready_with_full_readiness))
        .with_state(FullReadinessRouteState { readiness, checks })
}

async fn live() -> impl IntoResponse {
    (StatusCode::OK, Json(LiveBody { status: "live" }))
}

async fn ready(State(handle): State<ReadinessHandle>) -> impl IntoResponse {
    let state = handle.get().await;
    match state {
        ReadinessState::Ready => (
            StatusCode::OK,
            Json(ReadyBody {
                status: "ready",
                reason: None,
            }),
        )
            .into_response(),
        ReadinessState::NotReady { reason } => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ReadyBody {
                status: "not_ready",
                reason: Some(reason),
            }),
        )
            .into_response(),
    }
}

async fn ready_with_catalogue(
    State(state): State<CatalogueReadinessRouteState>,
) -> impl IntoResponse {
    let base = state.readiness.get().await;
    if !base.is_ready() {
        return readiness_response(base);
    }

    let catalogue = match state.catalogue.catalogue_health().await {
        CatalogueHealth::Ready => ReadinessState::Ready,
        CatalogueHealth::Unavailable => ReadinessState::not_ready_language_catalogue(),
    };
    readiness_response(catalogue)
}

async fn ready_with_guided_mvp(
    State(state): State<GuidedMvpReadinessRouteState>,
) -> impl IntoResponse {
    let base = state.readiness.get().await;
    if !base.is_ready() {
        return readiness_response(base);
    }

    match state
        .features
        .load_language_profile_onboarding_feature()
        .await
    {
        Ok(Some(_)) => {}
        Ok(None) | Err(_) => {
            return readiness_response(ReadinessState::not_ready_onboarding_feature());
        }
    }

    if !state.catalogue_required {
        return readiness_response(ReadinessState::Ready);
    }

    let catalogue = match state.catalogue.catalogue_health().await {
        CatalogueHealth::Ready => ReadinessState::Ready,
        CatalogueHealth::Unavailable => ReadinessState::not_ready_language_catalogue(),
    };
    readiness_response(catalogue)
}

async fn ready_with_full_readiness(
    State(state): State<FullReadinessRouteState>,
) -> impl IntoResponse {
    let base = state.readiness.get().await;
    if !base.is_ready() {
        return readiness_response(base);
    }

    if !state.checks.validated_config().await {
        return readiness_response(ReadinessState::not_ready_configuration());
    }
    if !state.checks.postgres_connectivity().await {
        return readiness_response(ReadinessState::not_ready_postgres());
    }
    if !state.checks.expected_migration_version().await {
        return readiness_response(ReadinessState::not_ready_migration_version());
    }
    if !state.checks.firebase_signing_keys().await {
        return readiness_response(ReadinessState::not_ready_firebase_signing_keys());
    }
    if !state.checks.active_catalogue().await {
        return readiness_response(ReadinessState::not_ready_language_catalogue());
    }
    if !state.checks.purpose_separated_key_material().await {
        return readiness_response(ReadinessState::not_ready_key_material());
    }
    readiness_response(ReadinessState::Ready)
}

fn readiness_response(state: ReadinessState) -> axum::response::Response {
    match state {
        ReadinessState::Ready => (
            StatusCode::OK,
            Json(ReadyBody {
                status: "ready",
                reason: None,
            }),
        )
            .into_response(),
        ReadinessState::NotReady { reason } => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ReadyBody {
                status: "not_ready",
                reason: Some(reason),
            }),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[derive(Clone)]
    struct StubChecks {
        config: bool,
        postgres: bool,
        migrations: bool,
        firebase: bool,
        catalogue: bool,
        keys: bool,
    }

    impl StubChecks {
        fn all_ready() -> Self {
            Self {
                config: true,
                postgres: true,
                migrations: true,
                firebase: true,
                catalogue: true,
                keys: true,
            }
        }
    }

    #[async_trait]
    impl FullReadinessChecks for StubChecks {
        async fn validated_config(&self) -> bool {
            self.config
        }
        async fn postgres_connectivity(&self) -> bool {
            self.postgres
        }
        async fn expected_migration_version(&self) -> bool {
            self.migrations
        }
        async fn firebase_signing_keys(&self) -> bool {
            self.firebase
        }
        async fn active_catalogue(&self) -> bool {
            self.catalogue
        }
        async fn purpose_separated_key_material(&self) -> bool {
            self.keys
        }
    }

    async fn ready_json(router: Router) -> (StatusCode, serde_json::Value) {
        let response = router
            .oneshot(
                Request::builder()
                    .uri("/ready")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        let status = response.status();
        let body = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).expect("json");
        (status, json)
    }

    #[test]
    fn guided_mvp_readiness_reasons_are_bounded() {
        assert_eq!(
            ReadinessState::not_ready_onboarding_feature().reason(),
            Some(REASON_LANGUAGE_PROFILE_ONBOARDING_FEATURE_UNAVAILABLE)
        );
        assert_eq!(
            ReadinessState::not_ready_shutting_down().reason(),
            Some(REASON_SHUTTING_DOWN)
        );
        assert!(!ReadinessState::not_ready_onboarding_feature().is_ready());
    }

    #[test]
    fn full_readiness_reasons_are_bounded() {
        assert_eq!(
            ReadinessState::not_ready_configuration().reason(),
            Some(REASON_CONFIGURATION_UNAVAILABLE)
        );
        assert_eq!(
            ReadinessState::not_ready_postgres().reason(),
            Some(REASON_POSTGRES_UNAVAILABLE)
        );
        assert_eq!(
            ReadinessState::not_ready_migration_version().reason(),
            Some(REASON_MIGRATION_VERSION_MISMATCH)
        );
        assert_eq!(
            ReadinessState::not_ready_firebase_signing_keys().reason(),
            Some(REASON_FIREBASE_SIGNING_KEYS_UNAVAILABLE)
        );
        assert_eq!(
            ReadinessState::not_ready_key_material().reason(),
            Some(REASON_KEY_MATERIAL_UNAVAILABLE)
        );
    }

    #[test]
    fn full_readiness_source_does_not_depend_on_policy_principal_producer() {
        let source = include_str!("health.rs");
        let production = source
            .split("#[cfg(test)]")
            .next()
            .expect("production source");
        let lowered = production.to_ascii_lowercase();
        assert!(
            !lowered.contains("policy_principal") && !lowered.contains("provisionpolicyprincipal"),
            "policy-principal producer must not be a readiness dependency"
        );
        assert!(!production.contains("identity_access::application::ports::Provision"));
    }

    #[tokio::test]
    async fn full_readiness_succeeds_when_all_named_dependencies_are_ready() {
        let router = health_routes_with_full_readiness(
            ReadinessHandle::new(ReadinessState::Ready),
            Arc::new(StubChecks::all_ready()),
        );
        let (status, body) = ready_json(router).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "ready");
        assert!(body.get("reason").is_none());
        assert!(body.get("postgres").is_none());
        assert!(body.get("firebase").is_none());
        assert!(body.get("migrations").is_none());
    }

    #[tokio::test]
    async fn full_readiness_preserves_existing_not_ready_reason() {
        let mut checks = StubChecks::all_ready();
        checks.postgres = false;
        let router = health_routes_with_full_readiness(
            ReadinessHandle::new(ReadinessState::not_ready_shutting_down()),
            Arc::new(checks),
        );
        let (status, body) = ready_json(router).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["reason"], REASON_SHUTTING_DOWN);
    }

    #[tokio::test]
    async fn full_readiness_maps_each_named_failure() {
        let cases = [
            (
                StubChecks {
                    config: false,
                    ..StubChecks::all_ready()
                },
                REASON_CONFIGURATION_UNAVAILABLE,
            ),
            (
                StubChecks {
                    postgres: false,
                    ..StubChecks::all_ready()
                },
                REASON_POSTGRES_UNAVAILABLE,
            ),
            (
                StubChecks {
                    migrations: false,
                    ..StubChecks::all_ready()
                },
                REASON_MIGRATION_VERSION_MISMATCH,
            ),
            (
                StubChecks {
                    firebase: false,
                    ..StubChecks::all_ready()
                },
                REASON_FIREBASE_SIGNING_KEYS_UNAVAILABLE,
            ),
            (
                StubChecks {
                    catalogue: false,
                    ..StubChecks::all_ready()
                },
                REASON_LANGUAGE_CATALOGUE_UNAVAILABLE,
            ),
            (
                StubChecks {
                    keys: false,
                    ..StubChecks::all_ready()
                },
                REASON_KEY_MATERIAL_UNAVAILABLE,
            ),
        ];
        for (checks, reason) in cases {
            let router = health_routes_with_full_readiness(
                ReadinessHandle::new(ReadinessState::Ready),
                Arc::new(checks),
            );
            let (status, body) = ready_json(router).await;
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{reason}");
            assert_eq!(body["status"], "not_ready", "{reason}");
            assert_eq!(body["reason"], reason);
        }
    }
}
