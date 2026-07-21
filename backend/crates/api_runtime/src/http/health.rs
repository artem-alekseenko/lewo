//! Liveness and readiness route skeletons (T046).
//!
//! `/live` confirms the HTTP process can answer. `/ready` reflects only the injected
//! readiness state and never claims dependency checks that are not yet implemented.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use tokio::sync::RwLock;

/// Conservative readiness reason before dependency checks exist.
pub const REASON_DEPENDENCIES_NOT_CONFIGURED: &str = "dependencies_not_configured";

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
