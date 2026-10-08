//! Verified-principal-only policy HTTP surface, deliberately before ProductUser mapping.
use account_policy::{
    application::{ExactDocument, Mutation, PolicyError, PolicyState},
    interface::AccountPolicyRuntime,
};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use identity_access::application::ports::VerifiedExternalPrincipal;
use serde::Deserialize;

pub fn routes(runtime: AccountPolicyRuntime) -> Router {
    Router::new()
        .route("/api/v1/account-policy", get(sync))
        .route("/api/v1/account-policy/sync", post(sync))
        .route("/api/v1/account-policy/accept", post(accept))
        .route("/api/v1/account-policy/choices", post(choices))
        .route("/api/v1/account-policy/withdraw", post(withdraw))
        .layer(DefaultBodyLimit::max(8192))
        .layer(middleware::from_fn(no_store))
        .with_state(runtime)
}
async fn no_store(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}
fn response(result: Result<PolicyState, PolicyError>) -> Response {
    match result {
        Ok(state) => Json(state).into_response(),
        Err(error) => {
            let (status, code) = match error {
                PolicyError::InvalidRequest => (StatusCode::BAD_REQUEST, "invalid_request"),
                PolicyError::Conflict => (StatusCode::CONFLICT, "operation_conflict"),
                PolicyError::Unavailable => (StatusCode::SERVICE_UNAVAILABLE, "policy_unavailable"),
            };
            (status, Json(serde_json::json!({"code":code}))).into_response()
        }
    }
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
async fn accept(
    State(runtime): State<AccountPolicyRuntime>,
    Extension(principal): Extension<VerifiedExternalPrincipal>,
    body: Result<Json<Accept>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Ok(Json(b)) = body else {
        return response(Err(PolicyError::InvalidRequest));
    };
    response(
        runtime
            .synchronize(
                &principal,
                Some((
                    &b.operation_id,
                    Mutation::Accept {
                        documents: b.documents,
                        adult_confirmed: b.adult_confirmed,
                    },
                )),
            )
            .await,
    )
}
async fn choices(
    State(runtime): State<AccountPolicyRuntime>,
    Extension(principal): Extension<VerifiedExternalPrincipal>,
    body: Result<Json<Choices>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Ok(Json(b)) = body else {
        return response(Err(PolicyError::InvalidRequest));
    };
    response(
        runtime
            .synchronize(
                &principal,
                Some((
                    &b.operation_id,
                    Mutation::Choices {
                        analytics: b.analytics,
                        marketing: b.marketing,
                    },
                )),
            )
            .await,
    )
}
async fn withdraw(
    State(runtime): State<AccountPolicyRuntime>,
    Extension(principal): Extension<VerifiedExternalPrincipal>,
    body: Result<Json<Withdraw>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Ok(Json(b)) = body else {
        return response(Err(PolicyError::InvalidRequest));
    };
    response(
        runtime
            .synchronize(
                &principal,
                Some((&b.operation_id, Mutation::Withdraw { purpose: b.purpose })),
            )
            .await,
    )
}

pub async fn require_policy(
    State(runtime): State<AccountPolicyRuntime>,
    request: Request,
    next: Next,
) -> Response {
    let Some(principal) = request.extensions().get::<VerifiedExternalPrincipal>() else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"code":"authentication_required"})),
        )
            .into_response();
    };
    match runtime.synchronize(principal, None).await {
        Ok(state) if state.state == "eligible" => next.run(request).await,
        Ok(state) => (StatusCode::FORBIDDEN, Json(state)).into_response(),
        Err(e) => response(Err(e)),
    }
}
