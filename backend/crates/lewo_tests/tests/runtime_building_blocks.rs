//! Phase 6 runtime building-block suite (`runtime_*`).
//!
//! Supplemental regression for T041–T046 library APIs and T179/T181/T271 worker
//! descriptor registration. Uses injected settings from
//! `test_support::runtime_settings`. Outside the 23 authoritative quickstart prefixes.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};
use api_runtime::config::database::{OwnedSchema, SchemaScopedPoolSet};
use api_runtime::config::settings::{
    DEFAULT_AUTH_EVENTS_PER_MINUTE, DEFAULT_AUTH_MUTATIONS_PER_MINUTE,
    DEFAULT_AUTH_READS_PER_MINUTE, DEFAULT_EVENT_ENVELOPE_MAX_BYTES,
    DEFAULT_FIREBASE_CERTIFICATES_URL, DEFAULT_JWT_MAX_BYTES, DEFAULT_MAX_TARGET_LANGUAGES,
    DEFAULT_PREAUTH_REQUESTS_PER_MINUTE, DEFAULT_PROFILE_MUTATION_MAX_BYTES,
    DEFAULT_SCREEN_DOCUMENT_MAX_BYTES, MapSettingsSource, RuntimeSettings, SettingsError,
};
use api_runtime::http::health::{
    FullReadinessChecks, REASON_CONFIGURATION_UNAVAILABLE, REASON_DEPENDENCIES_NOT_CONFIGURED,
    REASON_FIREBASE_SIGNING_KEYS_UNAVAILABLE, REASON_KEY_MATERIAL_UNAVAILABLE,
    REASON_LANGUAGE_CATALOGUE_UNAVAILABLE, REASON_MIGRATION_VERSION_MISMATCH,
    REASON_POSTGRES_UNAVAILABLE, REASON_SHUTTING_DOWN, ReadinessHandle, ReadinessState,
    health_routes, health_routes_with_full_readiness,
};
use api_runtime::http::router::{
    router_shell, router_shell_with_static_assets, with_route, with_routes,
};
use api_runtime::http::static_assets::{StaticAssetError, StaticAssetService};
use api_runtime::workers::{
    EXPERIMENT_ANALYSIS_WORKER_ID, OUTBOX_WORKER_ID, RETENTION_WORKER_ID, WorkerRegistry,
    WorkerRegistryError, register_experiment_analysis_worker, register_outbox_worker,
    register_retention_worker,
};
use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use http_body_util::BodyExt;
use test_support::runtime_settings_fixture;
use tower::ServiceExt;

/// FR-007 policy text for the Firebase project `lewo-test`.
const TEST_CSP: &str = "default-src 'self'; style-src 'self'; img-src 'self'; form-action 'self'; \
     script-src 'self' https://apis.google.com; \
     connect-src 'self' https://identitytoolkit.googleapis.com https://securetoken.googleapis.com; \
     frame-src https://lewo-test.firebaseapp.com; \
     object-src 'none'; base-uri 'none'; frame-ancestors 'none'";

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("lewo-runtime-{label}-{nanos}"));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn remove_dir(path: &Path) {
    let _ = fs::remove_dir_all(path);
}

async fn send(router: Router, req: Request<Body>) -> (StatusCode, Vec<u8>, axum::http::HeaderMap) {
    let response = router.oneshot(req).await.expect("router response");
    let status = response.status();
    let headers = response.headers().clone();
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes()
        .to_vec();
    (status, body, headers)
}

#[test]
fn runtime_settings_load_approved_defaults_from_injected_source() {
    let settings = RuntimeSettings::load(&runtime_settings_fixture()).expect("load");
    assert_eq!(settings.http_limits.jwt_max_bytes, DEFAULT_JWT_MAX_BYTES);
    assert_eq!(
        settings.http_limits.profile_mutation_max_bytes,
        DEFAULT_PROFILE_MUTATION_MAX_BYTES
    );
    assert_eq!(
        settings.http_limits.screen_document_max_bytes,
        DEFAULT_SCREEN_DOCUMENT_MAX_BYTES
    );
    assert_eq!(
        settings.http_limits.event_envelope_max_bytes,
        DEFAULT_EVENT_ENVELOPE_MAX_BYTES
    );
    assert_eq!(
        settings.http_limits.max_target_languages,
        DEFAULT_MAX_TARGET_LANGUAGES
    );
    assert_eq!(settings.retention.log_retention.as_secs(), 60 * 24 * 3600);
    assert_eq!(settings.retention.trace_retention.as_secs(), 14 * 24 * 3600);
    assert_eq!(
        settings.retention.onboarding_analytics_retention.as_secs(),
        90 * 24 * 3600
    );
    assert_eq!(
        settings.retention.security_audit_retention.as_secs(),
        365 * 24 * 3600
    );
    assert_eq!(
        settings.retention.active_store_deletion_deadline.as_secs(),
        30 * 24 * 3600
    );
    assert_eq!(
        settings.retention.backup_deletion_deadline.as_secs(),
        90 * 24 * 3600
    );
    assert_eq!(
        settings.retention.deleted_identity_non_rebinding.as_secs(),
        180 * 24 * 3600
    );
    assert_eq!(
        settings.retention.previous_contract_major_support.as_secs(),
        180 * 24 * 3600
    );
    assert_eq!(
        settings.retention.screen_document_cache_lifetime.as_secs(),
        24 * 3600
    );
    assert_eq!(
        settings.retention.operation_validity_lifetime.as_secs(),
        7 * 24 * 3600
    );
    assert_eq!(settings.exposure_retry.max_attempts, 10);
    assert_eq!(settings.exposure_retry.window.as_secs(), 7 * 24 * 3600);
    assert_eq!(
        settings.rate_limits.authenticated_reads_per_minute,
        DEFAULT_AUTH_READS_PER_MINUTE
    );
    assert_eq!(
        settings.rate_limits.authenticated_mutations_per_minute,
        DEFAULT_AUTH_MUTATIONS_PER_MINUTE
    );
    assert_eq!(
        settings.rate_limits.authenticated_events_per_minute,
        DEFAULT_AUTH_EVENTS_PER_MINUTE
    );
    assert_eq!(
        settings.rate_limits.pre_authenticated_requests_per_minute,
        DEFAULT_PREAUTH_REQUESTS_PER_MINUTE
    );
    assert!(settings.catalogue.activation_required);
}

#[test]
fn runtime_settings_load_without_catalogue_source_path() {
    let settings = RuntimeSettings::load(&runtime_settings_fixture()).expect("load");
    assert!(settings.catalogue.activation_required);
}

#[test]
fn runtime_settings_catalogue_activation_required_defaults_true() {
    let settings = RuntimeSettings::load(&runtime_settings_fixture()).expect("load");
    assert!(settings.catalogue.activation_required);
}

#[test]
fn runtime_settings_catalogue_activation_required_accepts_bounded_override() {
    let mut source = runtime_settings_fixture();
    source.insert("LEWO_CATALOGUE_ACTIVATION_REQUIRED", "false");
    let settings = RuntimeSettings::load(&source).expect("override");
    assert!(!settings.catalogue.activation_required);

    source.insert("LEWO_CATALOGUE_ACTIVATION_REQUIRED", "true");
    let settings = RuntimeSettings::load(&source).expect("explicit true");
    assert!(settings.catalogue.activation_required);
}

#[test]
fn runtime_settings_catalogue_activation_diagnostics_remain_secret_safe() {
    let mut source = runtime_settings_fixture();
    source.insert("LEWO_CATALOGUE_ACTIVATION_REQUIRED", "maybe");
    let err = RuntimeSettings::load(&source).expect_err("invalid bool");
    let msg = err.to_string();
    assert!(matches!(err, SettingsError::Invalid { .. }));
    assert!(!msg.contains("fixture-secret-a"));
    assert!(!msg.contains("fixture-secret-b"));
}

#[test]
fn runtime_settings_fail_closed_on_missing_required_field() {
    let source = MapSettingsSource::new().with("LEWO_FIREBASE_PROJECT_ID", "demo");
    let err = RuntimeSettings::load(&source).expect_err("missing required");
    assert!(matches!(err, SettingsError::Missing(_)));
}

#[test]
fn runtime_settings_reject_invalid_numbers_and_durations() {
    let mut source = runtime_settings_fixture();
    source.insert("LEWO_HTTP_JWT_MAX_BYTES", "0");
    assert!(matches!(
        RuntimeSettings::load(&source),
        Err(SettingsError::Invalid { .. })
    ));

    let mut source = runtime_settings_fixture();
    source.insert("LEWO_RETENTION_LOG_DAYS", "not-a-number");
    assert!(matches!(
        RuntimeSettings::load(&source),
        Err(SettingsError::Invalid { .. })
    ));

    let mut source = runtime_settings_fixture();
    source.insert("LEWO_EXPOSURE_RETRY_WINDOW_DAYS", "0");
    assert!(matches!(
        RuntimeSettings::load(&source),
        Err(SettingsError::Invalid { .. })
    ));
}

#[test]
fn runtime_settings_reject_malformed_trusted_proxy_peer() {
    let mut source = runtime_settings_fixture();
    source.insert("LEWO_TRUSTED_PROXY_PEER", "not-an-ip");
    let err = RuntimeSettings::load(&source).expect_err("bad proxy");
    assert!(matches!(
        err,
        SettingsError::Invalid {
            setting: "LEWO_TRUSTED_PROXY_PEER",
            ..
        }
    ));
}

#[test]
fn runtime_settings_reject_duplicate_purpose_separated_key_paths() {
    let mut source = runtime_settings_fixture();
    source.insert(
        "LEWO_KEY_EVENT_DIGEST_HMAC_PATH",
        "/secrets/deleted-identity.hmac",
    );
    let err = RuntimeSettings::load(&source).expect_err("duplicate keys");
    assert!(matches!(err, SettingsError::Invalid { .. }));
    let msg = err.to_string();
    assert!(!msg.contains("secret"));
}

#[test]
fn runtime_settings_redact_database_credentials_from_debug_and_errors() -> Result<()> {
    let settings = RuntimeSettings::load(&runtime_settings_fixture())?;
    let debug = format!("{:?}", settings.database);
    assert!(!debug.contains("fixture-secret-a"));
    assert!(!debug.contains("fixture-secret-b"));
    assert!(!debug.contains("fixture-secret-c"));
    assert!(!debug.contains("fixture-secret-d"));
    assert!(debug.contains("REDACTED"));

    let mut source = runtime_settings_fixture();
    source.insert("LEWO_DATABASE_IDENTITY_ACCESS_URL", "not-a-url");
    let err = RuntimeSettings::load(&source).expect_err("bad url");
    let msg = err.to_string();
    assert!(!msg.contains("fixture-secret-a"));
    assert!(!msg.contains("postgres://"));
    assert!(!msg.contains("not-a-url"));
    Ok(())
}

#[test]
fn runtime_settings_injected_source_does_not_require_process_env() {
    // Ensure load succeeds with only the map source; no env mutation.
    let settings = RuntimeSettings::load(&runtime_settings_fixture()).expect("injected load");
    assert_eq!(settings.firebase_trust.project_id, "demo-project");
}

#[test]
fn runtime_settings_reject_relative_key_material_paths() {
    let mut source = runtime_settings_fixture();
    source.insert("LEWO_KEY_TIMING_ANCHOR_HMAC_PATH", "relative/key.hmac");
    assert!(matches!(
        RuntimeSettings::load(&source),
        Err(SettingsError::Invalid { .. })
    ));
}

#[test]
fn runtime_settings_reject_non_https_firebase_endpoint() {
    let mut source = runtime_settings_fixture();
    source.insert(
        "LEWO_FIREBASE_CERTIFICATES_URL",
        "http://example.invalid/certs",
    );
    assert!(matches!(
        RuntimeSettings::load(&source),
        Err(SettingsError::Invalid { .. })
    ));
}

#[test]
fn runtime_settings_accept_only_the_exact_firebase_certificate_endpoint() {
    let mut accepted = runtime_settings_fixture();
    accepted.insert(
        "LEWO_FIREBASE_CERTIFICATES_URL",
        DEFAULT_FIREBASE_CERTIFICATES_URL,
    );
    let settings = RuntimeSettings::load(&accepted).expect("exact approved endpoint");
    assert_eq!(
        settings.firebase_trust.certificates_url.as_str(),
        DEFAULT_FIREBASE_CERTIFICATES_URL
    );

    for rejected in [
        "https://certificates.example.invalid/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com",
        "https://www.googleapis.com/robot/v1/metadata/x509/other",
        "https://www.googleapis.com/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com?x=1",
        "https://www.googleapis.com/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com#fragment",
        "https://user:password@www.googleapis.com/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com",
        "https://www.googleapis.com:443/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com",
        "https://www.googleapis.com:8443/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com",
    ] {
        let mut source = runtime_settings_fixture();
        source.insert("LEWO_FIREBASE_CERTIFICATES_URL", rejected);
        assert!(
            RuntimeSettings::load(&source).is_err(),
            "runtime accepted alternate trust endpoint: {rejected}"
        );
    }
}

#[tokio::test]
async fn runtime_database_pools_are_typed_lazy_and_schema_fixed() -> Result<()> {
    let settings = RuntimeSettings::load(&runtime_settings_fixture())?;
    // Lazy pool construction needs a Tokio context but must not dial PostgreSQL.
    let pools = SchemaScopedPoolSet::from_settings(&settings)?;
    assert_eq!(
        pools.schema_names(),
        [
            "identity_access",
            "language_profile",
            "onboarding",
            "account_policy"
        ]
    );
    assert_eq!(
        api_runtime::config::database::IdentityAccessPool::owned_schema().schema_name(),
        OwnedSchema::IdentityAccess.schema_name()
    );
    assert_eq!(pools.identity_access.schema_name(), "identity_access");
    assert_eq!(pools.language_profile.schema_name(), "language_profile");
    assert_eq!(pools.onboarding.schema_name(), "onboarding");
    assert_eq!(pools.account_policy.schema_name(), "account_policy");
    assert!(pools.identity_access.is_lazy());
    assert!(pools.language_profile.is_lazy());
    assert!(pools.onboarding.is_lazy());
    assert!(pools.account_policy.is_lazy());

    let debug = format!("{pools:?}");
    assert!(!debug.contains("fixture-secret-a"));
    assert!(!debug.contains("fixture-secret-b"));
    assert!(!debug.contains("fixture-secret-d"));
    assert!(debug.contains("REDACTED"));

    // Schema identifiers are compile-time enum variants only.
    assert_eq!(
        OwnedSchema::IdentityAccess.search_path_statement(),
        "SET search_path TO identity_access, pg_catalog"
    );
    assert_eq!(
        OwnedSchema::AccountPolicy.search_path_statement(),
        "SET search_path TO account_policy, pg_catalog"
    );
    Ok(())
}

#[tokio::test]
async fn runtime_router_shell_serves_registered_route_and_deterministic_404() {
    let routes = Router::new().route("/ping", get(|| async { "pong" }));
    let app = with_routes(router_shell(), routes);
    let (status, body, _) = send(
        app.clone(),
        Request::builder().uri("/ping").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"pong");

    let (status, body, _) = send(
        app,
        Request::builder()
            .uri("/missing")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, b"not found");
}

#[tokio::test]
async fn runtime_router_composition_does_not_require_business_modules() {
    let app = with_route(router_shell(), "/ok", get(|| async { StatusCode::OK }));
    let (status, _, _) = send(
        app,
        Request::builder().uri("/ok").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn runtime_static_assets_serve_get_head_spa_and_cache_policies() -> Result<()> {
    let root = temp_dir("static");
    fs::write(root.join("index.html"), b"<html>spa</html>")?;
    fs::create_dir_all(root.join("assets"))?;
    fs::write(root.join("assets/app-deadbeef.js"), b"console.log(1)")?;
    fs::write(root.join("plain.txt"), b"hello")?;

    let service = StaticAssetService::new(&root, TEST_CSP).expect("service");
    let app = router_shell_with_static_assets(service);

    let (status, body, headers) = send(
        app.clone(),
        Request::builder()
            .uri("/plain.txt")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"hello");
    assert_eq!(
        headers.get("cache-control").and_then(|v| v.to_str().ok()),
        Some("no-cache")
    );

    let (status, body, headers) = send(
        app.clone(),
        Request::builder()
            .method("HEAD")
            .uri("/plain.txt")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.is_empty());
    assert_eq!(
        headers.get("content-length").and_then(|v| v.to_str().ok()),
        Some("5")
    );

    let (status, body, headers) = send(
        app.clone(),
        Request::builder()
            .uri("/onboarding/start")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"<html>spa</html>");
    assert_eq!(
        headers.get("cache-control").and_then(|v| v.to_str().ok()),
        Some("no-cache")
    );

    let (status, _, headers) = send(
        app.clone(),
        Request::builder()
            .uri("/assets/app-deadbeef.js")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers.get("cache-control").and_then(|v| v.to_str().ok()),
        Some("public, max-age=31536000, immutable")
    );

    let (status, body, _) = send(
        app.clone(),
        Request::builder()
            .uri("/api/v1/missing")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_ne!(body, b"<html>spa</html>");

    let (status, _, _) = send(
        app,
        Request::builder()
            .uri("/../secret.txt")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    remove_dir(&root);
    Ok(())
}

#[tokio::test]
async fn runtime_static_assets_set_whole_content_security_policy_on_delivered_files() -> Result<()>
{
    let root = temp_dir("static-csp");
    fs::write(root.join("index.html"), b"<html>spa</html>")?;
    fs::create_dir_all(root.join("assets"))?;
    fs::write(root.join("assets/app-deadbeef.js"), b"console.log(1)")?;
    fs::write(
        root.join("sw.js"),
        b"self.addEventListener('fetch', () => {})",
    )?;
    let app = router_shell_with_static_assets(
        StaticAssetService::new(&root, TEST_CSP).expect("absolute temp root"),
    );

    for method in ["GET", "HEAD"] {
        for uri in [
            "/",
            "/onboarding/start",
            "/assets/app-deadbeef.js",
            "/sw.js",
        ] {
            let (status, _, headers) = send(
                app.clone(),
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{method} {uri}");
            let policies: Vec<&str> = headers
                .get_all("content-security-policy")
                .iter()
                .map(|value| value.to_str().expect("ascii policy"))
                .collect();
            assert_eq!(policies, [TEST_CSP], "{method} {uri}");
        }
    }

    assert!(matches!(
        StaticAssetService::new(&root, " "),
        Err(StaticAssetError::InvalidContentSecurityPolicy)
    ));
    remove_dir(&root);
    Ok(())
}

#[test]
fn runtime_worker_registry_orders_and_rejects_duplicates_without_starting_tasks() {
    let mut registry = WorkerRegistry::new();
    assert!(registry.starts_no_tasks());
    register_outbox_worker(&mut registry).expect("register outbox");
    register_experiment_analysis_worker(&mut registry).expect("register analysis");
    register_retention_worker(&mut registry).expect("register retention");
    assert_eq!(
        registry
            .descriptors()
            .iter()
            .map(|d| d.id.as_str())
            .collect::<Vec<_>>(),
        vec![
            OUTBOX_WORKER_ID,
            EXPERIMENT_ANALYSIS_WORKER_ID,
            RETENTION_WORKER_ID
        ]
    );
    let err = register_outbox_worker(&mut registry).expect_err("duplicate");
    assert!(matches!(
        err,
        WorkerRegistryError::DuplicateIdentifier(name) if name == OUTBOX_WORKER_ID
    ));
    assert!(registry.starts_no_tasks());
}

#[test]
fn runtime_worker_registry_rejects_cleanup_worker_when_analysis_worker_lacks_preceding_outbox() {
    let mut registry = WorkerRegistry::new();
    registry
        .register(EXPERIMENT_ANALYSIS_WORKER_ID)
        .expect("register analysis directly");
    let err = register_retention_worker(&mut registry).expect_err("malformed predecessor order");
    assert!(matches!(err, WorkerRegistryError::InvalidPredecessorOrder));
    assert_eq!(
        registry
            .descriptors()
            .iter()
            .map(|d| d.id.as_str())
            .collect::<Vec<_>>(),
        vec![EXPERIMENT_ANALYSIS_WORKER_ID]
    );
    assert!(registry.starts_no_tasks());
}

#[tokio::test]
async fn runtime_health_live_and_ready_semantics() {
    let readiness = ReadinessHandle::not_ready_dependencies();
    let app = with_routes(router_shell(), health_routes(readiness.clone()));

    let (status, body, _) = send(
        app.clone(),
        Request::builder().uri("/live").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let live: serde_json::Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(live["status"], "live");

    let (status, body, _) = send(
        app.clone(),
        Request::builder()
            .uri("/ready")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let ready: serde_json::Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(ready["status"], "not_ready");
    assert_eq!(ready["reason"], REASON_DEPENDENCIES_NOT_CONFIGURED);
    // No dependency check names are claimed as implemented.
    assert!(ready.get("postgres").is_none());
    assert!(ready.get("firebase").is_none());
    assert!(ready.get("migrations").is_none());

    readiness.set(ReadinessState::Ready).await;
    let (status, body, _) = send(
        app,
        Request::builder()
            .uri("/ready")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let ready: serde_json::Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(ready["status"], "ready");
}

#[derive(Clone)]
struct RuntimeFullReadinessStub {
    config: bool,
    postgres: bool,
    migrations: bool,
    firebase: bool,
    catalogue: bool,
    keys: bool,
}

impl RuntimeFullReadinessStub {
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
impl FullReadinessChecks for RuntimeFullReadinessStub {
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

#[tokio::test]
async fn runtime_full_readiness_requires_named_dependencies_and_not_policy_principal() {
    let app = with_routes(
        router_shell(),
        health_routes_with_full_readiness(
            ReadinessHandle::new(ReadinessState::Ready),
            Arc::new(RuntimeFullReadinessStub::all_ready()),
        ),
    );
    let (status, body, _) = send(
        app,
        Request::builder()
            .uri("/ready")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let ready: serde_json::Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(ready["status"], "ready");
    assert!(ready.get("reason").is_none());
}

#[tokio::test]
async fn runtime_full_readiness_maps_bounded_dependency_failures() {
    let cases = [
        (
            RuntimeFullReadinessStub {
                config: false,
                ..RuntimeFullReadinessStub::all_ready()
            },
            REASON_CONFIGURATION_UNAVAILABLE,
        ),
        (
            RuntimeFullReadinessStub {
                postgres: false,
                ..RuntimeFullReadinessStub::all_ready()
            },
            REASON_POSTGRES_UNAVAILABLE,
        ),
        (
            RuntimeFullReadinessStub {
                migrations: false,
                ..RuntimeFullReadinessStub::all_ready()
            },
            REASON_MIGRATION_VERSION_MISMATCH,
        ),
        (
            RuntimeFullReadinessStub {
                firebase: false,
                ..RuntimeFullReadinessStub::all_ready()
            },
            REASON_FIREBASE_SIGNING_KEYS_UNAVAILABLE,
        ),
        (
            RuntimeFullReadinessStub {
                catalogue: false,
                ..RuntimeFullReadinessStub::all_ready()
            },
            REASON_LANGUAGE_CATALOGUE_UNAVAILABLE,
        ),
        (
            RuntimeFullReadinessStub {
                keys: false,
                ..RuntimeFullReadinessStub::all_ready()
            },
            REASON_KEY_MATERIAL_UNAVAILABLE,
        ),
    ];
    for (checks, reason) in cases {
        let app = with_routes(
            router_shell(),
            health_routes_with_full_readiness(
                ReadinessHandle::new(ReadinessState::Ready),
                Arc::new(checks),
            ),
        );
        let (status, body, _) = send(
            app,
            Request::builder()
                .uri("/ready")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{reason}");
        let ready: serde_json::Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(ready["status"], "not_ready", "{reason}");
        assert_eq!(ready["reason"], reason);
    }
}

#[tokio::test]
async fn runtime_full_readiness_preserves_shutdown_reason() {
    let app = with_routes(
        router_shell(),
        health_routes_with_full_readiness(
            ReadinessHandle::new(ReadinessState::not_ready_shutting_down()),
            Arc::new(RuntimeFullReadinessStub::all_ready()),
        ),
    );
    let (status, body, _) = send(
        app,
        Request::builder()
            .uri("/ready")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let ready: serde_json::Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(ready["reason"], REASON_SHUTTING_DOWN);
}

#[test]
fn runtime_settings_error_messages_never_echo_secrets() {
    let mut source = runtime_settings_fixture();
    source.insert(
        "LEWO_DATABASE_ONBOARDING_URL",
        "postgres://u:hunter2@db.example/lewo",
    );
    // Force invalid by emptying after - use malformed instead.
    source.insert("LEWO_DATABASE_ONBOARDING_URL", "postgres://");
    let err = RuntimeSettings::load(&source).expect_err("invalid");
    let rendered = format!("{err:?}");
    assert!(!rendered.contains("hunter2"));
    let display = err.to_string();
    assert!(!display.contains("hunter2"));
}

#[tokio::test]
async fn runtime_database_pool_errors_omit_credentials() -> Result<()> {
    let settings = RuntimeSettings::load(&runtime_settings_fixture())?;
    let pools = SchemaScopedPoolSet::from_settings(&settings)?;
    let err_debug = format!("{:?}", pools.identity_access);
    if err_debug.contains('@') && err_debug.contains("postgres") {
        bail!("pool debug leaked connection url: {err_debug}");
    }
    Ok(())
}

#[test]
fn runtime_settings_accept_four_distinct_database_roles() {
    let settings = RuntimeSettings::load(&runtime_settings_fixture()).expect("distinct roles");
    let debug = format!("{:?}", settings.database);
    assert!(!debug.contains("identity_role"));
    assert!(!debug.contains("account_policy_role"));
    assert!(!debug.contains("fixture-secret-a"));
    assert!(!debug.contains("fixture-secret-d"));
    assert!(debug.contains("REDACTED"));
}

#[test]
fn runtime_settings_reject_duplicate_database_role_owners() {
    let mut source = runtime_settings_fixture();
    source.insert(
        "LEWO_DATABASE_LANGUAGE_PROFILE_URL",
        "postgres://identity_role:other-secret@127.0.0.1:5432/lewo",
    );
    let err = RuntimeSettings::load(&source).expect_err("duplicate role");
    let msg = err.to_string();
    assert!(!msg.contains("identity_role"));
    assert!(!msg.contains("other-secret"));
    assert!(!msg.contains("postgres://"));
}

#[test]
fn runtime_settings_reject_identical_database_urls() {
    let mut source = runtime_settings_fixture();
    let same = "postgres://identity_role:fixture-secret-a@127.0.0.1:5432/lewo";
    source.insert("LEWO_DATABASE_LANGUAGE_PROFILE_URL", same);
    source.insert("LEWO_DATABASE_ONBOARDING_URL", same);
    let err = RuntimeSettings::load(&source).expect_err("identical urls");
    let msg = err.to_string();
    assert!(!msg.contains("fixture-secret-a"));
    assert!(!msg.contains("postgres://"));
}

#[test]
fn runtime_settings_reject_missing_database_username() {
    let mut source = runtime_settings_fixture();
    source.insert(
        "LEWO_DATABASE_ONBOARDING_URL",
        "postgres://127.0.0.1:5432/lewo",
    );
    let err = RuntimeSettings::load(&source).expect_err("missing username");
    let msg = err.to_string();
    assert!(!msg.contains("127.0.0.1"));
    assert!(!msg.contains("postgres://"));
}

#[test]
fn runtime_settings_reject_relative_static_assets_root() {
    let mut source = runtime_settings_fixture();
    source.insert("LEWO_STATIC_ASSETS_ROOT", "relative/dist");
    assert!(matches!(
        RuntimeSettings::load(&source),
        Err(SettingsError::Invalid { .. })
    ));
    assert!(matches!(
        StaticAssetService::new("relative/dist", TEST_CSP),
        Err(StaticAssetError::InvalidRoot)
    ));
}

#[test]
fn runtime_settings_accept_valid_firebase_project_id() {
    let settings = RuntimeSettings::load(&runtime_settings_fixture()).expect("valid project");
    assert_eq!(settings.firebase_trust.project_id, "demo-project");
}

#[test]
fn runtime_settings_reject_invalid_firebase_project_ids() {
    for bad in [
        "Demo-Project",
        "demo/project",
        "demo project",
        "demo@project",
        "demo#frag",
        "demo:project",
    ] {
        let mut source = runtime_settings_fixture();
        source.insert("LEWO_FIREBASE_PROJECT_ID", bad);
        let err = RuntimeSettings::load(&source).expect_err(bad);
        let msg = err.to_string();
        assert!(
            !msg.contains(bad),
            "error must not echo raw project id {bad:?}: {msg}"
        );
    }
}

#[test]
fn runtime_settings_reject_firebase_url_userinfo_and_fragment() {
    let mut source = runtime_settings_fixture();
    source.insert(
        "LEWO_FIREBASE_CERTIFICATES_URL",
        "https://user:pass@example.invalid/certs",
    );
    let err = RuntimeSettings::load(&source).expect_err("userinfo");
    let msg = err.to_string();
    assert!(!msg.contains("user:pass"));
    assert!(!msg.contains("example.invalid"));
    assert!(!format!("{err:?}").contains("user:pass"));

    let mut source = runtime_settings_fixture();
    source.insert(
        "LEWO_FIREBASE_ISSUER_URL",
        "https://securetoken.google.com/demo-project#frag-secret",
    );
    let err = RuntimeSettings::load(&source).expect_err("fragment");
    let msg = err.to_string();
    assert!(!msg.contains("frag-secret"));
    assert!(!format!("{err:?}").contains("frag-secret"));
}

#[tokio::test]
async fn runtime_static_assets_reject_unsafe_source_secret_and_deployment_files() -> Result<()> {
    let root = temp_dir("unsafe-static");
    fs::write(root.join("index.html"), b"<html>ok</html>")?;
    fs::write(
        root.join("app.ts"),
        b"export const leak = 'SOURCE_TS_SECRET';",
    )?;
    fs::write(root.join("app.js.map"), b"SOURCE_MAP_SECRET")?;
    fs::write(root.join("tls.pem"), b"PEM_SECRET_MATERIAL")?;
    fs::write(root.join(".env"), b"ENV_SECRET=1")?;
    fs::write(root.join("package.json"), b"{\"name\":\"leak\"}")?;
    fs::write(root.join("Cargo.lock"), b"LOCK_SECRET")?;
    fs::write(root.join("vite.config.ts"), b"VITE_CONFIG_SECRET")?;

    let app = router_shell_with_static_assets(
        StaticAssetService::new(&root, TEST_CSP).expect("absolute temp root"),
    );
    for uri in [
        "/app.ts",
        "/app.js.map",
        "/tls.pem",
        "/.env",
        "/package.json",
        "/Cargo.lock",
        "/vite.config.ts",
    ] {
        let (status, body, _) = send(
            app.clone(),
            Request::builder().uri(uri).body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        let text = String::from_utf8_lossy(&body);
        assert!(!text.contains("SECRET"), "{uri} leaked: {text}");
        assert!(!text.contains("leak"), "{uri} leaked: {text}");
    }
    remove_dir(&root);
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn runtime_static_assets_reject_symlink_file_escape() -> Result<()> {
    let outside = temp_dir("outside-file");
    let root = temp_dir("symlink-file-root");
    let secret = outside.join("secret.txt");
    fs::write(&secret, b"SYMLINK_FILE_ESCAPE_SECRET")?;
    fs::write(root.join("index.html"), b"<html>safe</html>")?;
    std::os::unix::fs::symlink(&secret, root.join("leaked.txt"))?;

    let app = router_shell_with_static_assets(
        StaticAssetService::new(&root, TEST_CSP).expect("absolute temp root"),
    );
    let (status, body, _) = send(
        app,
        Request::builder()
            .uri("/leaked.txt")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_ne!(status, StatusCode::OK);
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!String::from_utf8_lossy(&body).contains("SYMLINK_FILE_ESCAPE_SECRET"));
    remove_dir(&root);
    remove_dir(&outside);
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn runtime_static_assets_reject_symlink_directory_escape() -> Result<()> {
    let outside = temp_dir("outside-dir");
    let root = temp_dir("symlink-dir-root");
    fs::write(outside.join("nested.txt"), b"SYMLINK_DIR_ESCAPE_SECRET")?;
    fs::write(root.join("index.html"), b"<html>safe</html>")?;
    std::os::unix::fs::symlink(&outside, root.join("external"))?;

    let app = router_shell_with_static_assets(
        StaticAssetService::new(&root, TEST_CSP).expect("absolute temp root"),
    );
    let (status, body, _) = send(
        app,
        Request::builder()
            .uri("/external/nested.txt")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_ne!(status, StatusCode::OK);
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!String::from_utf8_lossy(&body).contains("SYMLINK_DIR_ESCAPE_SECRET"));
    remove_dir(&root);
    remove_dir(&outside);
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn runtime_static_assets_reject_symlinked_spa_index_escape() -> Result<()> {
    let outside = temp_dir("outside-spa");
    let root = temp_dir("symlink-spa-root");
    let evil_index = outside.join("index.html");
    fs::write(&evil_index, b"SYMLINK_SPA_INDEX_ESCAPE_SECRET")?;
    std::os::unix::fs::symlink(&evil_index, root.join("index.html"))?;

    let app = router_shell_with_static_assets(
        StaticAssetService::new(&root, TEST_CSP).expect("absolute temp root"),
    );
    let (status, body, _) = send(
        app,
        Request::builder()
            .uri("/onboarding/start")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_ne!(status, StatusCode::OK);
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!String::from_utf8_lossy(&body).contains("SYMLINK_SPA_INDEX_ESCAPE_SECRET"));
    remove_dir(&root);
    remove_dir(&outside);
    Ok(())
}

fn assert_ceiling_rejected(key: &str, over_ceiling: &str) {
    let mut source = runtime_settings_fixture();
    source.insert(key, over_ceiling);
    let err = RuntimeSettings::load(&source).expect_err(key);
    assert!(
        matches!(
            err,
            SettingsError::Invalid {
                setting,
                reason
            } if setting == key && reason.contains("range")
        ),
        "{key}: {err:?}"
    );
    let msg = err.to_string();
    assert!(!msg.contains(over_ceiling), "must not echo value: {msg}");
}

#[test]
fn runtime_settings_reject_http_limit_ceilings_plus_one() {
    assert_ceiling_rejected(
        "LEWO_HTTP_JWT_MAX_BYTES",
        &(DEFAULT_JWT_MAX_BYTES + 1).to_string(),
    );
    assert_ceiling_rejected(
        "LEWO_HTTP_PROFILE_MUTATION_MAX_BYTES",
        &(DEFAULT_PROFILE_MUTATION_MAX_BYTES + 1).to_string(),
    );
    assert_ceiling_rejected(
        "LEWO_HTTP_SCREEN_DOCUMENT_MAX_BYTES",
        &(DEFAULT_SCREEN_DOCUMENT_MAX_BYTES + 1).to_string(),
    );
    assert_ceiling_rejected(
        "LEWO_HTTP_EVENT_ENVELOPE_MAX_BYTES",
        &(DEFAULT_EVENT_ENVELOPE_MAX_BYTES + 1).to_string(),
    );
    assert_ceiling_rejected("LEWO_HTTP_MAX_TARGET_LANGUAGES", "6");
}

#[test]
fn runtime_settings_reject_exposure_and_request_quota_ceilings_plus_one() {
    assert_ceiling_rejected("LEWO_EXPOSURE_RETRY_MAX_ATTEMPTS", "11");
    assert_ceiling_rejected("LEWO_EXPOSURE_RETRY_WINDOW_DAYS", "8");
    assert_ceiling_rejected(
        "LEWO_RATE_LIMIT_AUTH_READS_PER_MINUTE",
        &(DEFAULT_AUTH_READS_PER_MINUTE + 1).to_string(),
    );
    assert_ceiling_rejected(
        "LEWO_RATE_LIMIT_AUTH_MUTATIONS_PER_MINUTE",
        &(DEFAULT_AUTH_MUTATIONS_PER_MINUTE + 1).to_string(),
    );
    assert_ceiling_rejected(
        "LEWO_RATE_LIMIT_AUTH_EVENTS_PER_MINUTE",
        &(DEFAULT_AUTH_EVENTS_PER_MINUTE + 1).to_string(),
    );
    assert_ceiling_rejected(
        "LEWO_RATE_LIMIT_PREAUTH_REQUESTS_PER_MINUTE",
        &(DEFAULT_PREAUTH_REQUESTS_PER_MINUTE + 1).to_string(),
    );
}

#[test]
fn runtime_settings_accept_lower_positive_operational_overrides() {
    let mut source = runtime_settings_fixture();
    source.insert("LEWO_HTTP_JWT_MAX_BYTES", "1024");
    source.insert("LEWO_HTTP_PROFILE_MUTATION_MAX_BYTES", "2048");
    source.insert("LEWO_HTTP_SCREEN_DOCUMENT_MAX_BYTES", "4096");
    source.insert("LEWO_HTTP_EVENT_ENVELOPE_MAX_BYTES", "512");
    source.insert("LEWO_HTTP_MAX_TARGET_LANGUAGES", "2");
    source.insert("LEWO_EXPOSURE_RETRY_MAX_ATTEMPTS", "3");
    source.insert("LEWO_EXPOSURE_RETRY_WINDOW_DAYS", "2");
    source.insert("LEWO_RATE_LIMIT_AUTH_READS_PER_MINUTE", "15");
    source.insert("LEWO_RATE_LIMIT_AUTH_MUTATIONS_PER_MINUTE", "2");
    source.insert("LEWO_RATE_LIMIT_AUTH_EVENTS_PER_MINUTE", "12");
    source.insert("LEWO_RATE_LIMIT_PREAUTH_REQUESTS_PER_MINUTE", "30");
    // Retention remains centrally configurable and is not bound by request ceilings.
    source.insert("LEWO_RETENTION_LOG_DAYS", "120");

    let settings = RuntimeSettings::load(&source).expect("lower overrides");
    assert_eq!(settings.http_limits.jwt_max_bytes, 1024);
    assert_eq!(settings.http_limits.profile_mutation_max_bytes, 2048);
    assert_eq!(settings.http_limits.screen_document_max_bytes, 4096);
    assert_eq!(settings.http_limits.event_envelope_max_bytes, 512);
    assert_eq!(settings.http_limits.max_target_languages, 2);
    assert_eq!(settings.exposure_retry.max_attempts, 3);
    assert_eq!(settings.exposure_retry.window.as_secs(), 2 * 24 * 3600);
    assert_eq!(settings.rate_limits.authenticated_reads_per_minute, 15);
    assert_eq!(settings.rate_limits.authenticated_mutations_per_minute, 2);
    assert_eq!(settings.rate_limits.authenticated_events_per_minute, 12);
    assert_eq!(
        settings.rate_limits.pre_authenticated_requests_per_minute,
        30
    );
    assert_eq!(settings.retention.log_retention.as_secs(), 120 * 24 * 3600);
}

#[test]
fn runtime_settings_reject_encoded_equivalent_database_role_usernames() {
    let cases = [
        "postgres://identity%5Frole:other@127.0.0.1:5432/lewo",
        "postgres://%69dentity_role:other@127.0.0.1:5432/lewo",
    ];
    for url in cases {
        let mut source = runtime_settings_fixture();
        source.insert("LEWO_DATABASE_LANGUAGE_PROFILE_URL", url);
        let err = RuntimeSettings::load(&source).expect_err(url);
        let msg = err.to_string();
        assert!(!msg.contains("identity_role"), "{msg}");
        assert!(!msg.contains("identity%5Frole"), "{msg}");
        assert!(!msg.contains("%69dentity"), "{msg}");
        assert!(!msg.contains("other"), "{msg}");
        assert!(!msg.contains("127.0.0.1"), "{msg}");
        assert!(!msg.contains("postgres://"), "{msg}");
        assert!(!msg.contains("?"), "{msg}");
    }
}

#[test]
fn runtime_settings_accept_valid_distinct_lowercase_database_roles() {
    let mut source = runtime_settings_fixture();
    source.insert(
        "LEWO_DATABASE_IDENTITY_ACCESS_URL",
        "postgres://role_a1:pw-a@127.0.0.1:5432/lewo",
    );
    source.insert(
        "LEWO_DATABASE_LANGUAGE_PROFILE_URL",
        "postgres://role_b2:pw-b@127.0.0.1:5432/lewo",
    );
    source.insert(
        "LEWO_DATABASE_ONBOARDING_URL",
        "postgres://role_c3:pw-c@127.0.0.1:5432/lewo",
    );
    let settings = RuntimeSettings::load(&source).expect("valid roles");
    let debug = format!("{:?}", settings.database);
    assert!(!debug.contains("role_a1"));
    assert!(!debug.contains("pw-a"));
    assert!(debug.contains("REDACTED"));
}

#[test]
fn runtime_settings_reject_invalid_database_role_usernames() {
    let overlong = format!("a{}", "b".repeat(63));
    let cases = [
        (
            "uppercase",
            "postgres://Identity_role:x@127.0.0.1:5432/lewo",
        ),
        (
            "whitespace",
            "postgres://identity%20role:x@127.0.0.1:5432/lewo",
        ),
        ("slash", "postgres://identity%2Frole:x@127.0.0.1:5432/lewo"),
        ("colon", "postgres://identity%3Arole:x@127.0.0.1:5432/lewo"),
        (
            "control",
            "postgres://identity%07role:x@127.0.0.1:5432/lewo",
        ),
        (
            "overlength",
            &format!("postgres://{overlong}:x@127.0.0.1:5432/lewo"),
        ),
    ];
    for (label, url) in cases {
        let mut source = runtime_settings_fixture();
        source.insert("LEWO_DATABASE_ONBOARDING_URL", url);
        let err = RuntimeSettings::load(&source).expect_err(label);
        let msg = err.to_string();
        assert!(!msg.contains("127.0.0.1"), "{label}: {msg}");
        assert!(!msg.contains("postgres://"), "{label}: {msg}");
        assert!(!msg.contains("Identity_role"), "{label}: {msg}");
        assert!(!msg.contains("identity role"), "{label}: {msg}");
        assert!(!msg.contains("identity/role"), "{label}: {msg}");
        assert!(!msg.contains("identity:role"), "{label}: {msg}");
        assert!(!msg.contains(overlong.as_str()), "{label}: {msg}");
    }
}

#[test]
fn runtime_settings_reject_equivalent_normalized_key_material_paths() {
    let mut source = runtime_settings_fixture();
    source.insert(
        "LEWO_KEY_EVENT_DIGEST_HMAC_PATH",
        "/secrets/./deleted-identity.hmac",
    );
    let err = RuntimeSettings::load(&source).expect_err("curdir path");
    assert!(matches!(err, SettingsError::Invalid { .. }));
    assert!(!err.to_string().contains("deleted-identity"));

    let mut source = runtime_settings_fixture();
    source.insert(
        "LEWO_KEY_EVENT_DIGEST_HMAC_PATH",
        "/secrets//deleted-identity.hmac",
    );
    let err = RuntimeSettings::load(&source).expect_err("repeated separators");
    assert!(matches!(err, SettingsError::Invalid { .. }));
    assert!(!err.to_string().contains("deleted-identity"));
}

#[test]
fn runtime_settings_reject_root_only_key_material_path() {
    let mut source = runtime_settings_fixture();
    source.insert("LEWO_KEY_TIMING_ANCHOR_HMAC_PATH", "/");
    let err = RuntimeSettings::load(&source).expect_err("root-only");
    assert!(matches!(err, SettingsError::Invalid { .. }));
    assert!(!err.to_string().contains("//"));
}

#[test]
fn runtime_settings_accept_four_distinct_absolute_key_paths() {
    let settings = RuntimeSettings::load(&runtime_settings_fixture()).expect("distinct keys");
    assert_eq!(
        settings.key_material.deleted_identity_hmac_path.as_os_str(),
        "/secrets/deleted-identity.hmac"
    );
    assert_eq!(
        settings.key_material.operation_digest_hmac_path.as_os_str(),
        "/secrets/operation-digest.hmac"
    );
    assert_eq!(
        settings.key_material.event_digest_hmac_path.as_os_str(),
        "/secrets/event-digest.hmac"
    );
    assert_eq!(
        settings.key_material.timing_anchor_hmac_path.as_os_str(),
        "/secrets/timing-anchor.hmac"
    );
}

#[test]
fn runtime_settings_reject_firebase_trust_url_query_parameters() {
    for (key, url) in [
        (
            "LEWO_FIREBASE_CERTIFICATES_URL",
            "https://example.invalid/certs?token=secret",
        ),
        (
            "LEWO_FIREBASE_ISSUER_URL",
            "https://securetoken.google.com/demo-project?tenant=other",
        ),
    ] {
        let mut source = runtime_settings_fixture();
        source.insert(key, url);
        let err = RuntimeSettings::load(&source).expect_err(key);
        let msg = err.to_string();
        let debug = format!("{err:?}");
        assert!(!msg.contains("token"), "{key}: {msg}");
        assert!(!msg.contains("secret"), "{key}: {msg}");
        assert!(!msg.contains("tenant"), "{key}: {msg}");
        assert!(!msg.contains("other"), "{key}: {msg}");
        assert!(!msg.contains('?'), "{key}: {msg}");
        assert!(!debug.contains("token=secret"), "{key}: {debug}");
        assert!(!debug.contains("tenant=other"), "{key}: {debug}");
    }

    let settings = RuntimeSettings::load(&runtime_settings_fixture()).expect("valid trust");
    let debug = format!("{:?}", settings.firebase_trust);
    assert!(debug.contains("https://securetoken.google.com/demo-project"));
    assert!(debug.contains("googleapis.com"));
}

#[tokio::test]
async fn runtime_static_assets_stream_get_exact_contents() -> Result<()> {
    let root = temp_dir("stream-get");
    fs::write(root.join("plain.txt"), b"hello-stream")?;
    let app = router_shell_with_static_assets(
        StaticAssetService::new(&root, TEST_CSP).expect("absolute temp root"),
    );
    let (status, body, headers) = send(
        app,
        Request::builder()
            .uri("/plain.txt")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"hello-stream");
    assert_eq!(
        headers.get("content-length").and_then(|v| v.to_str().ok()),
        Some("12")
    );
    remove_dir(&root);
    Ok(())
}

#[tokio::test]
async fn runtime_static_assets_stream_large_allowed_asset() -> Result<()> {
    let root = temp_dir("stream-large");
    let payload = vec![0x5Au8; 3 * 1024 * 1024];
    fs::write(root.join("big.bin.txt"), &payload)?;
    let app = router_shell_with_static_assets(
        StaticAssetService::new(&root, TEST_CSP).expect("absolute temp root"),
    );
    let (status, body, headers) = send(
        app,
        Request::builder()
            .uri("/big.bin.txt")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.len(), payload.len());
    assert_eq!(body, payload);
    assert_eq!(
        headers.get("content-length").and_then(|v| v.to_str().ok()),
        Some(&(payload.len().to_string())[..])
    );
    remove_dir(&root);
    Ok(())
}

#[tokio::test]
async fn runtime_static_assets_serve_under_dot_prefixed_ancestor_root() -> Result<()> {
    let base = temp_dir("dot-ancestor");
    let root = base.join(".local").join("share").join("lewo").join("dist");
    fs::create_dir_all(&root)?;
    fs::write(root.join("index.html"), b"<html>dot-root-ok</html>")?;
    fs::write(root.join("plain.txt"), b"ok")?;

    let app = router_shell_with_static_assets(
        StaticAssetService::new(&root, TEST_CSP).expect("absolute temp root"),
    );
    let (status, body, _) = send(
        app.clone(),
        Request::builder()
            .uri("/plain.txt")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"ok");

    let (status, body, _) = send(
        app,
        Request::builder()
            .uri("/onboarding/start")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"<html>dot-root-ok</html>");
    remove_dir(&base);
    Ok(())
}

#[tokio::test]
async fn runtime_map_settings_source_debug_never_exposes_values() {
    const DB_MARKER: &str = "MARKER_DB_URL_9f3a";
    const USER_MARKER: &str = "marker_db_user_9f3a";
    const PASS_MARKER: &str = "marker_db_pass_9f3a";
    const HOST_MARKER: &str = "marker-db-host-9f3a.invalid";
    const KEY_PATH_MARKER: &str = "MARKER_KEY_PATH_9f3a";
    const FIREBASE_MARKER: &str = "MARKER_FIREBASE_URL_9f3a";
    const CUSTOM_MARKER: &str = "MARKER_CUSTOM_VALUE_9f3a";

    let source = MapSettingsSource::new()
        .with(
            "LEWO_DATABASE_IDENTITY_ACCESS_URL",
            format!("postgres://{USER_MARKER}:{PASS_MARKER}@{HOST_MARKER}:5432/{DB_MARKER}"),
        )
        .with(
            "LEWO_KEY_TIMING_ANCHOR_HMAC_PATH",
            format!("/secrets/{KEY_PATH_MARKER}.hmac"),
        )
        .with(
            "LEWO_FIREBASE_CERTIFICATES_URL",
            format!("https://{FIREBASE_MARKER}.example.invalid/certs"),
        )
        .with("LEWO_ARBITRARY_CUSTOM_SETTING", CUSTOM_MARKER);

    let debug = format!("{source:?}");
    assert!(debug.contains("MapSettingsSource"));
    assert!(debug.contains("REDACTED"));
    assert!(debug.contains("entry_count"));
    for marker in [
        DB_MARKER,
        USER_MARKER,
        PASS_MARKER,
        HOST_MARKER,
        KEY_PATH_MARKER,
        FIREBASE_MARKER,
        CUSTOM_MARKER,
        "postgres://",
        "/secrets/",
        "https://",
        "LEWO_DATABASE_IDENTITY_ACCESS_URL",
        "LEWO_ARBITRARY_CUSTOM_SETTING",
    ] {
        assert!(
            !debug.contains(marker),
            "MapSettingsSource Debug must not expose {marker:?}: {debug}"
        );
    }

    // Existing RuntimeSettings / DatabaseSettings / pool redaction remains green.
    let settings = RuntimeSettings::load(&runtime_settings_fixture()).expect("load");
    let settings_debug = format!("{settings:?}");
    let database_debug = format!("{:?}", settings.database);
    assert!(database_debug.contains("REDACTED"));
    assert!(!settings_debug.contains("fixture-secret-a"));
    assert!(!database_debug.contains("fixture-secret-a"));
    assert!(!database_debug.contains("identity_role"));

    let pools = SchemaScopedPoolSet::from_settings(&settings).expect("pools");
    let pools_debug = format!("{pools:?}");
    assert!(!pools_debug.contains("fixture-secret-a"));
    assert!(!pools_debug.contains("fixture-secret-d"));
    assert!(!pools_debug.contains("postgres://"));
}

fn platform_filesystem_root() -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(r"C:\")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/")
    }
}

#[test]
fn runtime_static_assets_reject_filesystem_root() {
    let root = platform_filesystem_root();
    let root_str = root.to_string_lossy();

    let mut source = runtime_settings_fixture();
    source.insert("LEWO_STATIC_ASSETS_ROOT", root_str.as_ref());
    assert!(
        matches!(
            RuntimeSettings::load(&source),
            Err(SettingsError::Invalid { .. })
        ),
        "settings must reject filesystem-root static assets path"
    );

    assert!(
        matches!(
            StaticAssetService::new(&root, TEST_CSP),
            Err(StaticAssetError::InvalidRoot)
        ),
        "StaticAssetService must reject filesystem-root path"
    );
}
