//! Liveness and readiness routes plus guided-MVP probes (T046/T064/T141).
//!
//! `/live` confirms the HTTP process can answer. `/ready` reflects the injected
//! readiness state plus, for guided composition, the reviewed feature seed and
//! active catalogue. Catalogue inspection is delegated to the module-owned
//! `language_profile` facade; feature-seed inspection uses the onboarding
//! application port. This HTTP adapter does not query private tables.

use std::sync::Arc;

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
}
