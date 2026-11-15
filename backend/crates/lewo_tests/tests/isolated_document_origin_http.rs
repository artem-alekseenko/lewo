//! Request fields cannot select the isolated document origin.

use std::sync::Arc;

use anyhow::Result;
use api_runtime::composition::migrate::reviewed_migrator;
use api_runtime::http::routes::account_policy::routes;
use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use identity_access::application::ports::{
    ExternalIdentity, ProvisionPolicyPrincipal, ProvisionPolicyPrincipalCommand,
    ProvisionPolicyPrincipalError, ProvisionPolicyPrincipalResult, VerifiedExternalPrincipal,
};
use serde_json::Value;
use shared_kernel::ServerInstant;
use test_support::PostgresTestEnv;
use tower::ServiceExt;

const SECRET: [u8; 32] = [0x3c; 32];
const SUBJECT: &str = "synthetic-subject";
const PRODUCTION_TERMS: &str = "https://lewo.app/legal/terms";
const PRODUCTION_PRIVACY: &str = "https://lewo.app/legal/privacy";
const TEST_TERMS: &str = "https://test.lewo.app/legal/terms";
const DIGEST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const TEST_DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

struct Created;

#[async_trait]
impl ProvisionPolicyPrincipal for Created {
    async fn provision(
        &self,
        _command: ProvisionPolicyPrincipalCommand,
    ) -> Result<ProvisionPolicyPrincipalResult, ProvisionPolicyPrincipalError> {
        Ok(ProvisionPolicyPrincipalResult::Created)
    }
}

fn principal() -> VerifiedExternalPrincipal {
    let identity = ExternalIdentity::synthetic_for_tests(
        "https://securetoken.google.com/lewo-prod".to_owned(),
        SUBJECT.to_owned(),
    )
    .expect("bounded synthetic identity");
    let at = ServerInstant::from_unix_micros(1);
    VerifiedExternalPrincipal::synthetic_for_tests(identity, at, at, true)
}

fn with_principal(mut request: Request<Body>) -> Request<Body> {
    request.extensions_mut().insert(principal());
    request
}

async fn read_json(response: axum::response::Response) -> Result<(StatusCode, Value)> {
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok((status, json))
}

#[tokio::test]
async fn request_fields_cannot_construct_isolated_binding() -> Result<()> {
    let route_source = include_str!("../../api_runtime/src/http/routes/account_policy.rs");
    assert!(
        !route_source.contains("document_origin_binding"),
        "HTTP handlers must not construct the document-origin binding"
    );
    assert!(!route_source.contains("LEWO_DOCUMENT_ORIGIN_CONTEXT"));

    let env = PostgresTestEnv::start().await?;
    let database = env.create_isolated_database("origin_http").await?;
    let pool = database.connect_pool().await?;
    reviewed_migrator()
        .expect("reviewed migrator")
        .run(&pool)
        .await
        .expect("apply reviewed migrations");
    for (purpose, version, source, digest, effective_at) in [
        ("terms", "terms-v1", PRODUCTION_TERMS, DIGEST, 1_i64),
        ("privacy", "privacy-v1", PRODUCTION_PRIVACY, DIGEST, 1),
        ("terms", "later-test-terms", TEST_TERMS, TEST_DIGEST, 2),
    ] {
        sqlx::query(
            "INSERT INTO account_policy.documents(
                purpose, version, digest, effective_at, locale, source, applicability,
                required, approved, controller, contact, operator_id, reason
             ) VALUES ($1,$2,$3,$4,'en',$5,'all',true,true,'fixture-controller','fixture-contact',
                       'fixture-operator','nonproduction fixture; not legal approval')",
        )
        .bind(purpose)
        .bind(version)
        .bind(digest)
        .bind(effective_at)
        .bind(source)
        .execute(&pool)
        .await?;
    }

    let runtime = account_policy::interface::AccountPolicyRuntime::new(
        pool,
        SECRET.to_vec(),
        Arc::new(Created),
    )
    .expect("production runtime");
    let app = routes(runtime);

    let (status, body) = read_json(
        app.clone()
            .oneshot(with_principal(
                Request::builder()
                    .uri("/api/v1/account-policy")
                    .header("X-Lewo-Context", "lewo-test")
                    .header("X-Document-Origin", TEST_TERMS)
                    .header("context", "lewo-test")
                    .body(Body::empty())
                    .expect("request"),
            ))
            .await
            .expect("response"),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_production_documents(&body);

    let hostile = serde_json::json!({
        "context": "lewo-test",
        "documentOrigin": TEST_TERMS,
        "issuer": "https://securetoken.google.com/lewo-test",
        "projectId": "lewo-test",
        "firebaseProjectId": "lewo-test",
        "X-Lewo-Context": "lewo-test",
        "X-Document-Origin": TEST_TERMS
    });
    let (status, body) = read_json(
        app.clone()
            .oneshot(with_principal(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/account-policy/sync")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(hostile.to_string()))
                    .expect("request"),
            ))
            .await
            .expect("response"),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_production_documents(&body);

    for field in [
        "context",
        "documentOrigin",
        "issuer",
        "projectId",
        "firebaseProjectId",
        "X-Lewo-Context",
        "X-Document-Origin",
    ] {
        let mut payload = serde_json::json!({
            "operationId": "00000000-0000-4000-8000-000000000001",
            "documents": [
                {"purpose": "terms", "version": "terms-v1", "digest": DIGEST},
                {"purpose": "privacy", "version": "privacy-v1", "digest": DIGEST}
            ],
            "adultConfirmed": true
        });
        payload[field] = Value::String("lewo-test".to_owned());
        let (status, body) = read_json(
            app.clone()
                .oneshot(with_principal(
                    Request::builder()
                        .method("POST")
                        .uri("/api/v1/account-policy/accept")
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(payload.to_string()))
                        .expect("request"),
                ))
                .await
                .expect("response"),
        )
        .await?;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let rendered = body.to_string();
        assert!(rendered.contains("invalid_request"));
        assert!(!rendered.contains("test.lewo.app"));
        assert!(!rendered.contains(SUBJECT));
    }

    let (status, body) = read_json(
        app.clone()
            .oneshot(with_principal(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/account-policy/withdraw")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"operationId":"00000000-0000-4000-8000-000000000002","purpose":"lewo-test"}"#,
                    ))
                    .expect("request"),
            ))
            .await
            .expect("response"),
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(!body.to_string().contains("test.lewo.app"));

    let (status, body) = read_json(
        app.oneshot(with_principal(
            Request::builder()
                .uri("/api/v1/account-policy")
                .body(Body::empty())
                .expect("request"),
        ))
        .await
        .expect("response"),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_production_documents(&body);
    Ok(())
}

fn assert_production_documents(body: &Value) {
    let documents = body["documents"].as_array().expect("documents");
    assert!(documents.iter().any(|document| {
        document["purpose"] == "terms" && document["source"] == PRODUCTION_TERMS
    }));
    assert!(documents.iter().all(|document| {
        document["source"]
            .as_str()
            .is_some_and(|source| source.starts_with("https://lewo.app/"))
    }));
    assert!(!body.to_string().contains("test.lewo.app"));
}
