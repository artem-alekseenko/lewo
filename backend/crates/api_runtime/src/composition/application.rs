//! Final application composition (T277).
//!
//! Extends [`super::guided_application`] with event ingestion, worker loops (outbox,
//! experiment-analysis, retention, learning outbox), full observability, and full readiness. Guided
//! profile and screen routes are reused rather than reconstructed (ADR-0006).
//!
//! Does not migrate, bind, spawn workers, or install the process tracing subscriber
//! during [`Application::from_source`]. The process binary `src/main.rs` (T278) runs
//! only through [`run`].

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use account_policy::interface::{DocumentRegistryCheck, PolicyTelemetrySink};
use async_trait::async_trait;
use axum::Router;
use axum::middleware;
use identity_access::interface::cleanup as identity_cleanup;
use language_profile::application::DEFAULT_FULL_OPERATION_RETENTION_MICROS;
use language_profile::interface::cleanup as profile_cleanup;
use onboarding::domain::screen_document::ScreenDocumentId;
use onboarding::interface::event_ingestion::ingest_onboarding_event_from_secret;
use onboarding::interface::experiment_analysis::experiment_analysis_ports;
use onboarding::interface::issued_document::{
    IssuedDocumentTimingLookup as OnboardingIssuedDocumentTimingLookup,
    issued_document_timing_lookup,
};
use onboarding::interface::timing_anchor::timing_anchor_verifier_from_secret;
use shared_kernel::ProductUserId;
use thiserror::Error;
use tokio::net::TcpListener;

use super::full_readiness::ModuleOwnedFullReadiness;
use super::guided_application::{
    GuidedApplicationError, assemble_guided_api_routes, assemble_policy_api_routes,
    attach_correlation, build_guided_process_parts, check_document_registry, layer_protected_api,
    load_hmac_secret, with_preview_gate,
};
use super::lifecycle::{
    DrainServeError, ProcessDrain, WorkerClaimStops, serve_until_drained, termination_signal,
};
use super::vocabulary::VocabularyComposition;
use crate::config::{EnvSettingsSource, SettingsSource};
use crate::http::health::health_routes_with_full_readiness;
use crate::http::router::{
    router_shell_with_static_assets, with_full_route_controls, with_vocabulary_not_found,
};
use crate::http::routes::onboarding_events::{
    IssuedDocumentTimingLookup, IssuedDocumentTimingLookupError, OnboardingEventRouteState,
};
use crate::http::routes::register_onboarding_event_routes;
use crate::observability::{
    ObservabilitySignals, TelemetryError, TelemetryRuntime, TelemetrySettings, instrument_http,
};
use crate::workers::experiment_analysis_worker::DEFAULT_IDLE_POLL_INTERVAL as ANALYSIS_IDLE_POLL_INTERVAL;
use crate::workers::outbox_worker::DEFAULT_IDLE_POLL_INTERVAL as OUTBOX_IDLE_POLL_INTERVAL;
use crate::workers::retention_worker::DEFAULT_IDLE_POLL_INTERVAL as RETENTION_IDLE_POLL_INTERVAL;
use crate::workers::{
    DEFAULT_BATCH_LIMIT, ExperimentAnalysisWorker, ExperimentAnalysisWorkerSignal,
    ExperimentAnalysisWorkerSignals, ExperimentAnalysisWorkerStop, LEARNING_OUTBOX_WORKER_ID,
    LearningOutboxWorker, OutboxWorker, OutboxWorkerSignal, OutboxWorkerSignals, OutboxWorkerStop,
    RetentionWorker, RetentionWorkerSignal, RetentionWorkerSignals, RetentionWorkerStop,
    WorkerRegistry, WorkerRegistryError, register_retention_worker,
};

/// Fail-closed full-composition errors. Messages never include secrets.
#[derive(Debug, Error)]
pub enum ApplicationError {
    #[error(transparent)]
    Guided(#[from] GuidedApplicationError),
    #[error(transparent)]
    Telemetry(#[from] TelemetryError),
    #[error("event-ingestion configuration is invalid")]
    EventIngestInvalid,
    #[error("retention configuration is invalid")]
    RetentionInvalid,
    #[error("worker registry configuration is invalid")]
    WorkerRegistry,
    #[error("failed to bind the HTTP listener")]
    Bind,
    #[error("HTTP server failed")]
    Serve,
}

impl From<WorkerRegistryError> for ApplicationError {
    fn from(_: WorkerRegistryError) -> Self {
        Self::WorkerRegistry
    }
}

/// Assembled full HTTP process with workers, observability, and full readiness.
pub struct Application {
    router: Router,
    readiness: crate::http::health::ReadinessHandle,
    pools: crate::config::SchemaScopedPoolSet,
    identity: identity_access::interface::identity_runtime::IdentityRuntime,
    bind: std::net::SocketAddr,
    synthetic_policy_command:
        Option<identity_access::application::ports::ProvisionPolicyPrincipalCommand>,
    outbox_worker: OutboxWorker,
    analysis_worker: ExperimentAnalysisWorker,
    retention_worker: RetentionWorker,
    /// Present only while the vocabulary feature is on; stops with the outbox worker.
    learning_outbox_worker: Option<LearningOutboxWorker>,
    outbox_stop: OutboxWorkerStop,
    analysis_stop: ExperimentAnalysisWorkerStop,
    retention_stop: RetentionWorkerStop,
    worker_registry: WorkerRegistry,
    vocabulary: Option<VocabularyComposition>,
    document_registry_check: Option<Arc<dyn DocumentRegistryCheck>>,
}

impl fmt::Debug for Application {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Application")
            .field("bind", &self.bind)
            .field("pools", &self.pools)
            .field("identity", &"IdentityRuntime(REDACTED)")
            .field("worker_registry", &self.worker_registry)
            .finish_non_exhaustive()
    }
}

impl Application {
    /// Load settings, construct pools, module facades, HTTP routes, and worker loops.
    ///
    /// Does not bind a socket, migrate, spawn worker tasks, or install the process
    /// tracing subscriber. Tombstone coverage is validated by [`Self::prepare`].
    pub fn from_source(source: &dyn SettingsSource) -> Result<Self, ApplicationError> {
        let mut parts = build_guided_process_parts(source)?;
        let policy_telemetry: Arc<dyn PolicyTelemetrySink> =
            Arc::new(ObservabilitySignals::process().clone());
        parts.account_policy = parts
            .account_policy
            .clone()
            .with_telemetry(policy_telemetry);
        let event_digest_secret =
            load_hmac_secret(&parts.settings.key_material.event_digest_hmac_path)?;
        let timing_anchor_secret =
            load_hmac_secret(&parts.settings.key_material.timing_anchor_hmac_path)?;
        let timing_verifier =
            timing_anchor_verifier_from_secret(timing_anchor_secret, Arc::clone(&parts.clock))
                .map_err(|_| ApplicationError::EventIngestInvalid)?;
        let ingest = ingest_onboarding_event_from_secret(
            parts.pools.onboarding.pool().clone(),
            event_digest_secret,
            timing_verifier,
            Arc::clone(&parts.clock),
        )
        .map_err(|_| ApplicationError::EventIngestInvalid)?;
        let issued_documents: Arc<dyn IssuedDocumentTimingLookup> =
            Arc::new(ComposedIssuedDocumentTimingLookup {
                inner: issued_document_timing_lookup(parts.pools.onboarding.pool().clone()),
            });
        let mut api = assemble_guided_api_routes(&parts);
        api = register_onboarding_event_routes(
            api,
            OnboardingEventRouteState::new(
                parts.identity.resolve_product_user(),
                ingest,
                issued_documents,
                Arc::clone(&parts.correlation_ids),
            ),
        );
        // Outside every auth and policy layer, so rejected requests are counted too.
        let protected = layer_protected_api(api, &parts, with_full_route_controls)
            .layer(middleware::from_fn(instrument_http));
        let policy = assemble_policy_api_routes(&parts).layer(middleware::from_fn(instrument_http));
        let readiness_checks = Arc::new(ModuleOwnedFullReadiness::new(
            parts.settings.clone(),
            parts.pools.clone(),
            parts.pools.identity_access.pool().clone(),
            Arc::clone(&parts.firebase_signing_keys),
            parts.catalogue.clone(),
            parts.identity.clone(),
            Arc::clone(&parts.clock),
        ));
        let health = health_routes_with_full_readiness(parts.readiness.clone(), readiness_checks)
            .layer(middleware::from_fn(instrument_http));
        let router = router_shell_with_static_assets(parts.assets.clone())
            .merge(health)
            .merge(protected)
            .merge(policy);
        let router = with_vocabulary_not_found(router, Arc::clone(&parts.correlation_ids)).layer(
            middleware::from_fn_with_state(Arc::clone(&parts.correlation_ids), attach_correlation),
        );
        let router = with_preview_gate(router, &parts);

        let signals = Arc::new(ProcessWorkerSignals);
        let outbox_worker = OutboxWorker::new(
            parts.profile.profile_outbox(),
            parts.onboarding.deliver_profile_event(),
            signals.clone(),
            OUTBOX_IDLE_POLL_INTERVAL,
        );
        let (facts, snapshots) = experiment_analysis_ports(parts.pools.onboarding.pool().clone());
        let analysis_worker = ExperimentAnalysisWorker::new(
            parts.profile.profile_outbox(),
            facts,
            snapshots,
            parts.onboarding.stop_experiment_delivery(),
            Arc::clone(&parts.clock),
            signals.clone(),
            ANALYSIS_IDLE_POLL_INTERVAL,
        );
        let security_audit_micros =
            duration_micros(parts.settings.retention.security_audit_retention)?;
        let analytics_dedup_micros =
            duration_micros(parts.settings.retention.onboarding_analytics_retention)?;
        let identity_cleanup = identity_cleanup::cleanup_retention(
            parts.pools.identity_access.pool().clone(),
            Arc::clone(&parts.clock),
            security_audit_micros,
        )
        .map_err(|_| ApplicationError::RetentionInvalid)?;
        let profile_cleanup = profile_cleanup::cleanup_retention(
            parts.pools.language_profile.pool().clone(),
            Arc::clone(&parts.clock),
            DEFAULT_FULL_OPERATION_RETENTION_MICROS,
            security_audit_micros,
        )
        .map_err(|_| ApplicationError::RetentionInvalid)?;
        let onboarding_cleanup = onboarding::interface::cleanup::cleanup_retention(
            parts.pools.onboarding.pool().clone(),
            Arc::clone(&parts.clock),
            analytics_dedup_micros,
            security_audit_micros,
        )
        .map_err(|_| ApplicationError::RetentionInvalid)?;
        let retention_worker = RetentionWorker::new(
            identity_cleanup,
            profile_cleanup,
            onboarding_cleanup,
            DEFAULT_BATCH_LIMIT,
            signals.clone(),
            RETENTION_IDLE_POLL_INTERVAL,
        )
        .with_knowledge(
            parts
                .vocabulary
                .as_ref()
                .map(VocabularyComposition::knowledge_retention),
        );
        let mut worker_registry = WorkerRegistry::new();
        register_retention_worker(&mut worker_registry)?;
        let learning_outbox_worker = parts
            .vocabulary
            .as_ref()
            .map(|vocabulary| vocabulary.learning_outbox_worker(signals));
        if learning_outbox_worker.is_some() {
            worker_registry.register(LEARNING_OUTBOX_WORKER_ID)?;
        }

        Ok(Self {
            router,
            readiness: parts.readiness,
            pools: parts.pools,
            identity: parts.identity,
            bind: parts.bind,
            synthetic_policy_command: parts.synthetic_policy_command,
            outbox_worker,
            analysis_worker,
            retention_worker,
            learning_outbox_worker,
            outbox_stop: OutboxWorkerStop::new(),
            analysis_stop: ExperimentAnalysisWorkerStop::new(),
            retention_stop: RetentionWorkerStop::new(),
            worker_registry,
            vocabulary: parts.vocabulary,
            document_registry_check: parts.document_registry_check,
        })
    }

    /// Fail-closed deleted-identity key coverage required before serving identity routes.
    ///
    /// On `lewo-prod` with the closed preview off, first requires a valid
    /// document registry (033 FR-007).
    pub async fn prepare(&self) -> Result<(), ApplicationError> {
        check_document_registry(self.document_registry_check.as_deref()).await?;
        self.identity
            .validate_tombstone_coverage()
            .await
            .map_err(|error| match error {
                identity_access::interface::identity_runtime::IdentityRuntimeError::InvalidConfiguration => {
                    ApplicationError::from(GuidedApplicationError::IdentityInvalid)
                }
                identity_access::interface::identity_runtime::IdentityRuntimeError::Unavailable => {
                    ApplicationError::from(GuidedApplicationError::IdentityUnavailable)
                }
            })?;
        if let Some(command) = self.synthetic_policy_command.clone() {
            self.identity
                .provision_policy_principal(command)
                .await
                .map_err(|error| match error {
                    identity_access::application::ports::ProvisionPolicyPrincipalError::RepositoryUnavailable
                    | identity_access::application::ports::ProvisionPolicyPrincipalError::PersistenceConflict
                    | identity_access::application::ports::ProvisionPolicyPrincipalError::StoredStateInvalid => {
                        ApplicationError::from(GuidedApplicationError::IdentityUnavailable)
                    }
                    identity_access::application::ports::ProvisionPolicyPrincipalError::MissingData
                    | identity_access::application::ports::ProvisionPolicyPrincipalError::StaleEvidence
                    | identity_access::application::ports::ProvisionPolicyPrincipalError::AmbiguousEvidence
                    | identity_access::application::ports::ProvisionPolicyPrincipalError::ConflictingEvidence => {
                        ApplicationError::from(GuidedApplicationError::TestAuthInvalid)
                    }
                })?;
        }
        Ok(())
    }

    /// Bound HTTP listener used by this process.
    #[must_use]
    pub const fn bind_addr(&self) -> std::net::SocketAddr {
        self.bind
    }

    /// Shared readiness handle (tests and graceful shutdown).
    #[must_use]
    pub fn readiness(&self) -> crate::http::health::ReadinessHandle {
        self.readiness.clone()
    }

    /// Router assembled for this process (tests).
    pub fn router(&self) -> Router {
        self.router.clone()
    }

    #[cfg(test)]
    fn worker_ids(&self) -> Vec<&str> {
        self.worker_registry
            .descriptors()
            .iter()
            .map(|descriptor| descriptor.id.as_str())
            .collect()
    }

    /// Spawn workers, serve until termination, drain, close pools, and flush telemetry.
    pub async fn serve(self, telemetry: TelemetryRuntime) -> Result<(), ApplicationError> {
        let listener = TcpListener::bind(self.bind)
            .await
            .map_err(|_| ApplicationError::Bind)?;
        let drain = ProcessDrain::new(self.readiness.clone()).with_worker_stops(
            WorkerClaimStops::new()
                .with_outbox(self.outbox_stop.clone())
                .with_experiment_analysis(self.analysis_stop.clone())
                .with_retention(self.retention_stop.clone()),
        );
        let outbox_handle = tokio::spawn({
            let worker = self.outbox_worker;
            let stop = self.outbox_stop.clone();
            async move { worker.run_until_stopped(&stop).await }
        });
        let analysis_handle = tokio::spawn({
            let worker = self.analysis_worker;
            let stop = self.analysis_stop.clone();
            async move { worker.run_until_stopped(&stop).await }
        });
        let retention_handle = tokio::spawn({
            let worker = self.retention_worker;
            let stop = self.retention_stop.clone();
            async move { worker.run_until_stopped(&stop).await }
        });
        let learning_outbox_handle = self.learning_outbox_worker.map(|worker| {
            let stop = self.outbox_stop.clone();
            tokio::spawn(async move { worker.run_until_stopped(&stop).await })
        });
        let outbox_abort = outbox_handle.abort_handle();
        let analysis_abort = analysis_handle.abort_handle();
        let retention_abort = retention_handle.abort_handle();
        let learning_outbox_abort = learning_outbox_handle
            .as_ref()
            .map(|handle| handle.abort_handle());
        let join_timeout = drain.timeout();
        let serve_result = serve_until_drained(listener, self.router, drain.clone(), async {
            termination_signal().await;
        })
        .await;
        if tokio::time::timeout(join_timeout, async {
            let _ = outbox_handle.await;
            let _ = analysis_handle.await;
            let _ = retention_handle.await;
            if let Some(handle) = learning_outbox_handle {
                let _ = handle.await;
            }
        })
        .await
        .is_err()
        {
            outbox_abort.abort();
            analysis_abort.abort();
            retention_abort.abort();
            if let Some(abort) = learning_outbox_abort {
                abort.abort();
            }
        }
        self.pools.identity_access.pool().close().await;
        self.pools.language_profile.pool().close().await;
        self.pools.onboarding.pool().close().await;
        self.pools.account_policy.pool().close().await;
        if let Some(vocabulary) = &self.vocabulary {
            vocabulary.close().await;
        }
        drain.flush_telemetry(telemetry).await;
        serve_result.map(|_| ()).map_err(|error| match error {
            DrainServeError::Serve => ApplicationError::Serve,
        })
    }
}

/// Load process environment settings, install telemetry, and run the full HTTP process.
pub async fn run() -> Result<(), ApplicationError> {
    run_from_source(&EnvSettingsSource).await
}

/// Load settings from `source`, install telemetry, and run the full HTTP process.
pub async fn run_from_source(source: &dyn SettingsSource) -> Result<(), ApplicationError> {
    let telemetry = TelemetryRuntime::install(&TelemetrySettings::from_source(source)?)?;
    let application = Application::from_source(source)?;
    application.prepare().await?;
    application.serve(telemetry).await
}

fn duration_micros(duration: Duration) -> Result<i64, ApplicationError> {
    i64::try_from(duration.as_micros()).map_err(|_| ApplicationError::RetentionInvalid)
}

struct ComposedIssuedDocumentTimingLookup {
    inner: Arc<dyn OnboardingIssuedDocumentTimingLookup>,
}

#[async_trait]
impl IssuedDocumentTimingLookup for ComposedIssuedDocumentTimingLookup {
    async fn lookup(
        &self,
        owner: ProductUserId,
        document_id: ScreenDocumentId,
    ) -> Result<
        Option<onboarding::application::IssuedDocumentTimingContext>,
        IssuedDocumentTimingLookupError,
    > {
        self.inner
            .lookup(owner, document_id)
            .await
            .map_err(|_| IssuedDocumentTimingLookupError::Unavailable)
    }
}

#[derive(Clone, Copy)]
struct ProcessWorkerSignals;

impl OutboxWorkerSignals for ProcessWorkerSignals {
    fn emit(&self, signal: OutboxWorkerSignal) {
        OutboxWorkerSignals::emit(ObservabilitySignals::process(), signal);
    }
}

impl ExperimentAnalysisWorkerSignals for ProcessWorkerSignals {
    fn emit(&self, signal: ExperimentAnalysisWorkerSignal) {
        ExperimentAnalysisWorkerSignals::emit(ObservabilitySignals::process(), signal);
    }
}

impl RetentionWorkerSignals for ProcessWorkerSignals {
    fn emit(&self, signal: RetentionWorkerSignal) {
        RetentionWorkerSignals::emit(ObservabilitySignals::process(), signal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::settings::injected_map_settings_for_unit_tests;
    use crate::workers::{EXPERIMENT_ANALYSIS_WORKER_ID, OUTBOX_WORKER_ID, RETENTION_WORKER_ID};
    use std::fs;
    use std::path::Path;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir() -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "lewo-application-t277-{nanos}-{}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn write_hmac(dir: &Path, name: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        fs::write(&path, [0x5a_u8; 32]).expect("hmac");
        path
    }

    fn full_settings_source() -> (crate::config::MapSettingsSource, std::path::PathBuf) {
        let dir = unique_temp_dir();
        let deleted = write_hmac(&dir, "deleted-identity.hmac");
        let operation = write_hmac(&dir, "operation-digest.hmac");
        let event = write_hmac(&dir, "event-digest.hmac");
        let timing = write_hmac(&dir, "timing-anchor.hmac");
        let assets = dir.join("dist");
        fs::create_dir_all(&assets).expect("assets");
        let source = injected_map_settings_for_unit_tests()
            .with(
                "LEWO_KEY_DELETED_IDENTITY_HMAC_PATH",
                deleted.to_string_lossy().into_owned(),
            )
            .with(
                "LEWO_KEY_OPERATION_DIGEST_HMAC_PATH",
                operation.to_string_lossy().into_owned(),
            )
            .with(
                "LEWO_KEY_EVENT_DIGEST_HMAC_PATH",
                event.to_string_lossy().into_owned(),
            )
            .with(
                "LEWO_KEY_TIMING_ANCHOR_HMAC_PATH",
                timing.to_string_lossy().into_owned(),
            )
            .with(
                "LEWO_STATIC_ASSETS_ROOT",
                assets.to_string_lossy().into_owned(),
            )
            .with("LEWO_HTTP_BIND_ADDR", "127.0.0.1:0");
        (source, dir)
    }

    #[tokio::test]
    async fn from_source_assembles_full_composition_without_duplicating_guided_routes() {
        let (source, dir) = full_settings_source();
        let application = Application::from_source(&source).expect("assemble");
        assert_eq!(application.bind_addr().to_string(), "127.0.0.1:0");
        assert!(application.readiness().get().await.is_ready());
        let _router = application.router();
        assert_eq!(
            application.worker_ids(),
            vec![
                OUTBOX_WORKER_ID,
                EXPERIMENT_ANALYSIS_WORKER_ID,
                RETENTION_WORKER_ID
            ]
        );
        let source_text = include_str!("application.rs");
        assert!(source_text.contains("guided_application::"));
        assert!(source_text.contains("register_onboarding_event_routes"));
        assert!(source_text.contains("with_full_route_controls"));
        assert!(source_text.contains("health_routes_with_full_readiness"));
        assert!(source_text.contains("OutboxWorker"));
        assert!(source_text.contains("experiment_analysis_worker"));
        assert!(source_text.contains("RetentionWorker"));
        assert!(source_text.contains("TelemetryRuntime"));
        assert!(source_text.contains("ObservabilitySignals"));
        let guided_route_registration =
            concat!("register", "_", "language", "_", "profile", "_", "routes");
        assert!(
            !source_text.contains(guided_route_registration),
            "full composition must reuse guided route construction"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    async fn post_vocabulary(application: &Application, path: &str) -> (u16, String, String) {
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let mut request = axum::http::Request::builder()
            .method("POST")
            .uri(path)
            .header("content-type", "application/json")
            .body(axum::body::Body::from(r#"{"language":"en","form":"dog"}"#))
            .expect("request");
        request
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                [127, 0, 0, 1],
                40000,
            ))));
        let response = application
            .router()
            .oneshot(request)
            .await
            .expect("oneshot");
        let status = response.status().as_u16();
        let cache = response
            .headers()
            .get("cache-control")
            .map(|value| value.to_str().expect("ascii").to_owned())
            .unwrap_or_default();
        let body = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        (
            status,
            cache,
            String::from_utf8(body.to_vec()).expect("utf8"),
        )
    }

    #[tokio::test]
    async fn vocabulary_flag_off_answers_not_found_envelope_for_every_operation() {
        let (source, dir) = full_settings_source();
        let application = Application::from_source(&source).expect("assemble");
        for path in [
            "/api/v1/vocabulary/lookups",
            "/api/v1/vocabulary/entries",
            "/api/v1/vocabulary/entries/0190a6f0-0000-7000-8000-000000000001",
        ] {
            let (status, cache, body) = post_vocabulary(&application, path).await;
            assert_eq!(status, 404, "{path}: {body}");
            assert_eq!(cache, "no-store", "{path}");
            assert!(body.contains("\"code\":\"not_found\""), "{path}: {body}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn vocabulary_flag_on_mounts_routes_behind_authentication() {
        let (source, dir) = full_settings_source();
        let source = source
            .with("LEWO_VOCABULARY_ENABLED", "true")
            .with(
                "LEWO_DATABASE_KNOWLEDGE_URL",
                "postgres://knowledge_role:unit-test-secret-d@127.0.0.1:5432/lewo",
            )
            .with(
                "LEWO_DATABASE_LEARNING_URL",
                "postgres://learning_role:unit-test-secret-e@127.0.0.1:5432/lewo",
            );
        let application = Application::from_source(&source).expect("assemble");
        assert!(application.vocabulary.is_some());
        assert!(application.learning_outbox_worker.is_some());
        assert_eq!(
            application.worker_ids().last(),
            Some(&LEARNING_OUTBOX_WORKER_ID)
        );
        for path in ["/api/v1/vocabulary/lookups", "/api/v1/vocabulary/entries"] {
            let (status, _, body) = post_vocabulary(&application, path).await;
            assert_eq!(status, 401, "{path}: {body}");
            assert!(body.contains("authentication_required"), "{path}: {body}");
        }
        let (status, _, body) = post_vocabulary(&application, "/api/v1/vocabulary/unknown").await;
        assert_eq!(status, 404, "{body}");

        let refused = source.with("LEWO_KNOWLEDGE_SOURCES", "unknown-source");
        assert!(matches!(
            Application::from_source(&refused),
            Err(ApplicationError::Guided(
                GuidedApplicationError::VocabularyInvalid
            ))
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn preview_setting_closes_full_router_and_its_absence_changes_nothing() {
        let (source, dir) = full_settings_source();
        let open = Application::from_source(&source).expect("assemble");
        let (status, _, body) = post_vocabulary(&open, "/api/v1/vocabulary/lookups").await;
        assert_eq!(status, 404, "{body}");
        assert!(body.contains("\"code\":\"not_found\""), "{body}");

        // `LEWO_PREVIEW_PASSWORD_SHA256` is the SHA-256 of the password "test".
        let source = source
            .with("LEWO_PREVIEW_LOGIN", "preview-unit-login")
            .with(
                "LEWO_PREVIEW_PASSWORD_SHA256",
                "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
            );
        let closed = Application::from_source(&source).expect("assemble");
        let (status, cache, body) = post_vocabulary(&closed, "/api/v1/vocabulary/lookups").await;
        assert_eq!(status, 401, "{body}");
        assert_eq!(cache, "no-store");
        assert!(body.contains("\"code\":\"preview_closed\""), "{body}");
        let (status, _, body) = post_vocabulary(&closed, "/preview/sign-in").await;
        assert_eq!(status, 401, "{body}");
        assert!(body.contains("role=\"alert\""), "{body}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn from_source_does_not_install_process_subscriber() {
        let source_text = include_str!("application.rs");
        assert!(source_text.contains("TelemetryRuntime::install"));
        assert!(source_text.contains("fn from_source"));
        let from_source = source_text
            .split("pub fn from_source")
            .nth(1)
            .and_then(|rest| rest.split("pub async fn prepare").next())
            .expect("from_source body");
        assert!(
            !from_source.contains("TelemetryRuntime::install"),
            "from_source must not install the process-global tracing subscriber"
        );
        assert!(
            !from_source.contains("TcpListener::bind"),
            "from_source must not bind a listener"
        );
        assert!(
            !from_source.contains("tokio::spawn"),
            "from_source must not spawn worker tasks"
        );
    }

    #[test]
    fn process_entrypoint_runs_only_through_full_application_composition() {
        let source = include_str!("../main.rs");
        assert!(
            source.contains("composition::application"),
            "production entrypoint must import composition/application.rs"
        );
        assert!(
            source.contains("application::run()"),
            "production entrypoint must invoke application::run"
        );
        assert!(
            !source.contains("guided_application"),
            "production entrypoint must not run guided composition"
        );
        assert!(
            !source.contains("TcpListener"),
            "production entrypoint must not bind a listener itself"
        );
        assert!(
            !source.contains("tokio::spawn"),
            "production entrypoint must not spawn workers itself"
        );
        assert!(
            !source.contains("TelemetryRuntime"),
            "production entrypoint must not install telemetry itself"
        );
        assert!(
            !source.contains("run_reviewed_migrations"),
            "production entrypoint must not migrate on startup"
        );
    }
}
